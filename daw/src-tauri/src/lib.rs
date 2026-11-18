mod audio;
mod lace_import;
mod midi;
mod midi_input;
mod monitor;
mod plugins;
mod project;
mod project_document;
mod recents;
mod recording;
mod recovery;
mod session;
mod sound_search;

use audio::{AudioEngine, CHANNELS, SAMPLE_RATE};
use midi_input::MidiListener;
use monitor::MonitorBus;
use project::{blank_session, default_session, ProjectFile, PROJECT_EXTENSION};
use recording::{
    InputDeviceInfo, InputMeter, RecordCheckpoint, RecordInfo, RecordResult, Recorder,
};
use serde::Serialize;
use session::{Session, Track};
use std::sync::Arc;
use tauri::{AppHandle, Emitter, Manager, State};

/// Resolve and stamp the session's plugin imports in place, so the subsequent
/// `to_lace()` emits the `from "…" import { … }` lines for whatever plugin
/// instruments/effects the session actually references. Called before every
/// emit/render path so plugins resolve without the frontend tracking imports.
fn apply_plugin_imports(session: &mut Session) {
    session.imports = plugins::resolve_imports(session, &plugins::plugins_dir());
}

#[tauri::command]
fn emit_lace(mut session: Session) -> Result<String, String> {
    apply_plugin_imports(&mut session);
    session.to_lace().map_err(|e| e.to_string())
}

#[tauri::command]
fn new_project_session() -> Session {
    blank_session()
}

#[tauri::command]
fn demo_project_session() -> Session {
    default_session()
}

