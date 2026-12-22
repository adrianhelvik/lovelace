//! The playhead requests frames by time. An edit prepares a new, immutable
//! plan while the old one can still serve frames. Neither touches live audio.
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use lovelace::audio::beat_map::BeatMap;
use lovelace::audition::Passage;
use serde::{Deserialize, Serialize};
use strok_motion::{AnimateOptions, AudioCache, Layer, Preview, PreviewInfo, VideoReport};
use tauri::{async_runtime::spawn_blocking, ipc::Response, State};

use crate::session::Session;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Drawing {
    source: String,
    path: Option<PathBuf>,
    bpm: f64,
    beats_per_bar: f64,
    changes: Vec<(f64, f64)>,
    duration: f64,
}

impl Drawing {
    fn options(&self) -> AnimateOptions {
        let map = BeatMap::new(44_100.0, self.bpm, &self.changes);
        AnimateOptions {
            host_clock: Some((map, self.beats_per_bar)),
            fallback_duration: Some(self.duration),
            ..Default::default()
        }
    }
}

/// Use the same bar grid and fallback duration as VideoWorkspace.
pub(crate) fn song_options(session: &Session) -> AnimateOptions {
    let beats_per_bar = f64::from(session.time_signature.0);
    let changes: Vec<_> = session
        .tempo_changes
        .iter()
        .map(|c| (c.bar.round().max(0.) * beats_per_bar, c.bpm))
        .collect();
    let map = BeatMap::new(44_100., session.bpm, &changes);
    let bars = session
        .tracks
        .iter()
        .flat_map(|t| &t.clips)
        .map(|c| (c.start_bars + c.length_bars).ceil())
        .fold(1., f64::max);
    AnimateOptions {
        fallback_duration: Some(map.seconds_at(bars * beats_per_bar)),
        host_clock: Some((map, beats_per_bar)),
        ..Default::default()
    }
}

pub(crate) fn prepare_preview(
    source: &str,
    path: Option<&Path>,
    mut options: AnimateOptions,
    cache: &mut AudioCache,
) -> Result<Preview, String> {
    options.audio_cache = Some(std::mem::take(cache));
    let result = Preview::new(source, path, &options);
    *cache = options.audio_cache.take().unwrap_or_default();
    result.map_err(|e| format!("{e:#}"))
}

struct Prepared {
    id: u64,
    preview: Preview,
}

#[derive(Serialize)]
pub struct Ready {
    id: u64,
    info: PreviewInfo,
}

#[derive(Default)]
struct Studio {
    latest: AtomicU64,
    current: Mutex<Option<Arc<Prepared>>>,
    audio: Mutex<AudioCache>,
}

#[derive(Default)]
pub struct VideoState(Arc<Studio>);

const SUPERSEDED: &str = "The drawing has changed.";

impl Studio {
    fn get(&self, id: u64) -> Result<Arc<Prepared>, String> {
        self.current
            .lock()
            .map_err(|e| e.to_string())?
            .as_ref()
            .filter(|plan| plan.id == id)
            .cloned()
            .ok_or_else(|| SUPERSEDED.into())
    }

    fn release(&self, id: u64) -> Result<(), String> {
        // The next song might have been opened before the old view closed.
        let mut cache = self.audio.lock().map_err(|e| e.to_string())?;
        let mut current = self.current.lock().map_err(|e| e.to_string())?;
        if current.as_ref().is_some_and(|plan| plan.id == id) {
            *current = None;
            *cache = AudioCache::default();
        }
        Ok(())
    }

    fn prepare(&self, id: u64, drawing: Drawing) -> Result<Ready, String> {
        // Serialise expensive score loads. Check the generation on both sides
        // of the work so a queue of keystrokes can't build obsolete plans.
        let mut cache = self.audio.lock().map_err(|e| e.to_string())?;
        if self.latest.load(Ordering::Acquire) != id {
            return Err(SUPERSEDED.into());
        }
        let preview = prepare_preview(
            &drawing.source,
            drawing.path.as_deref(),
            drawing.options(),
            &mut cache,
        )?;
        let info = preview.info();
        let mut current = self.current.lock().map_err(|e| e.to_string())?;
        if self.latest.load(Ordering::Acquire) != id {
            return Err(SUPERSEDED.into());
        }
        *current = Some(Arc::new(Prepared { id, preview }));
        Ok(Ready { id, info })
    }
}

async fn offline<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    spawn_blocking(work).await.map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn video_prepare(
    state: State<'_, VideoState>,
    drawing: Drawing,
) -> Result<Ready, String> {
    let studio = Arc::clone(&state.0);
    let id = studio.latest.fetch_add(1, Ordering::AcqRel) + 1;
    offline(move || studio.prepare(id, drawing)).await
}