#[tauri::command]
fn save_project(project: project_document::ProjectDocument, path: String) -> Result<(), String> {
    ProjectFile::new(project)
        .save(&path)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn open_project(path: String) -> Result<project_document::ProjectDocument, String> {
    ProjectFile::load(&path)
        .map(|p| p.project)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn project_extension() -> &'static str {
    PROJECT_EXTENSION
}

/// Read a WAV's header and return its duration in seconds. Used by the
/// frontend's 'Load sample…' flow to size the freshly-loaded clip to
/// match the file's natural length. Returns an error string on bad path
/// / unsupported format — the frontend silently falls back to the
/// default clip length on failure.
#[tauri::command]
fn read_wav_duration(path: String) -> Result<f64, String> {
    let sample = lovelace::audio::sample::SampleData::load_wav(std::path::Path::new(&path))
        .map_err(|e| format!("failed to read WAV: {e}"))?;
    if sample.sample_rate == 0 {
        return Err("WAV has zero sample rate".to_string());
    }
    Ok(sample.length_samples as f64 / sample.sample_rate as f64)
}

/// A downsampled peak envelope for a WAV, split by channel. `left` is always
/// present (for mono it is the single channel; for stereo it is L). `right` is
/// `Some` only for a stereo (2+ channel) source and carries the R envelope, so
/// the DAW can draw two mirrored lanes; mono sources leave it `None` and the
/// clip draws a single combined lane. (Serialised to `{left, right}` for the
/// frontend.)
#[derive(Serialize)]
struct WavPeaks {
    left: Vec<f32>,
    right: Option<Vec<f32>>,
}

/// Compute a per-bucket absolute-max envelope for one channel `c` of an
/// interleaved `channels`-channel buffer, downsampled to `n` buckets. Values
/// are clamped to [0, 1].
fn channel_peaks(buffer: &[f32], frames: usize, channels: usize, c: usize, n: usize) -> Vec<f32> {
    let mut peaks = vec![0.0f32; n];
    for (i, peak) in peaks.iter_mut().enumerate() {
        let start = (i * frames) / n;
        let end = (((i + 1) * frames) / n).max(start + 1).min(frames);
        let mut m = 0.0_f32;
        for f in start..end {
            if let Some(&s) = buffer.get(f * channels + c) {
                m = m.max(s.abs());
            }
        }
        *peak = m.min(1.0);
    }
    peaks
}

/// Read a WAV and return a peak envelope downsampled to `buckets` points.
/// Each value is the per-bucket absolute-max amplitude, clamped to [0, 1].
/// A stereo source returns separate L/R envelopes so the DAW can draw two
/// mirrored lanes; a mono source returns only the single (`left`) envelope.
/// Used by the DAW's arrangement to render a waveform thumbnail on sample
/// clips. `buckets` is clamped to [16, 1024] to bound cost.
#[tauri::command]
fn read_wav_peaks(path: String, buckets: u32) -> Result<WavPeaks, String> {
    let sample = lovelace::audio::sample::SampleData::load_wav(std::path::Path::new(&path))
        .map_err(|e| format!("failed to read WAV: {e}"))?;
    let n = (buckets.clamp(16, 1024)) as usize;
    if sample.length_samples == 0 || sample.buffer.is_empty() {
        return Ok(WavPeaks { left: vec![0.0; n], right: None });
    }
    let channels = sample.channels.max(1) as usize;
    let frames = sample.length_samples;
    // Left is channel 0 (the single channel for mono). Right is channel 1 for a
    // stereo (2+) source — each lane keeps its own envelope so a hard-panned or
    // out-of-phase moment shows the true L/R image rather than a combined max.
    let left = channel_peaks(&sample.buffer, frames, channels, 0, n);
    let right = if channels >= 2 {
        Some(channel_peaks(&sample.buffer, frames, channels, 1, n))
    } else {
        None
    };
    Ok(WavPeaks { left, right })
}

/// Length of one streaming-playback chunk, in seconds (sprint 582). The song is
/// rendered progressively in chunks of this size on a background thread; the
/// first chunk starts playback as soon as it is ready (~a couple hundred ms even
/// for a multi-minute song), and later chunks are appended to the growing buffer
/// with no seam. Small enough for a low time-to-first-sound, large enough to keep
/// the render frontier comfortably ahead of the playhead.
const STREAM_CHUNK_SECS: f64 = 2.0;

/// (Re-)render the session and start playback — **streaming** (sprint 582).
///
/// Playback used to block on a full-song render before the first sample was
/// heard (12 s for a dense sketch). Now the render runs progressively on a
/// background thread: the first `STREAM_CHUNK_SECS` of audio start playing almost
/// immediately, and the rest is appended as it renders. Because the whole thing
/// is one continuous engine render, the streamed buffer is bit-identical to a
/// one-shot full render — no seam between chunks. The engine resumes from the
/// current playhead (clamped), so pause→edit→play continues in place. The
/// frontend uses `transport_resume` for the cheap path when nothing changed.
#[tauri::command]
fn transport_play(
    mut session: Session,
    metronome: bool,
    engine: State<'_, AudioEngine>,
    app: AppHandle,
) -> Result<(), String> {
    apply_plugin_imports(&mut session);
    let lace = if metronome {
        session.to_lace_with_metronome()
    } else {
        session.to_lace()
    }
    .map_err(|e| e.to_string())?;
    let duration_secs = estimate_duration_seconds(&session);

    // Begin a new streaming epoch (cancels any in-flight fill) and hand the
    // resulting handle to a background thread that renders + pushes chunks.
    let handle = engine.begin_stream()?;
    std::thread::spawn(move || {
        stream_render(handle, lace, duration_secs, app);
    });
    Ok(())
}

/// Render `lace` progressively and push playback-sized chunks into `handle` as
/// they are produced (sprint 582). Runs on a background thread. Polls
/// `handle.is_current()` between blocks so a superseding play/stop/swap cancels
/// it promptly. Emits `transport://error` on failure.
fn stream_render(
    handle: audio::StreamHandle,
    lace: String,
    duration_secs: f64,
    app: AppHandle,
) {
    use audio::{ChunkAccumulator, ChunkSink};
    let chunk_samples =
        (STREAM_CHUNK_SECS * SAMPLE_RATE as f64) as usize * CHANNELS as usize;
    let mut acc = ChunkAccumulator::new(chunk_samples);
    let cfg = lovelace::RenderConfig {
        sample_rate: SAMPLE_RATE as f64,
        duration_seconds: duration_secs,
        channels: CHANNELS as usize,
        rng_seed: None,
    };
    let render = lovelace::render_to_blocks_with_base(
        &lace,
        plugins::plugins_dir(),
        &cfg,
        true,
        |block| { acc.push(block, &handle)
        }
    );
    match render {
        Ok(()) => {
            // Flush the remainder and mark the fill complete (a no-op if this
            // stream was superseded — the newer stream owns the engine now).
            acc.finish(&handle);
        }
        Err(e) => {
            if handle.is_current() {
                let _ = handle.end();
                let _ = app.emit("transport://error", format!("render: {e}"));
            }
        }
    }
}

/// Live re-render + seamless hot-swap while the transport keeps playing.
///
/// Called (debounced) by the frontend whenever the session changes during a
/// looped playback so edits become audible on the next pass without touching the
/// transport. To keep this cheap enough to run on every edit, only the loop
/// window is rendered: `end_beat` caps the render (no scheduled-song tail), and
/// because renders always start at t=0 at a fixed tempo, the resulting buffer
/// shares absolute sample coordinates with the full-song render already playing —
/// so the loop region and playhead map by identity. The render runs on a
/// blocking thread so the UI stays responsive; the engine crossfades the swap.
#[tauri::command]
async fn transport_swap(
    mut session: Session,
    metronome: bool,
    end_beat: f64,
    engine: State<'_, AudioEngine>,
) -> Result<(), String> {
    apply_plugin_imports(&mut session);
    let lace = if metronome {
        session.to_lace_with_metronome()
    } else {
        session.to_lace()
    }
    .map_err(|e| e.to_string())?;
    // Cap the render at the loop end plus a small tail for envelope releases,
    // falling back to the full estimated duration when no valid loop end is given.
    let bpm = session.bpm.max(1.0);
    let cap_secs = if end_beat.is_finite() && end_beat > 0.0 {
        end_beat * 60.0 / bpm + 0.25
    } else {
        estimate_duration_seconds(&session)
    };
    let samples = tauri::async_runtime::spawn_blocking(move || {
        lovelace::render_to_samples_with_base_capped(
            &lace,
            plugins::plugins_dir(),
            &lovelace::RenderConfig {
                sample_rate: SAMPLE_RATE as f64,
                duration_seconds: cap_secs,
                channels: CHANNELS as usize,
                rng_seed: None,
            },
        )
        .map_err(|e| format!("swap render: {e}"))
    })
    .await
    .map_err(|e| format!("swap join: {e}"))??;
    engine.swap_buffer(samples, SAMPLE_RATE, CHANNELS)
}

/// Resume paused playback without re-rendering. The frontend calls this only
/// when the session and metronome setting are unchanged since the last render.
#[tauri::command]
fn transport_resume(engine: State<'_, AudioEngine>) -> Result<(), String> {
    engine.resume()
}

#[tauri::command]
fn transport_pause(engine: State<'_, AudioEngine>) -> Result<(), String> {
    engine.pause()
}

#[tauri::command]
fn transport_stop(engine: State<'_, AudioEngine>) -> Result<(), String> {
    engine.stop()
}

/// Move the playhead to `beat`. Works whether stopped, paused, or playing
/// (when stopped before the first render the position is just remembered, and
/// `transport_play` resumes from it). Rounds to a whole sample frame so the
/// L/R channels stay aligned.
#[tauri::command]
fn transport_seek(beat: f64, bpm: f64, engine: State<'_, AudioEngine>) -> Result<(), String> {
    let frames_per_beat = if bpm > 0.0 {
        SAMPLE_RATE as f64 * 60.0 / bpm
    } else {
        0.0
    };
    let pos = ((beat.max(0.0) * frames_per_beat).round() as usize) * CHANNELS as usize;
    engine.seek(pos)
}

/// Set (or clear) the playback loop region, in beats. Mirrors `transport_seek`'s
/// beats→samples conversion but rounds to whole sample frames so the L/R
/// channels stay aligned when playback wraps.
#[tauri::command]
fn transport_set_loop(
    enabled: bool,
    start_beat: f64,
    end_beat: f64,
    bpm: f64,
    engine: State<'_, AudioEngine>,
) -> Result<(), String> {
    let frames_per_beat = if bpm > 0.0 {
        SAMPLE_RATE as f64 * 60.0 / bpm
    } else {
        0.0
    };
    let to_offset = |beat: f64| -> usize {
        ((beat.max(0.0) * frames_per_beat).round() as usize) * CHANNELS as usize
    };
    engine.set_loop(enabled, to_offset(start_beat), to_offset(end_beat))
}

/// Compile the selected track into the same persistent native graph used by
/// scheduled playback, then atomically publish it to the output callback.
/// Parsing, VM execution, plugin loading, and graph construction all happen on
/// a blocking worker; the callback only swaps an already-prepared engine.
#[tauri::command]
fn preview_prepare_requested(
    client_id: u64,
    generation: u64,
    engine: State<'_, AudioEngine>,
) -> Result<(), String> {
    engine
        .preview_sender()
        .prepare_requested(client_id, generation)
}

#[tauri::command]
async fn preview_prepare(
    session: Session,
    track_id: u32,
    content: Option<String>,
    start_beat: Option<f64>,
    client_id: u64,
    generation: u64,
    engine: State<'_, AudioEngine>,
) -> Result<(), String> {
    let sender = engine.preview_sender();
    sender.prepare_requested(client_id.clone(), generation)?;

    let prepared = tauri::async_runtime::spawn_blocking(move || {
        prepare_preview_session(session, track_id, content.as_deref(), start_beat.unwrap_or(0.0))
    })
    .await
    .map_err(|e| format!("preview preparation join: {e}"))??;

    sender.swap(client_id, generation, prepared)
}

// Shared by the command worker and regression tests so validation matches audition.
fn prepare_preview_session(
    session: Session,
    track_id: u32,
    content: Option<&str>,
    start_beat: f64,
) -> Result<audio::PreparedPreview, String> {
    if !start_beat.is_finite() { return Err("preview start beat must be finite".into()); }
    let offset = ((start_beat.max(0.0) * 60.0 / session.bpm.max(1.0) * SAMPLE_RATE as f64).round() as usize)
        .saturating_mul(CHANNELS as usize);
    let content = content.unwrap_or("notes");
    let (mut preview_session, max_output_samples) = match content {
        "notes" => (session.for_note_preview(track_id)?, None),
        "audio" | "phrase" => {
            let bpm = session.bpm.max(1.0);
            let (preview, max_beats) = if content == "phrase" {
                session.for_phrase_preview(track_id)?
            } else {
                session.for_audio_preview(track_id)?
            };
            let max_frames =
                (max_beats * 60.0 / bpm * SAMPLE_RATE as f64).ceil() as usize;
            (
                preview,
                Some(max_frames.saturating_mul(CHANNELS as usize))
            )
        }
        other => return Err(format!("unknown preview content {other:?}")),
    };
    apply_plugin_imports(&mut preview_session);
    let source = preview_session.to_lace().map_err(|e| e.to_string())?;
    let config = lovelace::RenderConfig {
        sample_rate: SAMPLE_RATE as f64,
        duration_seconds: 1.0,
        channels: CHANNELS as usize,
        rng_seed: None,
    };
    let core =
        lovelace::prepare_audio_engine_with_base(&source, plugins::plugins_dir(), &config)
            .map_err(|e| format!("preview compile: {e}"))?;
    let prepared = match max_output_samples {
        Some(max_samples) => if content == "phrase" {
            audio::PreparedPreview::from_phrase_engine(core, max_samples)
        } else {
            audio::PreparedPreview::from_audio_engine(core, max_samples)
        },
        None => audio::PreparedPreview::from_engine(core),
    }?;
    Ok(prepared.start_at_output_sample(offset))
}

#[tauri::command]
fn preview_set_sounding(
    client_id: u64,
    generation: u64,
    notes: Vec<audio::PreviewNote>,
    engine: State<'_, AudioEngine>,
) -> Result<(), String> {
    engine
        .preview_sender()
        .set_sounding(client_id, generation, notes)
}

#[tauri::command]
fn preview_set_bend(
    client_id: u64,
    generation: u64,
    semitones: f32,
    engine: State<'_, AudioEngine>,
) -> Result<(), String> {
    engine
        .preview_sender()
        .pitch_bend(client_id, generation, semitones)
}

#[tauri::command]
fn preview_stop_all(
    client_id: u64,
    generation: u64,
    engine: State<'_, AudioEngine>,
) -> Result<(), String> {
    engine.preview_sender().stop_all(client_id, generation)
}

#[tauri::command]
fn preview_dispose(
    client_id: u64,
    generation: u64,
    engine: State<'_, AudioEngine>,
) -> Result<(), String> {
    engine.preview_sender().dispose(client_id, generation)
}

/// Write the session out as a Standard MIDI File (format 1).
#[tauri::command]
fn export_midi(session: Session, path: String) -> Result<(), String> {
    let bytes = midi::session_to_smf(&session);
    std::fs::write(&path, bytes).map_err(|e| format!("write midi: {e}"))
}

/// Build a fresh session from a Standard MIDI File. Each MIDI track with notes
/// becomes one track holding one clip; tempo + time signature come from the
/// first such meta events. The result has no project path — it's "untitled"
/// until the user saves it.
#[tauri::command]
fn import_midi(path: String) -> Result<Session, String> {
    let bytes = std::fs::read(&path).map_err(|e| format!("read midi: {e}"))?;
    midi::smf_to_session(&bytes)
}

/// Parse a `.lace` file and convert it to an editable DAW Session. Lossy on
/// concepts the Session can't model yet (buses, sidechain, multi-synth
/// tracks, pattern transforms, mid-song tempo changes); see
/// `lace_import::import_lace_file` for the full list.
#[tauri::command]
fn import_lace(path: String) -> Result<Session, String> {
    lace_import::import_lace_file(&path)
}

/// Parse, import, and compile an in-memory editor draft before it is allowed to
/// replace the GUI Session. The returned Session is therefore both editable
/// and known to construct the same native audio graph used by playback.
fn evaluate_lace_source_impl(
    source: &str,
    base_dir: Option<&std::path::Path>,
) -> Result<Session, String> {
    let mut session = lace_import::import_lace_source(source, base_dir)?;
    apply_plugin_imports(&mut session);
    if session.tracks.iter().any(|track| !track.is_group) {
        let canonical_source = session.to_lace().map_err(|e| format!("emit: {e}"))?;
        let config = lovelace::RenderConfig {
            sample_rate: SAMPLE_RATE as f64,
            duration_seconds: 1.0,
            channels: CHANNELS as usize,
            rng_seed: None,
        };
        lovelace::prepare_audio_engine_with_base(
            &canonical_source,
            plugins::plugins_dir(),
            &config,
        )
        .map_err(|e| format!("compile: {e}"))?;
    }
    Ok(session)
}

#[tauri::command]
async fn evaluate_lace_source(
    source: String,
    base_dir: Option<String>,
) -> Result<Session, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let base = base_dir.as_deref().map(std::path::Path::new);
        evaluate_lace_source_impl(&source, base)
    })
    .await
    .map_err(|e| format!("source evaluation join: {e}"))?
}

/// Render a `.lace` file end-to-end (parser → HIR → compiler → renderer) and
/// drop the samples into the audio engine for playback. The current Session
/// is untouched — this is a listen-only "audition" of the script, useful for
/// previewing sketches before deciding to import or hand-edit them.
///
/// The render runs on a blocking thread so the UI stays responsive (a full
/// Eurovision-length song with deep effect chains takes several seconds even
/// in release mode). `duration_seconds` is treated as a floor; the underlying
/// renderer extends playback to cover the full scheduled song tail.
#[tauri::command]
async fn audition_lace(path: String, engine: State<'_, AudioEngine>) -> Result<(), String> {
    let cfg = lovelace::RenderConfig {
        sample_rate: SAMPLE_RATE as f64,
        duration_seconds: 3.0,
        channels: CHANNELS as usize,
        rng_seed: None,
    };
    let samples = tauri::async_runtime::spawn_blocking(move || {
        lovelace::render_file_to_samples(&path, &cfg).map_err(|e| format!("audition: {e}"))
    })
    .await
    .map_err(|e| format!("audition join: {e}"))??;
    engine.load_and_play(samples, SAMPLE_RATE, CHANNELS)
}

/// Render the session to a WAV file. When `start_beat`/`end_beat` describe a
/// valid range (`end_beat > start_beat >= 0`, both finite) only those bars are
/// written — the whole song is still rendered, then sliced, so the audio inside
/// the region is bit-for-bit what playback produces. Pass `0.0`/`0.0` (or any
/// empty/negative range) to bounce the whole song.
#[tauri::command]
fn bounce_session(
    mut session: Session,
    path: String,
    start_beat: f64,
    end_beat: f64,
) -> Result<(), String> {
    apply_plugin_imports(&mut session);
    let lace = session.to_lace().map_err(|e| e.to_string())?;
    let duration = estimate_duration_seconds(&session);
    let cfg = lovelace::RenderConfig {
        sample_rate: SAMPLE_RATE as f64,
        duration_seconds: duration,
        channels: CHANNELS as usize,
        rng_seed: None,
    };
    let region = end_beat.is_finite()
        && start_beat.is_finite()
        && start_beat >= 0.0
        && end_beat > start_beat;
    // Render through the plugins base so any `import`ed plugin packages resolve.
    let samples = lovelace::render_to_samples_with_base(&lace, plugins::plugins_dir(), &cfg)
        .map_err(|e| format!("bounce: {e}"))?;
    if !region {
        return lovelace::write_wav(&path, &samples, SAMPLE_RATE, CHANNELS)
            .map_err(|e| format!("bounce: {e}"));
    }
    let frames_per_beat = SAMPLE_RATE as f64 * 60.0 / session.bpm.max(1.0);
    let ch = CHANNELS as usize;
    let lo = ((start_beat * frames_per_beat).round() as usize * ch).min(samples.len());
    let hi = ((end_beat * frames_per_beat).round() as usize * ch).min(samples.len());
    lovelace::write_wav(&path, &samples[lo..hi.max(lo)], SAMPLE_RATE, CHANNELS)
        .map_err(|e| format!("bounce: {e}"))?;
    Ok(())
}