#[tauri::command]
pub async fn video_release(state: State<'_, VideoState>, id: u64) -> Result<(), String> {
    let studio = Arc::clone(&state.0);
    offline(move || studio.release(id)).await
}

#[tauri::command]
pub async fn video_frame(
    state: State<'_, VideoState>,
    id: u64,
    time: f64,
    width: u32,
    quality: f64,
    draft: Option<String>,
) -> Result<Response, String> {
    let plan = state.0.get(id)?;
    offline(move || {
        let info = plan.preview.info();
        let height_limit = (2160.0 * info.width / info.height).max(1.0) as u32;
        plan.preview
            .frame_with_draft(
                time,
                width.clamp(1, 3840).min(height_limit),
                quality,
                draft.as_deref(),
            )
            .map(Response::new)
            .map_err(|e| format!("{e:#}"))
    })
    .await
}

#[tauri::command]
pub async fn video_layers(
    state: State<'_, VideoState>,
    id: u64,
    time: f64,
) -> Result<Vec<Layer>, String> {
    let plan = state.0.get(id)?;
    offline(move || plan.preview.layers(time).map_err(|e| format!("{e:#}"))).await
}

#[tauri::command]
pub async fn video_audio(state: State<'_, VideoState>, id: u64) -> Result<Response, String> {
    let plan = state.0.get(id)?;
    offline(move || {
        let track = plan
            .preview
            .soundtrack()
            .ok_or("The soundtrack could not be decoded. Use a .lace or .wav file.")?;
        crate::export::wav_float_bytes(&track.samples, track.sample_rate, track.channels as u16)
            .map(Response::new)
    })
    .await
}

fn check_extension(path: &Path, extension: &str) -> Result<(), String> {
    match path.extension().and_then(|s| s.to_str()) {
        Some(ext) if ext.eq_ignore_ascii_case(extension) => Ok(()),
        _ => Err(format!("Choose a .{extension} file.")),
    }
}

#[tauri::command]
pub async fn video_read(path: PathBuf) -> Result<String, String> {
    check_extension(&path, "strok")?;
    offline(move || std::fs::read_to_string(path).map_err(|e| e.to_string())).await
}

#[tauri::command]
pub async fn video_write(path: PathBuf, source: String) -> Result<(), String> {
    check_extension(&path, "strok")?;
    offline(move || write_copy(&path, source.as_bytes())).await
}