/// Render every (non-folder) track on its own to a separate WAV in `dir`,
/// named after the track. Each stem has the track's own volume / pan / transpose
/// / fx / swing and the master volume applied, but ignores mute / solo (so you
/// always get audio) and the track's parent folder. Returns the written paths.
#[tauri::command]
fn export_stems(session: Session, dir: String) -> Result<Vec<String>, String> {
    let dir = std::path::PathBuf::from(dir);
    let mut written = Vec::new();
    let mut used_names: std::collections::HashSet<String> = std::collections::HashSet::new();
    for track in session.tracks.iter().filter(|t| !t.is_group) {
        // Isolate this track; clear mute/solo so the stem always renders.
        let mut t = track.clone();
        t.muted = false;
        t.solo = false;
        t.group_id = None;
        let mut stem = Session {
            tracks: vec![t],
            ..session.clone()
        };
        apply_plugin_imports(&mut stem);
        let lace = stem.to_lace().map_err(|e| e.to_string())?;
        // All stems share the full song's length so they line up on import.
        let duration = estimate_duration_seconds(&session);
        // De-dup / sanitise the file name.
        let mut base: String = track
            .name
            .chars()
            .map(|c| { if c.is_alphanumeric() || c == ' ' || c == '-' || c == '_' { c } else { '_'
                } })
            .collect();
        base = base.trim().to_string();
        if base.is_empty() {
            base = format!("track_{}", track.id);
        }
        let mut name = base.clone();
        let mut n = 2;
        while !used_names.insert(name.clone()) {
            name = format!("{base} ({n})");
            n += 1;
        }
        let path = dir.join(format!("{name}.wav"));
        let samples = lovelace::render_to_samples_with_base(
            &lace,
            plugins::plugins_dir(),
            &lovelace::RenderConfig {
                sample_rate: SAMPLE_RATE as f64,
                duration_seconds: duration,
                channels: CHANNELS as usize,
                rng_seed: None,
            },
        )
        .map_err(|e| format!("stem {name}: {e}"))?;
        lovelace::write_wav(&path, &samples, SAMPLE_RATE, CHANNELS)
            .map_err(|e| format!("stem {name}: {e}"))?;
        written.push(path.to_string_lossy().into_owned());
    }
    Ok(written)
}

/// One track's playback level envelope: the peak amplitude (linear, mono =
/// max of L/R) of that track's isolated stem, bucketed at [`METER_HZ`] over the
/// whole song's length. The frontend reads `peaks[floor(positionSeconds *
/// METER_HZ)]` to animate the mixer strip meter in sync with the playhead.
#[derive(Debug, Clone, Serialize)]
pub struct TrackLevels {
    pub track_id: u32,
    pub peaks: Vec<f32>,
}

/// How many level buckets per second the envelope carries. Matches the
/// `transport://position` event rate so each bucket lines up with one frame of
/// playhead motion.
const METER_HZ: usize = 30;

/// Render each (non-folder) track in isolation and return a per-track peak
/// envelope (see [`TrackLevels`]). Inaudible tracks (muted, in a muted folder,
/// or not soloed while something else is) get an all-zero envelope without a
/// render. The work runs on a blocking thread so the UI stays responsive.
#[tauri::command]
async fn analyze_levels(session: Session) -> Result<Vec<TrackLevels>, String> {
    tauri::async_runtime::spawn_blocking(move || analyze_levels_impl(&session))
        .await
        .map_err(|e| format!("analyze: {e}"))?
}

fn analyze_levels_impl(session: &Session) -> Result<Vec<TrackLevels>, String> {
    let duration = estimate_duration_seconds(session);
    let total_frames = (duration * SAMPLE_RATE as f64).ceil() as usize;
    let bucket = (SAMPLE_RATE as usize / METER_HZ).max(1);
    let n_buckets = total_frames.div_ceil(bucket).max(1);
    let ch = CHANNELS as usize;

    // Audibility — mirrors `Session::emit`'s `track_active`: solo overrides
    // mute; a member of a soloed folder counts as soloed, a member of a muted
    // folder counts as muted.
    let groups: std::collections::HashMap<u32, &Track> =
        session.tracks.iter().filter(|t| t.is_group).map(|t| (t.id, t)).collect();
    let group_of = |t: &Track| -> Option<&Track> { t.group_id.and_then(|gid| groups.get(&gid).copied()) };
    let any_solo = session.tracks.iter().any(|t| t.solo);
    let audible = |t: &Track| -> bool {
        let g = group_of(t);
        if any_solo {
            t.solo || g.is_some_and(|g| g.solo)
        } else {
            !t.muted && !g.is_some_and(|g| g.muted)
        }
    };

    let mut out = Vec::new();
    for track in session.tracks.iter().filter(|t| !t.is_group) {
        if !audible(track) {
            out.push(TrackLevels { track_id: track.id, peaks: vec![0.0; n_buckets] });
            continue;
        }
        // Isolated stem: this track plus its parent folder (if any), with
        // mute/solo cleared so it always renders — keeping the folder in the
        // session means its volume (static or automated) still folds in.
        let mut t = track.clone();
        t.muted = false;
        t.solo = false;
        let mut tracks = vec![t];
        if let Some(g) = group_of(track) {
            let mut g = g.clone();
            g.muted = false;
            g.solo = false;
            tracks.push(g);
        }
        let mut stem = Session { tracks, ..session.clone() };
        // Bus/duck routing references other tracks by ident; a solo stem doesn't
        // contain them. Ducks are cross-track by nature — irrelevant to (and
        // wrong for) an isolated level render — so drop them. Buses stay (the
        // master mix-matrix may sum them by name) but their inputs are filtered
        // to tracks actually present; a verbatim-source bus flips to synthesized
        // emit, since its source would re-emit the now-dangling idents.
        stem.ducks.clear();
        let present: std::collections::HashSet<u32> = stem.tracks.iter().map(|t| t.id).collect();
        for bus in &mut stem.buses {
            let before = bus.inputs.len();
            bus.inputs.retain(|id| present.contains(id));
            if bus.inputs.len() != before && bus.source.is_some() {
                bus.modified = true;
            }
        }
        apply_plugin_imports(&mut stem);
        let lace = stem.to_lace().map_err(|e| e.to_string())?;
        let samples = lovelace::render_to_samples_with_base(
            &lace,
            plugins::plugins_dir(),
            &lovelace::RenderConfig {
                sample_rate: SAMPLE_RATE as f64,
                duration_seconds: duration,
                channels: ch,
                rng_seed: None,
            },
        )
        .map_err(|e| format!("analyze {}: {e}", track.name))?;
        let mut peaks = vec![0.0f32; n_buckets];
        for (i, frame) in samples.chunks_exact(ch).enumerate() {
            let b = (i / bucket).min(n_buckets - 1);
            let p = frame.iter().fold(0.0f32, |m, &s| m.max(s.abs()));
            if p > peaks[b] {
                peaks[b] = p;
            }
        }
        out.push(TrackLevels { track_id: track.id, peaks });
    }
    Ok(out)
}

fn estimate_duration_seconds(session: &Session) -> f64 {
    let beats_per_bar = session.time_signature.0 as f64;
    let max_bars = session
        .tracks
        .iter()
        .flat_map(|t| t.clips.iter())
        .map(|c| (c.start_bars + c.length_bars).ceil() as u32)
        .max()
        .unwrap_or(1)
        .max(1) as f64;
    let total_beats = max_bars * beats_per_bar;
    let secs = total_beats * 60.0 / session.bpm;
    secs + 0.5 // small tail for envelope releases
}

/// Start capturing from the default microphone. `start_beat` is the transport
/// position (in beats) at the moment recording begins — it rides through to the
/// clip placed on `stop_recording`. Returns the input device's native format so
/// the UI can show it. Short valid-WAV segments checkpoint the capture until
/// `stop_recording` stitches them into its normal durable take.
///
/// `count_in_secs` (sprint 569) is the metronome-only preamble before the take:
/// the stream opens immediately (during the count-in) and `stop_recording` trims
/// exactly that many seconds off the front so the take starts at `start_beat`.
///
/// `device` picks the input by name (sprint 572); a missing/absent name falls
/// back to the system default. The standalone input meter is stopped first so
/// the device isn't opened twice — the capture stream then feeds the same shared
/// `InputLevel`, keeping the armed-track meter live through the take.
#[tauri::command]
fn start_recording(
    start_beat: f64,
    count_in_secs: Option<f64>,
    device: Option<String>,
    recorder: State<'_, Recorder>,
    meter: State<'_, InputMeter>,
    monitor: State<'_, Arc<MonitorBus>>,
) -> Result<RecordInfo, String> {
    meter.stop();
    recorder.start(
        start_beat,
        count_in_secs.unwrap_or(0.0),
        device,
        meter.shared_level(),
        monitor.inner().clone(),
    )
}