fn write_copy(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let folder = path.parent().ok_or("Choose a destination folder.")?;
    let mut staged = tempfile::NamedTempFile::new_in(folder).map_err(|e| e.to_string())?;
    staged.write_all(bytes).map_err(|e| e.to_string())?;
    staged.persist(path).map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
pub async fn video_media_size(path: PathBuf) -> Result<(f64, f64), String> {
    offline(move || {
        strok_core::media_probe::probe_media_dimensions(&path)
            .ok_or_else(|| "Unknown image size. For video, check that ffprobe is installed.".into())
    })
    .await
}

#[tauri::command]
pub async fn video_still(
    state: State<'_, VideoState>,
    id: u64,
    time: f64,
    path: PathBuf,
) -> Result<(), String> {
    check_extension(&path, "png")?;
    let plan = state.0.get(id)?;
    offline(move || {
        let info = plan.preview.info();
        let png = plan
            .preview
            .frame(time, info.width.round().max(1.) as u32)
            .map_err(|e| format!("{e:#}"))?;
        write_copy(&path, &png)
    })
    .await
}

/// Stage both the mix and movie on the destination volume. Only publish a
/// successful encode. MCP clients must explicitly opt in to replacing a file.
pub(crate) fn export_movie(
    preview: &Preview,
    session: Option<Session>,
    path: &Path,
    width: Option<u32>,
    passage: Option<Passage>,
    quality: f64,
    overwrite: bool,
) -> Result<VideoReport, String> {
    check_extension(path, "mp4")?;
    let range = preview
        .export_range(passage.as_ref())
        .map_err(|e| format!("{e:#}"))?;
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let scratch = tempfile::tempdir_in(parent).map_err(|e| e.to_string())?;
    let movie = tempfile::Builder::new()
        .suffix(".mp4")
        .tempfile_in(scratch.path())
        .map_err(|e| e.to_string())?
        .into_temp_path();
    let mut mix = None;
    if let Some(mut session) = session.filter(|s| !s.tracks.is_empty() && !preview.info().has_audio)
    {
        let wav = scratch.path().join("mix.wav");
        // ffmpeg seeks to the original soundtrack timestamp. Keep the
        // lead-in for that seek and for stateful effects, then stop at the cut.
        use crate::audio::{CHANNELS, SAMPLE_RATE};
        crate::apply_plugin_imports(&mut session);
        let end = (range.end * SAMPLE_RATE as f64).ceil() as u64;
        let samples =
            crate::mixdown::render_mix_range(&session, &crate::plugins::plugins_dir(), 0..end)?;
        let pcm = crate::export::wav_pcm_bytes(&samples, 16, SAMPLE_RATE, CHANNELS)?;
        std::fs::write(&wav, pcm).map_err(|e| e.to_string())?;
        mix = Some(wav);
    }
    let mut report = preview
        .export(&movie, width, passage, mix, quality)
        .map_err(|e| format!("{e:#}"))?;
    if overwrite {
        movie.persist(path)
    } else {
        movie.persist_noclobber(path)
    }
    .map_err(|e| e.to_string())?;
    report.out_path = path.to_owned();
    Ok(report)
}

#[tauri::command]
pub async fn video_export(
    state: State<'_, VideoState>,
    id: u64,
    session: Session,
    path: PathBuf,
) -> Result<(), String> {
    let studio = Arc::clone(&state.0);
    let plan = studio.get(id)?;
    offline(move || export_movie(&plan.preview, Some(session), &path, None, None, 1.0, true).map(|_| ()))
        .await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drawing(source: &str) -> Drawing {
        Drawing {
            source: source.into(),
            path: None,
            bpm: 120.,
            beats_per_bar: 4.,
            changes: vec![(4., 60.)],
            duration: 8.,
        }
    }

    #[test]
    fn new_edits_replace_only_the_matching_generation() {
        let studio = Studio::default();
        let source = include_str!("../../src/video/afterlight.strok");
        let info = studio.prepare(0, drawing(source)).unwrap().info;
        assert_eq!((info.width, info.height, info.duration), (1280., 720., 12.));
        let plan = studio.get(0).unwrap();
        let image = plan.preview.frame(0., 320).unwrap();
        assert!(image.starts_with(b"\x89PNG"));
        assert_ne!(image, plan.preview.frame(8., 320).unwrap());
        assert!(plan
            .preview
            .layers(0.)
            .unwrap()
            .iter()
            .any(|layer| layer.name == "boat" && layer.bbox.is_some()));
        studio.latest.store(1, Ordering::Release);
        assert!(studio.prepare(1, drawing("bad drawing")).is_err());
        assert!(studio.prepare(0, drawing(source)).is_err());
        assert!(studio.get(0).is_ok());
        studio.prepare(1, drawing("documentsize 128x72")).unwrap();
        assert!(studio.get(0).is_err());
        studio.release(0).unwrap();
        assert_eq!(studio.get(1).unwrap().preview.info().duration, 8.);
        studio.release(1).unwrap();
        assert!(studio.get(1).is_err());
    }

    #[test]
    #[ignore = "renders the full Paper Sun score"]
    fn paper_sun_follows_its_score_and_resolves_all_nine_shots() {
        let path =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/paper-sun/paper-sun.strok");
        let mut film = drawing(&std::fs::read_to_string(&path).unwrap());
        film.path = Some(path);
        let studio = Studio::default();
        let info = studio.prepare(0, film).unwrap().info;
        assert_eq!(info.shots.len(), 9);
        assert_eq!(info.shots[1].start, 10.0);
        let plan = studio.get(0).unwrap();
        assert!(info.has_audio && plan.preview.soundtrack().is_some());
        for shot in info.shots {
            assert!(plan
                .preview
                .frame(shot.start, 320)
                .unwrap()
                .starts_with(b"\x89PNG"));
        }
    }

    #[test]
    #[ignore = "requires ffmpeg and ffprobe"]
    fn movie_includes_the_active_mix() {
        let studio = Studio::default();
        studio
            .prepare(
                0,
                drawing("documentsize 128x72\ntimeline duration=1s fps=4"),
            )
            .unwrap();
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("demo.mp4");
        export_movie(
            &studio.get(0).unwrap().preview,
            Some(crate::demo_project_session()),
            &out,
            None,
            None,
            1.0,
            true,
        )
        .unwrap();
        let probe = std::process::Command::new("ffprobe")
            .args(["-v", "error", "-show_entries", "stream=codec_type"])
            .arg(&out)
            .output()
            .unwrap();
        let streams = String::from_utf8(probe.stdout).unwrap();
        assert!(streams.contains("video") && streams.contains("audio"));
        assert_eq!(dir.path().read_dir().unwrap().count(), 1);
    }
}