/// Publish the newest bounded piece of an in-flight microphone take as a valid
/// WAV segment. Encoding and syncing happen off the real-time callback.
#[tauri::command]
fn checkpoint_recording(
    app: AppHandle,
    recorder: State<'_, Recorder>,
) -> Result<Option<RecordCheckpoint>, String> {
    recorder.checkpoint(&recovery::recording_checkpoints_dir(&app)?)
}

/// Abort a capture deliberately and return its recovery-owned segments. The
/// frontend removes them only after it durably publishes that cancellation.
#[tauri::command]
fn cancel_recording(
    recorder: State<'_, Recorder>,
    meter: State<'_, InputMeter>,
) -> Result<Vec<String>, String> {
    let paths = recorder.cancel()?;
    meter.stop();
    Ok(paths
        .into_iter()
        .map(|path| path.to_string_lossy().into_owned())
        .collect())
}

/// Enumerate the host's input devices (name + default flag) for the Rec-button
/// device picker (sprint 572).
#[tauri::command]
fn list_input_devices() -> Result<Vec<InputDeviceInfo>, String> {
    recording::list_input_devices()
}

/// Start a lightweight input-monitoring stream so the frontend meter can show
/// live input level while a track is armed (no recording). Returns the device's
/// native format. `device` is the chosen input name (or default).
#[tauri::command]
fn start_input_meter(
    device: Option<String>,
    meter: State<'_, InputMeter>,
    monitor: State<'_, Arc<MonitorBus>>,
) -> Result<RecordInfo, String> {
    meter.start(device, monitor.inner().clone())
}

/// Stop the input-monitoring stream and drop the level to silence.
#[tauri::command]
fn stop_input_meter(meter: State<'_, InputMeter>) {
    meter.stop();
}

/// Enable or disable input monitoring (passthrough of the armed track's input
/// to the output so a singer hears themselves — sprint 575). Default OFF
/// (feedback risk on laptop speakers). The flag lives on the shared
/// `MonitorBus` the input producer and output consumer both hold.
#[tauri::command]
fn set_input_monitoring(enabled: bool, monitor: State<'_, Arc<MonitorBus>>) {
    monitor.set_enabled(enabled);
}

/// Current input peak (linear 0..1+), polled by the frontend meter.
#[tauri::command]
fn get_input_level(meter: State<'_, InputMeter>) -> f32 {
    meter.level()
}

/// Enumerate the host's MIDI input ports (names) for the Rec-button port picker
/// (sprint 573).
#[tauri::command]
fn list_midi_inputs() -> Result<Vec<String>, String> {
    midi_input::list_midi_inputs()
}

/// Start listening for live MIDI on `port` (or the first available), forwarding
/// note-on/note-off to the frontend over the `midi://event` Tauri event. The
/// frontend voices the armed track's instrument and captures a take. Returns the
/// name of the port actually opened. Re-opening the same port is a no-op.
#[tauri::command]
fn start_midi_input(
    app: AppHandle,
    port: Option<String>,
    listener: State<'_, MidiListener>,
) -> Result<String, String> {
    listener.start(app, port)
}

/// Stop the live MIDI-input listener (close the port).
#[tauri::command]
fn stop_midi_input(listener: State<'_, MidiListener>) {
    listener.stop();
}

/// Stop the in-progress capture and write it to a WAV. `dir` is where the file
/// lands — the frontend passes the saved project's folder when there is one, or
/// falls back to a per-user recordings directory otherwise. Returns the written
/// path plus the metadata needed to place and size an audio clip.
#[tauri::command]
fn stop_recording(
    app: AppHandle,
    dir: Option<String>,
    recorder: State<'_, Recorder>,
    meter: State<'_, InputMeter>,
) -> Result<RecordResult, String> {
    let dir = match dir {
        Some(d) if !d.trim().is_empty() => std::path::PathBuf::from(d),
        _ => default_recordings_dir(&app)?,
    };
    let result = recorder.stop(&dir);
    // The capture stream (which was feeding the shared level) is gone; drop the
    // meter to silence. If the track is still armed the frontend re-opens the
    // standalone monitor stream.
    meter.stop();
    result
}

/// Where recordings go when the project hasn't been saved yet (so there's no
/// project folder to co-locate them with): a stable per-user scratch folder.
fn default_recordings_dir(app: &AppHandle) -> Result<std::path::PathBuf, String> {
    app.path()
        .app_local_data_dir()
        .map(|dir| dir.join("recordings"))
        .map_err(|error| format!("recordings directory: {error}"))
}

/// Promote a crash-recovered segment prefix into the normal recordings area.
/// Source paths are constrained to Lovelace's private recovery directory.
#[tauri::command]
fn recover_recording_checkpoints(
    app: AppHandle,
    segment_paths: Vec<String>,
    start_beat: f64,
    dir: Option<String>,
) -> Result<RecordResult, String> {
    let paths = recovery::checked_recording_paths(&app, &segment_paths)?;
    let output_dir = match dir {
        Some(dir) if !dir.trim().is_empty() => std::path::PathBuf::from(dir),
        _ => default_recordings_dir(&app)?,
    };
    recording::recover_segments(&paths, &output_dir, start_beat)
}

/// Remove recovery-only segments after both Session slots own a normal WAV.
#[tauri::command]
fn delete_recording_checkpoints(
    app: AppHandle,
    segment_paths: Vec<String>,
) -> Result<(), String> {
    recovery::delete_recording_paths(&app, &segment_paths)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let handle = app.handle().clone();
            // One shared monitoring bus: the output engine drains it, the input
            // streams feed it. Cloned into both so the passthrough crosses the
            // two audio callbacks over a lock-free ring (sprint 575).
            let monitor = Arc::new(MonitorBus::new());
            let engine = AudioEngine::new(handle, monitor.clone()).map_err(|e| e.to_string())?;
            app.manage(engine);
            app.manage(Recorder::default());
            app.manage(InputMeter::default());
            app.manage(MidiListener::default());
            app.manage(monitor);
            app.manage(sound_search::SoundSearchState::default());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            sound_search::sound_search_available,
            sound_search::search_sounds,
            emit_lace,
            new_project_session,
            demo_project_session,
            save_project,
            open_project,
            project_extension,
            read_wav_duration,
            read_wav_peaks,
            transport_play,
            transport_swap,
            transport_resume,
            transport_pause,
            transport_stop,
            transport_seek,
            transport_set_loop,
            preview_prepare,
            preview_prepare_requested,
            preview_set_sounding,
            preview_set_bend,
            preview_stop_all,
            preview_dispose,
            bounce_session,
            export_stems,
            analyze_levels,
            export_midi,
            import_midi,
            audition_lace,
            import_lace,
            evaluate_lace_source,
            start_recording,
            checkpoint_recording,
            cancel_recording,
            stop_recording,
            recover_recording_checkpoints,
            delete_recording_checkpoints,
            list_input_devices,
            start_input_meter,
            stop_input_meter,
            set_input_monitoring,
            get_input_level,
            list_midi_inputs,
            start_midi_input,
            stop_midi_input,
            plugins::list_plugins,
            recents::recents_get,
            recents::recents_push,
            recents::recents_clear,
            recovery::recovery_get,
            recovery::recovery_put,
            recovery::recovery_clear,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phrase_preview_command_prepares_migrated_midi_payload() {
        let mut session = default_session();
        session.tracks.truncate(1);
        let track = &mut session.tracks[0];
        track.instrument = "sine(@pitch)".into();
        track.source_synth = None;
        track.clips = vec![session::Clip {
            id: 1,
            start_bars: 0.0,
            length_bars: 10.5,
            notes: (0..24).map(|index| session::Note {
                pitch: 60,
                start_beats: 2.0 + index as f64,
                length_beats: 0.5,
                velocity: 0.8,
                ..session::Note::default()
            }).collect(),
            ..session::Clip::default()
        }];
        let track_id = track.id;
        let mut payload = serde_json::to_value(&session).unwrap();
        // Canvas editor IDs are negative; phrasePreviewSession replaces this
        // ephemeral ID with a positive native clip ID before IPC.
        payload["tracks"][0]["clips"][0]["id"] = serde_json::json!(-2);
        assert!(serde_json::from_value::<Session>(payload.clone()).is_err());
        payload["tracks"][0]["clips"][0]["id"] = serde_json::json!(1);
        let native: Session = serde_json::from_value(payload).unwrap();
        prepare_preview_session(native, track_id, Some("phrase"), 0.0)
            .expect("scheduled MIDI phrase passes the command's preparation and validation");
    }

    #[test]
    fn phrase_preview_compiles_a_sound_with_sound_effects() {
        let mut session = default_session();
        session.tracks.truncate(1);
        let track = &mut session.tracks[0];
        // The shape soundExpressionEffects.ts writes after "Add sound effect".
        track.instrument = "saw(@pitch) -> lpf(800, 0.5) -> adsr(0.01, 0.2, 0.6, 0.3) \
            /* lovelace:sound-effects */ -> drive(0.3, 1)".into();
        track.source_synth = None;
        track.clips = vec![session::Clip {
            id: 1,
            start_bars: 0.0,
            length_bars: 1.0,
            notes: vec![session::Note { pitch: 65, start_beats: 0.0, length_beats: 1.0, velocity: 0.8, ..session::Note::default() }],
            ..session::Clip::default()
        }];
        let track_id = track.id;
        prepare_preview_session(session, track_id, Some("phrase"), 0.0)
            .expect("a sound with an effect rack compiles for preview");
    }

    /// `playableContent.ts` mirrors these rules so the DAW can say why a
    /// phrase is silent before it asks the engine to prepare it.
    #[test]
    fn phrase_preview_treats_muted_and_out_of_range_notes_as_nothing_to_play() {
        let phrase_with = |notes: Vec<session::Note>| {
            let mut session = default_session();
            session.tracks.truncate(1);
            let track = &mut session.tracks[0];
            track.instrument = "sine(@pitch)".into();
            track.source_synth = None;
            track.clips = vec![session::Clip { id: 1, start_bars: 0.0, length_bars: 1.0, notes, ..session::Clip::default() }];
            let track_id = track.id;
            prepare_preview_session(session, track_id, Some("phrase"), 0.0)
        };
        let note = |start_beats: f64, length_beats: f64, muted: bool| session::Note {
            pitch: 60, start_beats, length_beats, velocity: 0.8, muted, ..session::Note::default()
        };
        let nothing = "phrase preview preparation found no playable notes or audio";

        assert_eq!(phrase_with(vec![]).err().as_deref(), Some(nothing));
        assert_eq!(phrase_with(vec![note(0.0, 1.0, true), note(1.0, 1.0, true)]).err().as_deref(), Some(nothing));
        assert_eq!(phrase_with(vec![note(4.0, 1.0, false)]).err().as_deref(), Some(nothing));
        assert_eq!(phrase_with(vec![note(0.0, 0.0, false)]).err().as_deref(), Some(nothing));
        assert!(phrase_with(vec![note(0.0, 1.0, true), note(3.5, 1.0, false)]).is_ok());
    }

    #[test]
    fn source_evaluation_keeps_invalid_drafts_out_of_the_session() {
        let valid = r#"
            synth Lead { out = saw(@pitch) }
            pattern hook = { C4:1/4 >> E4:1/4 >> G4:1/2 }
            track lead_track { Lead plays hook }
            section main { lead_track }
            song sketch { main }
            play(sketch)
        "#;
        let session = evaluate_lace_source_impl(valid, None).expect("valid source evaluates");
        assert_eq!(session.tracks.len(), 1);
        assert_eq!(session.tracks[0].clips[0].notes.len(), 3);

        let error = evaluate_lace_source_impl("song broken {", None)
            .expect_err("invalid source must not produce a replacement session");
        assert!(error.contains("parse errors"), "unexpected error: {error}");
    }

    #[test]
    fn analyze_levels_one_envelope_per_non_group_track() {
        let session = default_session();
        let n_tracks = session.tracks.iter().filter(|t| !t.is_group).count();
        let levels = analyze_levels_impl(&session).expect("analyze");
        assert_eq!(levels.len(), n_tracks);
        // Every envelope has the same length (covers the whole song).
        let len = levels[0].peaks.len();
        assert!(len > 0);
        assert!(levels.iter().all(|l| l.peaks.len() == len));
        // The default project has audible notes, so at least one bucket of at
        // least one track is non-silent.
        assert!(levels.iter().any(|l| l.peaks.iter().any(|&p| p > 1e-4)));
    }

    #[test]
    fn analyze_levels_muted_track_is_all_zero() {
        let mut session = default_session();
        // Mute the first non-group track; its envelope should be flat zero
        // while the others still carry signal.
        let muted_id = {
            let t = session.tracks.iter_mut().find(|t| !t.is_group).unwrap();
            t.muted = true;
            t.id
        };
        let levels = analyze_levels_impl(&session).expect("analyze");
        let muted = levels.iter().find(|l| l.track_id == muted_id).unwrap();
        assert!(muted.peaks.iter().all(|&p| p == 0.0));
    }

    /// The waveform a DAW audio clip draws comes from `read_wav_peaks`. Verify
    /// it reflects a known envelope: a WAV that is loud in its first half and
    /// silent in its second must produce high early buckets and ~0 late ones.
    #[test]
    fn read_wav_peaks_tracks_the_envelope() {
        let sr = 44100u32;
        let half = sr as usize; // 1s loud + 1s silent
        let mut data: Vec<u8> = Vec::with_capacity((half * 2) * 2);
        for i in 0..(half * 2) {
            let v: i16 = if i < half {
                let t = i as f64 / sr as f64;
                (0.9 * (2.0 * std::f64::consts::PI * 220.0 * t).sin() * 32767.0) as i16
            } else {
                0
            };
            data.extend_from_slice(&v.to_le_bytes());
        }
        let data_len = data.len() as u32;
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"RIFF");
        bytes.extend_from_slice(&(36 + data_len).to_le_bytes());
        bytes.extend_from_slice(b"WAVE");
        bytes.extend_from_slice(b"fmt ");
        bytes.extend_from_slice(&16u32.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes()); // PCM
        bytes.extend_from_slice(&1u16.to_le_bytes()); // mono
        bytes.extend_from_slice(&sr.to_le_bytes());
        bytes.extend_from_slice(&(sr * 2).to_le_bytes());
        bytes.extend_from_slice(&2u16.to_le_bytes());
        bytes.extend_from_slice(&16u16.to_le_bytes());
        bytes.extend_from_slice(b"data");
        bytes.extend_from_slice(&data_len.to_le_bytes());
        bytes.extend_from_slice(&data);

        let path = std::env::temp_dir().join(format!("lovelace_peaks_{}.wav", std::process::id()));
        std::fs::write(&path, &bytes).unwrap();
        let peaks = read_wav_peaks(path.to_string_lossy().to_string(), 64).expect("peaks");
        let _ = std::fs::remove_file(&path);

        // Mono source: only the combined (`left`) lane, no separate right.
        assert!(peaks.right.is_none(), "mono source must not have a right lane");
        let left = peaks.left;
        assert_eq!(left.len(), 64);
        // Early buckets (loud half) are near full scale...
        assert!(left[5] > 0.5, "early bucket should be loud, got {}", left[5]);
        // ...late buckets (silent half) are ~0.
        assert!(left[60] < 0.05, "late bucket should be silent, got {}", left[60]);
        // Every value is normalised to [0, 1].
        assert!(left.iter().all(|&p| (0.0..=1.0).contains(&p)));
    }

    /// A stereo source must return SEPARATE L/R envelopes, and they must reflect
    /// the true per-channel image: a clip loud on the left channel and silent on
    /// the right must produce a loud `left` lane and a ~0 `right` lane. A combined
    /// max would hide this separation, so the dual-lane display depends on it.
    #[test]
    fn read_wav_peaks_separates_stereo_channels() {
        let sr = 44100u32;
        let frames = sr as usize; // 1s
        // Interleaved L/R: left channel loud (220Hz sine), right channel silent.
        let mut data: Vec<u8> = Vec::with_capacity(frames * 2 * 2);
        for i in 0..frames {
            let t = i as f64 / sr as f64;
            let l: i16 = (0.9 * (2.0 * std::f64::consts::PI * 220.0 * t).sin() * 32767.0) as i16;
            let r: i16 = 0;
            data.extend_from_slice(&l.to_le_bytes());
            data.extend_from_slice(&r.to_le_bytes());
        }
        let data_len = data.len() as u32;
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"RIFF");
        bytes.extend_from_slice(&(36 + data_len).to_le_bytes());
        bytes.extend_from_slice(b"WAVE");
        bytes.extend_from_slice(b"fmt ");
        bytes.extend_from_slice(&16u32.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes()); // PCM
        bytes.extend_from_slice(&2u16.to_le_bytes()); // stereo
        bytes.extend_from_slice(&sr.to_le_bytes());
        bytes.extend_from_slice(&(sr * 4).to_le_bytes()); // byte rate (2ch * 2 bytes)
        bytes.extend_from_slice(&4u16.to_le_bytes()); // block align
        bytes.extend_from_slice(&16u16.to_le_bytes());
        bytes.extend_from_slice(b"data");
        bytes.extend_from_slice(&data_len.to_le_bytes());
        bytes.extend_from_slice(&data);

        let path = std::env::temp_dir()
            .join(format!("lovelace_peaks_stereo_{}.wav", std::process::id()));
        std::fs::write(&path, &bytes).unwrap();
        let peaks = read_wav_peaks(path.to_string_lossy().to_string(), 64).expect("peaks");
        let _ = std::fs::remove_file(&path);

        let right = peaks.right.expect("stereo source must have a right lane");
        assert_eq!(peaks.left.len(), 64);
        assert_eq!(right.len(), 64);
        // Left channel is loud; right channel is silent — the separation is visible.
        assert!(peaks.left[5] > 0.5, "left lane should be loud, got {}", peaks.left[5]);
        assert!(right.iter().all(|&p| p < 0.05), "right lane should be silent");
    }
}
