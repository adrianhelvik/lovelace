//! Parallel multi-frame rendering, multi-shot sequences with transitions & audio,
//! timestamped filmstrips, and video encoding (`mp4`, `webm`, `gif`, `mov`, or
//! PNG sequence) for Strøk Motion.

pub mod media;
mod preview;
mod shelf;
mod soundtrack;
mod watch;

pub use preview::{Layer, Preview, PreviewClock, PreviewInfo, PreviewShot, Room, Thing};
pub use watch::{watch_animation, AudioCache};

pub use soundtrack::{frame_time, host_time, Heard, HostAudio, Wanted};
use soundtrack::{Document, Soundtrack};

use std::io::{BufWriter, Read, Write};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use anyhow::{bail, Context, Result};
use lovelace::audio::beat_map::BeatMap;
use lovelace::audition::{Passage, Position};
use lovelace::video::{
    analyze_wav_for_video, render_source_for_video, VideoAudioBundle, VideoSection,
};
use strok_core::animate::{evaluate_source_at, Sequence, TimeContext, TimeValue, Transition};
use strok_core::{dsl_parse, resolve, scene::Scene};
use strok_render::{
    contact_sheet, encode_rgba_png, stamp_timestamp_badge, target_dimensions, RenderContext,
    RenderOptions, SheetOptions, SheetTile,
};

use crate::media::VideoMediaCache;

pub fn parse_passage(
    range: Option<&str>,
    section: Option<&str>,
    duration: Option<f64>,
) -> Result<Option<Passage>> {
    match (range, section, duration) {
        (None, None, _) => Ok(None),
        (Some(raw), None, None) => raw
            .parse()
            .map(Some)
            .map_err(|e: String| anyhow::anyhow!("invalid range: {e}")),
        (None, Some(name), None) => Ok(Some(Passage::Section(name.to_owned()))),
        _ => bail!("choose only one of range, section and duration"),
    }
}

#[derive(Debug, Clone, Default)]
pub struct AnimateOptions {
    pub duration: Option<f64>,
    pub passage: Option<Passage>,
    pub fps: Option<f64>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub background: Option<String>,
    pub color: Option<String>,
    pub scheme: Option<String>,
    pub crf: Option<u8>,
    pub workers: Option<usize>,
    /// The share of their samples that worlds are drawn with, for drafts.
    pub world_samples: Option<f64>,
    pub audio: Option<PathBuf>,
    pub audio_cache: Option<AudioCache>,
    /// Musical clock for silent scenes without an authored tempo.
    pub host_clock: Option<(BeatMap, f64)>,
    /// The parts of the host's song, for documents without a soundtrack.
    pub host_sections: Vec<VideoSection>,
    /// The signals of the host's song, for documents without a soundtrack.
    pub host_audio: Option<HostAudio>,
    /// Duration for a static document when no other duration is available.
    pub fallback_duration: Option<f64>,
    /// Mix WAV to mux when the document and options specify no soundtrack.
    /// Used only during video encoding, without affecting the clock or duration.
    pub fallback_audio: Option<PathBuf>,
    /// Called after every frame with how many are done, how many there are and
    /// the seconds it has taken.
    pub progress: Option<fn(u32, u32, f64)>,
}

#[derive(Debug, Clone)]
pub struct VideoReport {
    pub out_path: PathBuf,
    pub width: u32,
    pub height: u32,
    pub frames: u32,
    pub fps: f64,
    pub duration: f64,
    pub elapsed_secs: f64,
}

#[derive(Debug, Clone, Copy)]
enum VideoFormat {
    Mp4,
    Webm,
    Gif,
}

impl VideoFormat {
    fn from_path(path: &Path) -> Result<Self> {
        let ext = path
            .extension()
            .and_then(|s| s.to_str())
            .map(|s| s.to_ascii_lowercase());
        match ext.as_deref() {
            Some("mp4") | Some("mov") | Some("m4v") => Ok(Self::Mp4),
            Some("webm") => Ok(Self::Webm),
            Some("gif") => Ok(Self::Gif),
            Some(other) => bail!(
                "unsupported video extension '.{}' (supported: .mp4, .mov, .webm, .gif; \
                 use --filmstrip for a contact-sheet PNG or --frames-dir for a PNG sequence)",
                other
            ),
            None => bail!(
                "output path '{}' needs a file extension (.mp4, .mov, .webm, or .gif)",
                path.display()
            ),
        }
    }
}

/// True when `path` is a Lovelace score (`.lace` or `.lovelace`).
fn is_lovelace_path(path: &Path) -> bool {
    matches!(
        path.extension()
            .and_then(|s| s.to_str())
            .map(|s| s.to_ascii_lowercase())
            .as_deref(),
        Some("lace" | "lovelace")
    )
}

/// True when `path` is a `.wav` audio file.
fn is_wav_path(path: &Path) -> bool {
    matches!(
        path.extension()
            .and_then(|s| s.to_str())
            .map(|s| s.to_ascii_lowercase())
            .as_deref(),
        Some("wav")
    )
}

/// Render a `.lace` score in-process (or analyze a `.wav` file) into a shared
/// [`VideoAudioBundle`] with tempo map, sections, and per-frame reactive envelopes.
fn load_audio_bundle(
    path: &Path,
    fps: f64,
    bpm_hint: Option<f64>,
) -> Result<Option<Arc<VideoAudioBundle>>> {
    if !path.exists() {
        bail!("audio file '{}' not found", path.display());
    }
    if is_lovelace_path(path) {
        let source = std::fs::read_to_string(path)
            .with_context(|| format!("failed to read Lovelace score '{}'", path.display()))?;
        return Ok(Some(Arc::new(load_score(path, &source, fps)?)));
    }
    if is_wav_path(path) {
        let bundle = analyze_wav_for_video(path, fps, bpm_hint).map_err(|e| {
            anyhow::anyhow!("failed to analyze WAV audio '{}': {e}", path.display())
        })?;
        return Ok(Some(Arc::new(bundle)));
    }
    Ok(None)
}

/// Render the text of the score that is saved at `path`.
fn load_score(path: &Path, source: &str, fps: f64) -> Result<VideoAudioBundle> {
    let base = path.parent().map(Path::to_owned);
    let made = if watch::self_contained(source) {
        shelf::song(source, base, fps)
    } else {
        render_source_for_video(source, base, fps, None)
    };
    made.with_context(|| format!("failed to render Lovelace score '{}'", path.display()))
}

/// Removes temporary materialized `.wav` files (rendered from `.lace`) on drop.
struct TempFileGuard(PathBuf);

impl Drop for TempFileGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Materialize an ffmpeg-readable audio path. For `.lace` scores, writes the
/// already-rendered in-process PCM samples (sliced to `span` when rendering a
/// passage) to a temporary WAV cleaned up on drop.
fn prepare_ffmpeg_audio_input(
    audio_path: &Path,
    bundle: Option<&VideoAudioBundle>,
    slice_range: Option<(f64, f64)>,
) -> Result<(PathBuf, Option<TempFileGuard>, bool)> {
    if is_lovelace_path(audio_path) {
        let b = bundle.ok_or_else(|| {
            anyhow::anyhow!("Lovelace score '{}' was not rendered", audio_path.display())
        })?;
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let tmp = std::env::temp_dir().join(format!(
            "strok-lovelace-{}-{}.wav",
            std::process::id(),
            nanos
        ));
        let channels = b.channels.max(1);
        let (samples, pre_sliced) = if let Some((start_s, end_s)) = slice_range {
            let sr = f64::from(b.sample_rate);
            let total_frames = b.samples.len() / channels;
            let f0 = ((start_s.max(0.0) * sr).round() as usize).min(total_frames);
            let f1 = (((end_s.max(start_s) + 0.1) * sr).ceil() as usize).min(total_frames);
            (&b.samples[f0 * channels..f1 * channels], true)
        } else {
            (b.samples.as_slice(), false)
        };
        lovelace::write_wav(&tmp, samples, b.sample_rate, channels as u16)
            .map_err(|e| anyhow::anyhow!("failed to write temporary Lovelace WAV: {e}"))?;
        return Ok((tmp.clone(), Some(TempFileGuard(tmp)), pre_sliced));
    }
    if !audio_path.exists() {
        bail!("audio file '{}' not found", audio_path.display());
    }
    Ok((audio_path.to_path_buf(), None, false))
}

/// Preloaded shot inside a compiled [`SequencePlan`].
struct LoadedShot {
    index: usize,
    path: PathBuf,
    authored_path: String,
    source: String,
    start: f64,
    end: f64,
    duration: f64,
    section: Option<String>,
    transition_in: Transition,
    scheme: Option<String>,
    has_world: bool,
}

/// Either a single animated `.strok` scene or a multi-shot `sequence` movie.
enum RenderPlan {
    Single {
        source: String,
        file_path: Option<PathBuf>,
        duration: f64,
        fps: f64,
        doc_w: f64,
        doc_h: f64,
        track: Soundtrack,
        note: Option<String>,
        has_world: bool,
    },
    Sequence {
        shots: Vec<LoadedShot>,
        duration: f64,
        fps: f64,
        doc_w: f64,
        doc_h: f64,
        track: Soundtrack,
    },
}

impl RenderPlan {
    /// The plan for something that is exported, which needs a song that works.
    fn build(source: &str, file_path: Option<&Path>, opts: &AnimateOptions) -> Result<Self> {
        let plan = Self::build_with_fallback(source, file_path, opts, opts.fallback_duration)?;
        plan.track().require_song()?;
        Ok(plan)
    }

    /// The plan for a preview. See [`Soundtrack::require_song`].
    fn build_with_fallback(
        source: &str,
        file_path: Option<&Path>,
        opts: &AnimateOptions,
        fallback_duration: Option<f64>,
    ) -> Result<Self> {
        if dsl_parse::declares_sequence(source) {
            let base_scene = parse_scene(source, file_path, TimeContext::default())?;
            if let Some(seq) = base_scene.sequence {
                return Self::build_sequence(
                    seq,
                    Document {
                        source,
                        file: file_path,
                    },
                    base_scene.document_size.w,
                    base_scene.document_size.h,
                    opts,
                );
            }
        }

        let header =
            dsl_parse::parse_timeline_header(source).context("failed to parse .strok document")?;
        let fps = opts
            .fps
            .or_else(|| header.as_ref().and_then(|header| header.fps))
            .unwrap_or(30.0);
        if fps <= 0.0 || !fps.is_finite() {
            bail!("animation fps must be greater than 0");
        }

        let document = Document {
            source,
            file: file_path,
        };
        let track = Soundtrack::for_timeline(header.as_ref(), document, fps, opts)?;
        let duration = opts
            .duration
            .or_else(|| track.timeline_duration(header.as_ref()))
            .or_else(|| track.bundle.as_ref().map(|b| b.duration_s))
            .or(fallback_duration);
        let base_scene = parse_scene(
            source,
            file_path,
            track.timeline_context(0.0, duration.unwrap_or_default(), fps),
        )?;
        let duration = duration.ok_or_else(|| {
            anyhow::anyhow!(
                "animation duration is not set — add a `timeline duration=6s fps=30` block \
                 to the .strok file, attach a `.lace` soundtrack, or pass --duration"
            )
        })?;
        if duration <= 0.0 || !duration.is_finite() {
            bail!("animation duration must be greater than 0");
        }

        Ok(Self::Single {
            source: source.to_owned(),
            file_path: file_path.map(Path::to_owned),
            duration,
            fps,
            doc_w: base_scene.document_size.w,
            doc_h: base_scene.document_size.h,
            note: base_scene.empty_picture_note(),
            has_world: base_scene.has_world(),
            track,
        })
    }

    fn build_sequence(
        seq: Sequence,
        document: Document<'_>,
        doc_w: f64,
        doc_h: f64,
        opts: &AnimateOptions,
    ) -> Result<Self> {
        let base_dir = document
            .file
            .and_then(|p| p.parent())
            .unwrap_or_else(|| Path::new("."));

        let fps = opts.fps.unwrap_or(seq.fps);
        if fps <= 0.0 || !fps.is_finite() {
            bail!("sequence fps must be greater than 0");
        }

        let audio = seq.audio.as_ref().map(|rel| base_dir.join(rel));
        let track = Soundtrack::load(document, audio, fps, seq.bpm, opts)?;
        let sections = track.sections();
        let mut used_sections = vec![false; sections.len()];

        let mut shots: Vec<LoadedShot> = Vec::with_capacity(seq.shots.len());
        let mut cursor = 0.0_f64;

        for (idx, shot) in seq.shots.into_iter().enumerate() {
            let shot_path = base_dir.join(&shot.path);
            let shot_source = std::fs::read_to_string(&shot_path).with_context(|| {
                format!(
                    "sequence shot {} failed to read '{}'",
                    idx + 1,
                    shot_path.display()
                )
            })?;
            let parsed_shot = dsl_parse::parse_file_with_path(&shot_source, &shot_path)
                .with_context(|| {
                    format!(
                        "sequence shot {} failed to parse '{}'",
                        idx + 1,
                        shot_path.display()
                    )
                })?;

            let (start, end, duration) = if let Some(ref sec_name) = shot.section {
                if sections.is_empty() {
                    bail!(
                        "shot {} ('{}') requests `section={}`, but no Lovelace `.lace` soundtrack with named sections is attached",
                        idx + 1,
                        shot.path,
                        sec_name
                    );
                }
                let matched_idx = sections
                    .iter()
                    .enumerate()
                    .find(|(i, s)| !used_sections[*i] && s.name == *sec_name)
                    .or_else(|| {
                        sections
                            .iter()
                            .enumerate()
                            .find(|(_, s)| s.name == *sec_name)
                    })
                    .map(|(i, _)| i);
                let Some(si) = matched_idx else {
                    let available: Vec<&str> = sections.iter().map(|s| s.name.as_str()).collect();
                    bail!(
                        "shot {} ('{}') references unknown Lovelace section '{}' (available sections: {})",
                        idx + 1,
                        shot.path,
                        sec_name,
                        available.join(", ")
                    );
                };
                used_sections[si] = true;
                let sec = &sections[si];
                let raw_start = sec.start_s;
                let raw_end = sec.end_s.max(raw_start + 1e-3);
                let raw_dur = raw_end - raw_start;

                // Center overlapping transitions across the exact musical barline
                // so subsequent sections never drift out of sync with the score.
                let overlap = track.overlap(raw_start, &shot.transition);
                let mut start = raw_start;
                if idx > 0 && overlap > 0.0 {
                    let prev_dur = shots[idx - 1].duration;
                    let half = (overlap * 0.5).min(prev_dur * 0.4).min(raw_dur * 0.4);
                    shots[idx - 1].end += half;
                    shots[idx - 1].duration = shots[idx - 1].end - shots[idx - 1].start;
                    start = (raw_start - half).max(0.0);
                }
                let end = raw_end;
                cursor = cursor.max(end);
                (start, end, end - start)
            } else {
                let duration = shot
                    .duration
                    .or_else(|| parsed_shot.timeline.as_ref().map(|tl| TimeValue::Seconds(tl.duration)))
                    .ok_or_else(|| {
                        anyhow::anyhow!(
                            "shot {} ('{}') has no duration — set `duration=...`, `section=...`, or add a `timeline` block inside it",
                            idx + 1,
                            shot.path
                        )
                    })?;

                let start = if idx == 0 {
                    0.0
                } else {
                    let prev_dur = shots[idx - 1].duration;
                    let overlap = track
                        .overlap(cursor, &shot.transition)
                        .min(prev_dur * 0.5)
                        .min((track.end(cursor, duration) - cursor) * 0.5);
                    (cursor - overlap).max(0.0)
                };
                let end = track.end(start, duration);
                cursor = end;
                (start, end, end - start)
            };

            shots.push(LoadedShot {
                index: idx,
                path: shot_path,
                authored_path: shot.path,
                source: shot_source,
                start,
                end,
                duration,
                section: shot.section,
                transition_in: shot.transition,
                scheme: shot.scheme,
                has_world: parsed_shot.has_world(),
            });
        }

        let total_duration = opts.duration.unwrap_or(cursor);
        if total_duration <= 0.0 || !total_duration.is_finite() {
            bail!("sequence total duration must be greater than 0");
        }

        Ok(Self::Sequence {
            shots,
            duration: total_duration,
            fps,
            doc_w,
            doc_h,
            track,
        })
    }

    fn duration(&self) -> f64 {
        match self {
            Self::Single { duration, .. } | Self::Sequence { duration, .. } => *duration,
        }
    }

    fn fps(&self) -> f64 {
        match self {
            Self::Single { fps, .. } | Self::Sequence { fps, .. } => *fps,
        }
    }

    fn doc_size(&self) -> (f64, f64) {
        match self {
            Self::Single { doc_w, doc_h, .. } | Self::Sequence { doc_w, doc_h, .. } => {
                (*doc_w, *doc_h)
            }
        }
    }

    fn has_world(&self) -> bool {
        match self {
            Self::Single { has_world, .. } => *has_world,
            Self::Sequence { shots, .. } => shots.iter().any(|shot| shot.has_world),
        }
    }

    /// Something the author should know about the picture.
    fn note(&self) -> Option<String> {
        let picture = match self {
            Self::Single { note, .. } => note.as_deref(),
            Self::Sequence { .. } => None,
        };
        let notes: Vec<&str> = picture
            .into_iter()
            .chain(self.track().note.as_deref())
            .collect();
        (!notes.is_empty()).then(|| notes.join(" "))
    }

    fn track(&self) -> &Soundtrack {
        match self {
            Self::Single { track, .. } | Self::Sequence { track, .. } => track,
        }
    }

    fn span(&self, passage: Option<&Passage>) -> Result<Range<f64>> {
        match passage {
            Some(passage) => self.track().selection(passage, self.duration()),
            None => Ok(0.0..self.duration()),
        }
    }

    /// Sample start/mid/end SVGs in this passage and pre-decode any referenced
    /// `template=video` clips into RAM in one streaming `ffmpeg` pass per clip.
    fn prewarm_media(
        &self,
        cache: &VideoMediaCache,
        scheme_override: Option<&str>,
        span: &Range<f64>,
    ) {
        let mut svgs = Vec::new();
        match self {
            Self::Single {
                source,
                file_path,
                duration,
                fps,
                track,
                ..
            } => {
                if !source.contains("video") && !source.contains("use ") {
                    return;
                }
                for frac in [0.0_f64, 0.5, 1.0] {
                    let t = span.start + (span.end - span.start) * frac;
                    let tc = track.timeline_context(t, *duration, *fps);
                    if let Ok((svg, _, _)) =
                        render_frame_svg(source, file_path.as_deref(), tc, scheme_override)
                    {
                        let has_video = svg.contains("strok-video://");
                        svgs.push(svg);
                        if !has_video {
                            break;
                        }
                    }
                }
            }
            Self::Sequence {
                shots, fps, track, ..
            } => {
                for shot in shots {
                    let start = span.start.max(shot.start);
                    let end = span.end.min(shot.end);
                    if end <= start {
                        continue;
                    }
                    if !shot.source.contains("video") && !shot.source.contains("use ") {
                        continue;
                    }
                    let sc = scheme_override.or(shot.scheme.as_deref());
                    for frac in [0.0_f64, 0.5, 1.0] {
                        let global_t = start + (end - start) * frac;
                        let local_t = global_t - shot.start;
                        let tc = track.shot_context(shot.start, local_t, shot.duration, *fps);
                        if let Ok((svg, _, _)) =
                            render_frame_svg(&shot.source, Some(&shot.path), tc, sc)
                        {
                            let has_video = svg.contains("strok-video://");
                            svgs.push(svg);
                            if !has_video {
                                break;
                            }
                        }
                    }
                }
            }
        }
        if !svgs.is_empty() {
            cache.prewarm_from_svgs(&svgs, self.fps());
        }
    }

    /// Render a single frame directly to BT.601 limited-range YUV420p bytes
    /// for MP4 export, skipping straight-alpha unpremultiplication on single-shot
    /// non-shutter frames and offloading RGB->YUV420p conversion to worker threads.
    #[allow(clippy::too_many_arguments)]
    fn render_yuv420p_at(
        &self,
        ctx: &RenderContext,
        t: f64,
        w: u32,
        h: u32,
        render_opts: &RenderOptions,
        scheme_override: Option<&str>,
    ) -> Result<Vec<u8>> {
        match self {
            Self::Single {
                source,
                file_path,
                duration,
                fps,
                track,
                ..
            } => render_exposure_yuv420p(
                ctx,
                source,
                file_path.as_deref(),
                scheme_override,
                *fps,
                (w, h),
                render_opts,
                |offset| track.timeline_context(t + offset, *duration, *fps),
            ),
            Self::Sequence {
                shots, fps, track, ..
            } => render_sequence_yuv420p(
                ctx,
                shots,
                t,
                *fps,
                track,
                w,
                h,
                render_opts,
                scheme_override,
            ),
        }
    }

    /// Render a single frame at global timestamp `t` to straight-alpha RGBA8
    /// plus a concise badge label (e.g. `t=1.50s` or `S2·vigil B3.1`).
    fn render_rgba_at(
        &self,
        ctx: &RenderContext,
        t: f64,
        w: u32,
        h: u32,
        render_opts: &RenderOptions,
        scheme_override: Option<&str>,
    ) -> Result<(Vec<u8>, String)> {
        match self {
            Self::Single {
                source,
                file_path,
                duration,
                fps,
                track,
                ..
            } => {
                let rgba = render_exposure(
                    ctx,
                    source,
                    file_path.as_deref(),
                    scheme_override,
                    *fps,
                    (w, h),
                    render_opts,
                    |offset| track.timeline_context(t + offset, *duration, *fps),
                )?;
                let label = match track.musical_tag(t) {
                    Some(tag) => format!("{tag} {t:.2}s"),
                    None => format!("t={t:.2}s"),
                };
                Ok((rgba, label))
            }
            Self::Sequence {
                shots, fps, track, ..
            } => render_sequence_rgba(
                ctx,
                shots,
                t,
                *fps,
                track,
                w,
                h,
                render_opts,
                scheme_override,
            ),
        }
    }

    /// Render a single frame at global timestamp `t` to PNG bytes (used by
    /// `strok render --at` on sequence files and by `--filmstrip`).
    #[allow(clippy::too_many_arguments)]
    fn render_png_at(
        &self,
        ctx: &RenderContext,
        t: f64,
        w: u32,
        h: u32,
        render_opts: &RenderOptions,
        scheme_override: Option<&str>,
        with_badge: bool,
        draft: Option<&str>,
    ) -> Result<(Vec<u8>, String)> {
        match self {
            Self::Single {
                source,
                file_path,
                duration,
                fps,
                track,
                ..
            } => {
                let mut rgba = render_exposure(
                    ctx,
                    draft.unwrap_or(source),
                    file_path.as_deref(),
                    scheme_override,
                    *fps,
                    (w, h),
                    render_opts,
                    |offset| track.timeline_context(t + offset, *duration, *fps),
                )?;
                let label = match track.musical_tag(t) {
                    Some(tag) => format!("{tag} {t:.2}s"),
                    None => format!("t={t:.2}s"),
                };
                if with_badge {
                    composite_badge_overlay(ctx, &mut rgba, w, h, &label)?;
                }
                let png = encode_rgba_png(w, h, rgba).context("failed to encode PNG frame")?;
                Ok((png, label))
            }
            Self::Sequence { .. } => {
                let (mut rgba, label) =
                    self.render_rgba_at(ctx, t, w, h, render_opts, scheme_override)?;
                if with_badge {
                    composite_badge_overlay(ctx, &mut rgba, w, h, &label)?;
                }
                let png = encode_rgba_png(w, h, rgba).context("failed to encode PNG frame")?;
                Ok((png, label))
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn render_sequence_yuv420p(
    ctx: &RenderContext,
    shots: &[LoadedShot],
    t: f64,
    fps: f64,
    track: &Soundtrack,
    w: u32,
    h: u32,
    render_opts: &RenderOptions,
    scheme_override: Option<&str>,
) -> Result<Vec<u8>> {
    let clamped_t = t.max(0.0);
    let mut active: Vec<&LoadedShot> = shots
        .iter()
        .filter(|s| clamped_t >= s.start && clamped_t < s.end)
        .collect();
    if active.is_empty() {
        if let Some(last) = shots.last() {
            active.push(last);
        } else {
            bail!("sequence has no shots");
        }
    }
    if active.len() == 1 {
        let shot = active[0];
        let in_fade_in = matches!(shot.transition_in, Transition::Fade { duration, .. } if {
            let dur_s = track.end(shot.start, duration) - shot.start;
            let half = if shot.index == 0 { dur_s } else { dur_s * 0.5 };
            half > 0.0 && (clamped_t - shot.start) < half
        });
        let in_fade_out = shots.get(shot.index + 1).is_some_and(|next_shot| {
            matches!(next_shot.transition_in, Transition::Fade { duration, .. } if {
                let half = (track.end(next_shot.start, duration) - next_shot.start) * 0.5;
                half > 0.0 && (shot.end - clamped_t) < half
            })
        });
        if !in_fade_in && !in_fade_out {
            let local_t = (clamped_t - shot.start).clamp(0.0, shot.duration);
            let sc = scheme_override.or(shot.scheme.as_deref());
            let mut shot_opts = render_opts.clone();
            shot_opts.resources_dir = shot.path.parent().map(|p| p.to_path_buf());
            return render_exposure_yuv420p(
                ctx,
                &shot.source,
                Some(&shot.path),
                sc,
                fps,
                (w, h),
                &shot_opts,
                |offset| track.shot_context(shot.start, local_t + offset, shot.duration, fps),
            )
            .with_context(|| format!("failed to rasterize shot {}", shot.index + 1));
        }
    }
    let (rgba, _) = render_sequence_rgba(
        ctx,
        shots,
        t,
        fps,
        track,
        w,
        h,
        render_opts,
        scheme_override,
    )?;
    Ok(strok_render::straight_rgba_to_yuv420p(
        &rgba,
        w as usize,
        h as usize,
    ))
}

#[allow(clippy::too_many_arguments)]
fn render_sequence_rgba(
    ctx: &RenderContext,
    shots: &[LoadedShot],
    t: f64,
    fps: f64,
    track: &Soundtrack,
    w: u32,
    h: u32,
    render_opts: &RenderOptions,
    scheme_override: Option<&str>,
) -> Result<(Vec<u8>, String)> {
    let clamped_t = t.max(0.0);
    // Find shots overlapping `clamped_t`.
    let mut active: Vec<&LoadedShot> = shots
        .iter()
        .filter(|s| clamped_t >= s.start && clamped_t < s.end)
        .collect();
    if active.is_empty() {
        if let Some(last) = shots.last() {
            active.push(last);
        } else {
            bail!("sequence has no shots");
        }
    }

    let render_shot = |shot: &LoadedShot| -> Result<Vec<u8>> {
        let local_t = (clamped_t - shot.start).clamp(0.0, shot.duration);
        let sc = scheme_override.or(shot.scheme.as_deref());
        let mut shot_opts = render_opts.clone();
        shot_opts.resources_dir = shot.path.parent().map(|p| p.to_path_buf());
        render_exposure(
            ctx,
            &shot.source,
            Some(&shot.path),
            sc,
            fps,
            (w, h),
            &shot_opts,
            |offset| track.shot_context(shot.start, local_t + offset, shot.duration, fps),
        )
        .with_context(|| format!("failed to rasterize shot {}", shot.index + 1))
    };

    if active.len() >= 2 {
        let a = active[0];
        let b = active[1];
        let rgba_a = render_shot(a)?;
        let rgba_b = render_shot(b)?;
        let span = (a.end - b.start).max(1e-6);
        let raw_u = ((clamped_t - b.start) / span).clamp(0.0, 1.0);
        let u = raw_u * raw_u * (3.0 - 2.0 * raw_u);
        let blended = match &b.transition_in {
            Transition::Crossfade { .. } => blend_crossfade(&rgba_a, &rgba_b, u),
            Transition::WipeLeft { .. } => blend_wipe(&rgba_a, &rgba_b, w, u, true),
            Transition::WipeRight { .. } => blend_wipe(&rgba_a, &rgba_b, w, u, false),
            _ => rgba_b,
        };
        let label = match track.musical_tag(clamped_t) {
            Some(tag) => format!("S{}/S{} {tag}", a.index + 1, b.index + 1),
            None => format!("S{}/S{} {:.2}s", a.index + 1, b.index + 1, clamped_t),
        };
        return Ok((blended, label));
    }

    let shot = active[0];
    let mut rgba = render_shot(shot)?;

    // Apply Fade-in on head of this shot if it enters with `Transition::Fade`.
    if let Transition::Fade { duration, color } = &shot.transition_in {
        let dur_s = track.end(shot.start, *duration) - shot.start;
        let half = if shot.index == 0 { dur_s } else { dur_s * 0.5 };
        let into = clamped_t - shot.start;
        if half > 0.0 && into < half {
            let u = (into / half).clamp(0.0, 1.0);
            let smooth = u * u * (3.0 - 2.0 * u);
            let (fr, fg, fb) = parse_hex_rgb(color);
            apply_fade_color(&mut rgba, fr, fg, fb, 1.0 - smooth);
        }
    }

    // Apply Fade-out on tail of this shot if the NEXT shot enters with `Transition::Fade`.
    if let Some(next_shot) = shots.get(shot.index + 1) {
        if let Transition::Fade { duration, color } = &next_shot.transition_in {
            let half = (track.end(next_shot.start, *duration) - next_shot.start) * 0.5;
            let remaining = shot.end - clamped_t;
            if half > 0.0 && remaining < half {
                let u = (1.0 - remaining / half).clamp(0.0, 1.0);
                let smooth = u * u * (3.0 - 2.0 * u);
                let (fr, fg, fb) = parse_hex_rgb(color);
                apply_fade_color(&mut rgba, fr, fg, fb, smooth);
            }
        }
    }

    let label = match (shot.section.as_deref(), track.musical_tag(clamped_t)) {
        (Some(sec), Some(tag)) => format!("S{}·{sec} {tag}", shot.index + 1),
        (Some(sec), None) => format!("S{}·{sec} {:.2}s", shot.index + 1, clamped_t),
        (None, Some(tag)) => format!("S{} {tag}", shot.index + 1),
        (None, None) => format!("S{} {:.2}s", shot.index + 1, clamped_t),
    };
    Ok((rgba, label))
}

fn composite_badge_overlay(
    ctx: &RenderContext,
    base_rgba: &mut [u8],
    w: u32,
    h: u32,
    label: &str,
) -> Result<()> {
    let empty_svg = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w}\" height=\"{h}\" viewBox=\"0 0 {w} {h}\"></svg>"
    );
    let badge_svg = stamp_timestamp_badge(&empty_svg, w as f64, h as f64, label);
    let overlay = ctx.render_svg_to_rgba(
        &badge_svg,
        w,
        h,
        w as f64,
        h as f64,
        &RenderOptions::default(),
    )?;
    for (dst, src) in base_rgba
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(overlay.as_chunks::<4>().0.iter())
    {
        let sa = src[3] as u32;
        if sa == 0 {
            continue;
        }
        if sa == 255 {
            *dst = *src;
        } else {
            let inv = 255 - sa;
            dst[0] = ((src[0] as u32 * sa + dst[0] as u32 * inv + 127) / 255) as u8;
            dst[1] = ((src[1] as u32 * sa + dst[1] as u32 * inv + 127) / 255) as u8;
            dst[2] = ((src[2] as u32 * sa + dst[2] as u32 * inv + 127) / 255) as u8;
            dst[3] = (sa + (dst[3] as u32 * inv + 127) / 255).min(255) as u8;
        }
    }
    Ok(())
}

fn blend_crossfade(a: &[u8], b: &[u8], u: f64) -> Vec<u8> {
    let w_b = (u.clamp(0.0, 1.0) * 256.0).round() as u32;
    let w_a = 256 - w_b;
    let mut out = Vec::with_capacity(a.len());
    for (&pa, &pb) in a.iter().zip(b.iter()) {
        out.push(((pa as u32 * w_a + pb as u32 * w_b + 128) >> 8) as u8);
    }
    out
}

fn blend_wipe(a: &[u8], b: &[u8], width: u32, u: f64, left_to_right: bool) -> Vec<u8> {
    let w = width.max(1) as f64;
    let feather = (w * 0.04).max(2.0);
    let edge = if left_to_right {
        u * (w + feather * 2.0) - feather
    } else {
        (1.0 - u) * (w + feather * 2.0) - feather
    };
    let mut out = Vec::with_capacity(a.len());
    let row_bytes = width as usize * 4;
    for (row_a, row_b) in a.chunks_exact(row_bytes).zip(b.chunks_exact(row_bytes)) {
        for x in 0..(width as usize) {
            let xf = x as f64;
            let raw_t = if left_to_right {
                (edge - xf) / feather + 0.5
            } else {
                (xf - edge) / feather + 0.5
            };
            let t = raw_t.clamp(0.0, 1.0);
            let wb = (t * 256.0).round() as u32;
            let wa = 256 - wb;
            let off = x * 4;
            for c in 0..4 {
                out.push(
                    ((row_a[off + c] as u32 * wa + row_b[off + c] as u32 * wb + 128) >> 8) as u8,
                );
            }
        }
    }
    out
}

fn parse_hex_rgb(hex: &str) -> (u8, u8, u8) {
    let s = hex.trim_start_matches('#');
    if s.len() >= 6 {
        let r = u8::from_str_radix(&s[0..2], 16).unwrap_or(0);
        let g = u8::from_str_radix(&s[2..4], 16).unwrap_or(0);
        let b = u8::from_str_radix(&s[4..6], 16).unwrap_or(0);
        (r, g, b)
    } else {
        (0, 0, 0)
    }
}

fn apply_fade_color(rgba: &mut [u8], fr: u8, fg: u8, fb: u8, amount: f64) {
    let wf = (amount.clamp(0.0, 1.0) * 256.0).round() as u32;
    let wi = 256 - wf;
    for px in rgba.as_chunks_mut::<4>().0 {
        px[0] = ((px[0] as u32 * wi + fr as u32 * wf + 128) >> 8) as u8;
        px[1] = ((px[1] as u32 * wi + fg as u32 * wf + 128) >> 8) as u8;
        px[2] = ((px[2] as u32 * wi + fb as u32 * wf + 128) >> 8) as u8;
    }
}

fn worker_count(requested: Option<usize>) -> usize {
    requested
        .unwrap_or_else(|| {
            std::thread::available_parallelism()
                .map(|n| n.get())
                .unwrap_or(4)
        })
        .max(1)
}

/// Make `count` frames on several threads and hand them to `write` in order.
///
/// Each worker makes every n-th frame and keeps at most one finished frame
/// waiting, so a long film never piles up in memory. The first error stops all
/// of them.
fn in_order<T: Send>(
    count: u32,
    workers: usize,
    make: impl Fn(u32) -> Result<T> + Sync,
    mut write: impl FnMut(T) -> Result<()>,
) -> Result<()> {
    let workers = workers.max(1);
    std::thread::scope(|scope| {
        let (threads, queues): (Vec<_>, Vec<_>) = (0..count)
            .take(workers)
            .map(|first| {
                let (done, queue) = std::sync::mpsc::sync_channel(4);
                let make = &make;
                let thread = scope.spawn(move || {
                    for frame in (first..count).step_by(workers) {
                        // Sending fails when the writer has given up.
                        if done.send(make(frame)).is_err() {
                            break;
                        }
                    }
                });
                (thread, queue)
            })
            .unzip();
        // A worker that panics closes its queue.
        let result = queues
            .iter()
            .cycle()
            .take(count as usize)
            .try_for_each(|q| {
                let frame = q
                    .recv()
                    .map_err(|_| anyhow::anyhow!("video render worker panicked"))?;
                write(frame?)
            });
        drop(queues);
        for thread in threads {
            let _ = thread.join();
        }
        result
    })
}

fn parse_scene(source: &str, path: Option<&Path>, time: TimeContext) -> Result<Scene> {
    match path {
        Some(path) => dsl_parse::parse_file_with_path_at(source, path, time),
        None => dsl_parse::parse_file_at(source, time),
    }
    .context("failed to parse .strok document")
}

fn render_frame_svg(
    source: &str,
    file_path: Option<&Path>,
    time: TimeContext,
    scheme: Option<&str>,
) -> Result<(String, f64, f64)> {
    let scene = evaluate_frame(source, file_path, time, scheme)?;
    let w = scene.document_size.w;
    let h = scene.document_size.h;
    let svg = resolve::resolve_scene(&scene);
    Ok((svg, w, h))
}

/// Render the frame that opens at `time`, straight-alpha RGBA8.
///
/// With `finish shutter`, the picture is the average of several moments while
/// the shutter is open, which is what makes movement look smooth on film.
/// `clock` gives the time context at an offset in seconds into the exposure,
/// so the soundtrack signals move along with the picture.
#[allow(clippy::too_many_arguments)]
fn render_exposure(
    ctx: &RenderContext,
    source: &str,
    file_path: Option<&Path>,
    scheme: Option<&str>,
    fps: f64,
    size: (u32, u32),
    opts: &RenderOptions,
    clock: impl Fn(f64) -> TimeContext,
) -> Result<Vec<u8>> {
    let first = evaluate_frame(source, file_path, clock(0.0), scheme)?;
    let shutter = first.shutter();
    // Noise evens out across the moments, so each of them needs less light.
    let moments = shutter.map_or(1, |(_, moments)| moments.max(1));
    let opts = &RenderOptions {
        world_samples: Some(opts.world_samples.unwrap_or(1.0) / f64::from(moments)),
        ..opts.clone()
    };
    let moment = |scene: &Scene| -> Result<Vec<u8>> {
        let svg = resolve::resolve_scene(scene);
        let document = scene.document_size;
        Ok(ctx.render_svg_to_rgba(&svg, size.0, size.1, document.w, document.h, opts)?)
    };
    let Some((angle, samples)) = shutter else {
        return moment(&first);
    };

    let open = angle / 360.0 / fps;
    let mut exposure = Exposure::new(moment(&first)?);
    for i in 1..samples {
        let offset = open * f64::from(i) / f64::from(samples);
        let scene = evaluate_frame(source, file_path, clock(offset), scheme)?;
        exposure.add(&moment(&scene)?);
    }
    Ok(exposure.develop())
}

#[allow(clippy::too_many_arguments)]
fn render_exposure_yuv420p(
    ctx: &RenderContext,
    source: &str,
    file_path: Option<&Path>,
    scheme: Option<&str>,
    fps: f64,
    size: (u32, u32),
    opts: &RenderOptions,
    clock: impl Fn(f64) -> TimeContext,
) -> Result<Vec<u8>> {
    let first = evaluate_frame(source, file_path, clock(0.0), scheme)?;
    let shutter = first.shutter();
    let moments = shutter.map_or(1, |(_, moments)| moments.max(1));
    let opts = &RenderOptions {
        world_samples: Some(opts.world_samples.unwrap_or(1.0) / f64::from(moments)),
        ..opts.clone()
    };
    let Some((angle, samples)) = shutter else {
        let svg = resolve::resolve_scene(&first);
        let document = first.document_size;
        return Ok(ctx.render_svg_to_yuv420p(&svg, size.0, size.1, document.w, document.h, opts)?);
    };

    let moment = |scene: &Scene| -> Result<Vec<u8>> {
        let svg = resolve::resolve_scene(scene);
        let document = scene.document_size;
        Ok(ctx.render_svg_to_rgba(&svg, size.0, size.1, document.w, document.h, opts)?)
    };
    let open = angle / 360.0 / fps;
    let mut exposure = Exposure::new(moment(&first)?);
    for i in 1..samples {
        let offset = open * f64::from(i) / f64::from(samples);
        let scene = evaluate_frame(source, file_path, clock(offset), scheme)?;
        exposure.add(&moment(&scene)?);
    }
    let rgba = exposure.develop();
    Ok(strok_render::straight_rgba_to_yuv420p(
        &rgba,
        size.0 as usize,
        size.1 as usize,
    ))
}

/// Collects light from several pictures. Averaging has to happen in linear
/// light, or a bright moving light would leave a dull grey trail.
struct Exposure {
    linear: [f32; 256],
    light: Vec<f32>,
    first: Vec<u8>,
    still: bool,
    count: f32,
}

impl Exposure {
    fn new(first: Vec<u8>) -> Self {
        let linear = std::array::from_fn(|v| {
            let c = v as f32 / 255.0;
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        });
        let mut exposure = Self {
            linear,
            light: vec![0.0; first.len()],
            first: Vec::new(),
            still: true,
            count: 0.0,
        };
        exposure.collect(&first);
        exposure.first = first;
        exposure
    }

    fn add(&mut self, rgba: &[u8]) {
        self.still &= rgba == self.first;
        self.collect(rgba);
    }

    fn collect(&mut self, rgba: &[u8]) {
        self.count += 1.0;
        let pixels = rgba.as_chunks::<4>().0;
        for (sum, p) in self.light.as_chunks_mut::<4>().0.iter_mut().zip(pixels) {
            let alpha = f32::from(p[3]) / 255.0;
            for (s, c) in sum.iter_mut().zip(&p[..3]) {
                *s += self.linear[usize::from(*c)] * alpha;
            }
            sum[3] += alpha;
        }
    }

    fn develop(self) -> Vec<u8> {
        if self.still {
            return self.first;
        }
        let encode = |v: f32| {
            let c = if v <= 0.003_130_8 {
                v * 12.92
            } else {
                1.055 * v.powf(1.0 / 2.4) - 0.055
            };
            (c * 255.0).round() as u8
        };
        let mut out = Vec::with_capacity(self.light.len());
        for sum in self.light.as_chunks::<4>().0 {
            let alpha = sum[3].max(1e-6);
            out.extend(sum[..3].iter().map(|s| encode(s / alpha)));
            out.push((sum[3] / self.count * 255.0).round() as u8);
        }
        out
    }
}

fn evaluate_frame(
    source: &str,
    file_path: Option<&Path>,
    time: TimeContext,
    scheme: Option<&str>,
) -> Result<Scene> {
    let t = time.t;
    evaluate_source_at(source, file_path, time, scheme)
        .with_context(|| format!("failed to evaluate scene at t={t:.3}s"))
}

/// Render one frame of a film exactly as the video export does, including
/// shot transitions and motion blur.
pub fn render_film_frame_at(
    source: &str,
    file_path: Option<&Path>,
    position: Position,
    opts: &AnimateOptions,
) -> Result<Vec<u8>> {
    let plan = RenderPlan::build(source, file_path, opts)?;
    let t = plan.track().seconds(position);
    let (doc_w, doc_h) = plan.doc_size();
    let (w, h) = target_dimensions(doc_w, doc_h, opts.width, opts.height);
    let media_cache = VideoMediaCache::new();
    let render_opts = RenderOptions {
        width: Some(w),
        height: Some(h),
        background: opts.background.clone(),
        color: opts.color.clone(),
        region: None,
        resources_dir: file_path.and_then(|p| p.parent().map(|d| d.to_path_buf())),
        media_resolver: Some(media_cache.resolver()),
        world_samples: opts.world_samples,
    };
    let ctx = RenderContext::new();
    let (png, _) = plan.render_png_at(
        &ctx,
        t,
        w,
        h,
        &render_opts,
        opts.scheme.as_deref(),
        false,
        None,
    )?;
    Ok(png)
}

/// Render `frame_count` evenly spaced timestamps across the chosen passage with
/// top-left timestamp badges and composite them into a single contact-sheet PNG.
pub fn render_filmstrip_png(
    source: &str,
    file_path: Option<&Path>,
    opts: &AnimateOptions,
    frame_count: usize,
    columns: Option<u32>,
) -> Result<(Vec<u8>, f64, u32, u32)> {
    let plan = RenderPlan::build(source, file_path, opts)?;
    let span = plan.span(opts.passage.as_ref())?;
    let duration = span.end - span.start;
    let (doc_w, doc_h) = plan.doc_size();
    let n = frame_count.max(1);

    // Default tile width caps at 420px so an 8–12 frame strip stays fast and
    // legible in multimodal agent review without producing huge PNGs.
    let default_w = if opts.width.is_none() && opts.height.is_none() {
        Some((doc_w.round().max(1.0) as u32).min(420))
    } else {
        opts.width
    };
    let (tile_w, tile_h) = target_dimensions(doc_w, doc_h, default_w, opts.height);

    let timestamps: Vec<f64> = if n == 1 {
        vec![span.start]
    } else {
        // Selections are half-open. Keep the final tile inside this shot
        // even if the next one starts on the selected end bar.
        let last = if opts.passage.is_some() {
            (duration - 1.0 / plan.fps()).max(0.0)
        } else {
            duration
        };
        (0..n)
            .map(|i| span.start + last * (i as f64) / ((n - 1) as f64))
            .collect()
    };

    let media_cache = VideoMediaCache::new();
    let render_opts = RenderOptions {
        width: Some(tile_w),
        height: Some(tile_h),
        background: opts.background.clone(),
        color: opts.color.clone(),
        region: None,
        resources_dir: file_path.and_then(|p| p.parent().map(|d| d.to_path_buf())),
        media_resolver: Some(media_cache.resolver()),
        world_samples: opts.world_samples,
    };
    let ctx = RenderContext::new();
    let workers = worker_count(opts.workers).min(n);

    let mut tiles: Vec<Option<SheetTile>> = (0..n).map(|_| None).collect();
    let scheme = opts.scheme.as_deref();

    let chunk_size = n.div_ceil(workers);
    let results: Result<Vec<(usize, SheetTile)>> = std::thread::scope(|scope| {
        let mut handles = Vec::new();
        for (chunk_idx, chunk) in timestamps.chunks(chunk_size).enumerate() {
            let base_idx = chunk_idx * chunk_size;
            let ctx_ref = &ctx;
            let opts_ref = &render_opts;
            let plan_ref = &plan;
            handles.push(scope.spawn(move || -> Result<Vec<(usize, SheetTile)>> {
                let mut local = Vec::with_capacity(chunk.len());
                for (offset, &t) in chunk.iter().enumerate() {
                    let idx = base_idx + offset;
                    let (png, label) = plan_ref
                        .render_png_at(ctx_ref, t, tile_w, tile_h, opts_ref, scheme, true, None)?;
                    local.push((idx, SheetTile { name: label, png }));
                }
                Ok(local)
            }));
        }

        let mut all = Vec::with_capacity(n);
        for h in handles {
            let part = h
                .join()
                .map_err(|_| anyhow::anyhow!("filmstrip render worker panicked"))??;
            all.extend(part);
        }
        Ok(all)
    });

    for (idx, tile) in results? {
        tiles[idx] = Some(tile);
    }
    let ordered_tiles: Vec<SheetTile> = tiles.into_iter().flatten().collect();

    let cols = columns.unwrap_or_else(|| (n as u32).min(4)).max(1);
    let sheet_opts = SheetOptions {
        columns: cols,
        padding: 8,
        background: Some("#0d1117".to_string()),
    };
    let png = contact_sheet(&ordered_tiles, &sheet_opts)
        .context("failed to composite filmstrip contact sheet")?;

    Ok((png, duration, tile_w, tile_h))
}

/// Render every frame (`0..total_frames`) as numbered PNGs (`frame_0000.png`, …)
/// into `out_dir`.
pub fn render_frames_dir(
    source: &str,
    file_path: Option<&Path>,
    opts: &AnimateOptions,
    out_dir: &Path,
) -> Result<VideoReport> {
    let started = Instant::now();
    let plan = RenderPlan::build(source, file_path, opts)?;
    let span = plan.span(opts.passage.as_ref())?;
    let duration = span.end - span.start;
    let fps = plan.fps();
    let (doc_w, doc_h) = plan.doc_size();
    let (w, h) = target_dimensions(doc_w, doc_h, opts.width, opts.height);
    let total_frames = (duration * fps).round().max(1.0) as u32;

    std::fs::create_dir_all(out_dir)
        .with_context(|| format!("failed to create frames directory '{}'", out_dir.display()))?;

    let media_cache = VideoMediaCache::new();
    plan.prewarm_media(&media_cache, opts.scheme.as_deref(), &span);
    let render_opts = RenderOptions {
        width: Some(w),
        height: Some(h),
        background: opts.background.clone(),
        color: opts.color.clone(),
        region: None,
        resources_dir: file_path.and_then(|p| p.parent().map(|d| d.to_path_buf())),
        media_resolver: Some(media_cache.resolver()),
        world_samples: opts.world_samples,
    };
    let ctx = RenderContext::new();
    let workers = worker_count(opts.workers).min(total_frames as usize);
    let scheme = opts.scheme.as_deref();

    let indices: Vec<u32> = (0..total_frames).collect();
    let chunk_size = (total_frames as usize).div_ceil(workers);

    std::thread::scope(|scope| -> Result<()> {
        let mut handles = Vec::new();
        for chunk in indices.chunks(chunk_size) {
            let ctx_ref = &ctx;
            let opts_ref = &render_opts;
            let plan_ref = &plan;
            handles.push(scope.spawn(move || -> Result<()> {
                for &frame_idx in chunk {
                    let t = span.start + frame_idx as f64 / fps;
                    let (png, _) =
                        plan_ref.render_png_at(ctx_ref, t, w, h, opts_ref, scheme, false, None)?;
                    let frame_path = out_dir.join(format!("frame_{:04}.png", frame_idx));
                    std::fs::write(&frame_path, &png)
                        .with_context(|| format!("failed to write '{}'", frame_path.display()))?;
                }
                Ok(())
            }));
        }
        for h in handles {
            h.join()
                .map_err(|_| anyhow::anyhow!("frame render worker panicked"))??;
        }
        Ok(())
    })?;

    Ok(VideoReport {
        out_path: out_dir.to_path_buf(),
        width: w,
        height: h,
        frames: total_frames,
        fps,
        duration,
        elapsed_secs: started.elapsed().as_secs_f64(),
    })
}

/// Render every frame in parallel batches and pipe raw straight-alpha RGBA
/// directly into `ffmpeg` to produce `.mp4`, `.mov`, `.webm`, or `.gif`
/// (with optional muxed audio track).
pub fn render_video(
    source: &str,
    file_path: Option<&Path>,
    opts: &AnimateOptions,
    out_path: &Path,
) -> Result<VideoReport> {
    let started = Instant::now();
    let format = VideoFormat::from_path(out_path)?;
    let plan = RenderPlan::build(source, file_path, opts)?;
    encode_plan(
        &plan,
        file_path.and_then(Path::parent),
        opts,
        out_path,
        format,
        started,
    )
}

fn encode_plan(
    plan: &RenderPlan,
    resources_dir: Option<&Path>,
    opts: &AnimateOptions,
    out_path: &Path,
    format: VideoFormat,
    started: Instant,
) -> Result<VideoReport> {
    let span = plan.span(opts.passage.as_ref())?;
    let duration = span.end - span.start;
    let fps = plan.fps();
    let (doc_w, doc_h) = plan.doc_size();
    let (mut w, mut h) = target_dimensions(doc_w, doc_h, opts.width, opts.height);

    // H.264 with yuv420p requires even width and height.
    if matches!(format, VideoFormat::Mp4) {
        if w % 2 == 1 {
            w += 1;
        }
        if h % 2 == 1 {
            h += 1;
        }
    }

    let total_frames = (duration * fps).round().max(1.0) as u32;

    if let Some(parent) = out_path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).with_context(|| {
                format!("failed to create output directory '{}'", parent.display())
            })?;
        }
    }

    let track = plan.track();
    let slice_range = opts.passage.is_some().then_some((span.start, span.end));
    let audio_input = match track
        .path
        .as_deref()
        .or(opts.fallback_audio.as_deref())
        .filter(|_| !matches!(format, VideoFormat::Gif))
    {
        Some(path) => Some(prepare_ffmpeg_audio_input(
            path,
            track.bundle.as_deref(),
            slice_range,
        )?),
        None => None,
    };
    let audio_path = audio_input.as_ref().map(|(p, _, _)| p.as_path());
    let audio_pre_sliced = audio_input.as_ref().is_some_and(|(_, _, s)| *s);

    let pipe_yuv420p = matches!(format, VideoFormat::Mp4);
    let mut cmd = Command::new("ffmpeg");
    cmd.args([
        "-y",
        "-loglevel",
        "error",
        "-f",
        "rawvideo",
        "-vcodec",
        "rawvideo",
        "-pix_fmt",
        if pipe_yuv420p { "yuv420p" } else { "rgba" },
        "-s",
        &format!("{w}x{h}"),
        "-r",
        &format!("{fps}"),
        "-i",
        "pipe:0",
    ]);

    if let Some(ap) = audio_path {
        if opts.passage.is_some() {
            // These are input options for the soundtrack only. The picture
            // was already evaluated at its original global timestamps.
            if audio_pre_sliced {
                cmd.args(["-t", &duration.to_string()]);
            } else {
                cmd.args(["-ss", &span.start.to_string(), "-t", &duration.to_string()]);
            }
        }
        cmd.arg("-i").arg(ap);
        if opts.passage.is_some() {
            // A selected shot can hold past the sound's decay. Keep all of
            // its frames when -shortest would otherwise cut the picture off.
            cmd.args(["-af", &format!("apad=whole_dur={duration}")]);
        } else {
            if track.path.is_none() {
                // A short DAW mix must leave the planned video duration intact.
                cmd.args(["-af", "apad"]);
            }
            cmd.arg("-shortest");
        }
    }

    match format {
        VideoFormat::Mp4 => {
            let crf = opts.crf.unwrap_or(14).to_string();
            cmd.args([
                "-c:v",
                "libx264",
                "-pix_fmt",
                "yuv420p",
                "-crf",
                &crf,
                "-preset",
                "ultrafast",
                "-movflags",
                "+faststart",
            ]);
            if audio_path.is_some() {
                cmd.args(["-c:a", "aac", "-b:a", "192k"]);
            } else {
                cmd.arg("-an");
            }
        }
        VideoFormat::Webm => {
            let crf = opts.crf.unwrap_or(28).to_string();
            cmd.args([
                "-c:v",
                "libvpx-vp9",
                "-pix_fmt",
                "yuva420p",
                "-crf",
                &crf,
                "-b:v",
                "0",
            ]);
            if audio_path.is_some() {
                cmd.args(["-c:a", "libopus", "-b:a", "160k"]);
            } else {
                cmd.arg("-an");
            }
        }
        VideoFormat::Gif => {
            cmd.args([
                "-an",
                "-vf",
                "split[s0][s1];[s0]palettegen=stats_mode=diff[p];[s1][p]paletteuse=dither=bayer:bayer_scale=3",
                "-loop",
                "0",
            ]);
        }
    }
    cmd.arg(out_path);
    cmd.stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());

    let mut child = cmd.spawn().map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            anyhow::anyhow!(
                "ffmpeg not found in PATH — install ffmpeg to encode video \
                 (macOS: `brew install ffmpeg`), or use `--frames-dir` / `--filmstrip`"
            )
        } else {
            anyhow::anyhow!("failed to launch ffmpeg: {e}")
        }
    })?;

    let mut stdin = BufWriter::with_capacity(
        256 * 1024,
        child
            .stdin
            .take()
            .ok_or_else(|| anyhow::anyhow!("failed to open ffmpeg stdin"))?,
    );

    let media_cache = VideoMediaCache::new();
    plan.prewarm_media(&media_cache, opts.scheme.as_deref(), &span);
    let render_opts = RenderOptions {
        width: Some(w),
        height: Some(h),
        background: opts.background.clone(),
        color: opts.color.clone(),
        region: None,
        resources_dir: resources_dir.map(Path::to_owned),
        media_resolver: Some(media_cache.resolver()),
        world_samples: opts.world_samples,
    };
    let ctx = RenderContext::new();
    let workers = worker_count(opts.workers);
    let scheme = opts.scheme.as_deref();
    let (began, mut done) = (Instant::now(), 0);
    let write_err = in_order(
        total_frames,
        workers,
        |frame| {
            let t = span.start + f64::from(frame) / fps;
            if pipe_yuv420p {
                plan.render_yuv420p_at(&ctx, t, w, h, &render_opts, scheme)
            } else {
                let (rgba, _) = plan.render_rgba_at(&ctx, t, w, h, &render_opts, scheme)?;
                Ok(rgba)
            }
        },
        |frame_bytes| {
            stdin
                .write_all(&frame_bytes)
                .map_err(|e| anyhow::anyhow!("failed writing frame to ffmpeg: {e}"))?;
            if done == 0 {
                let _ = stdin.flush();
            }
            done += 1;
            if let Some(progress) = opts.progress {
                progress(done, total_frames, began.elapsed().as_secs_f64());
            }
            Ok(())
        },
    )
    .err();

    let _ = stdin.flush();
    drop(stdin);

    let mut stderr_buf = String::new();
    if let Some(mut err_pipe) = child.stderr.take() {
        let _ = err_pipe.read_to_string(&mut stderr_buf);
    }

    let status = child.wait().context("failed waiting for ffmpeg to exit")?;

    if let Some(err) = write_err {
        // Half a film does not play.
        let _ = std::fs::remove_file(out_path);
        if !stderr_buf.trim().is_empty() {
            return Err(err.context(format!("ffmpeg stderr: {}", stderr_buf.trim())));
        }
        return Err(err);
    }

    if !status.success() {
        bail!(
            "ffmpeg exited with status {}: {}",
            status,
            stderr_buf.trim()
        );
    }

    Ok(VideoReport {
        out_path: out_path.to_path_buf(),
        width: w,
        height: h,
        frames: total_frames,
        fps,
        duration,
        elapsed_secs: started.elapsed().as_secs_f64(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_are_written_in_order_whichever_is_done_first() {
        for (count, workers) in [(0, 4), (1, 4), (3, 8), (50, 4), (7, 1)] {
            let mut written = Vec::new();
            in_order(
                count,
                workers,
                |frame| {
                    std::thread::sleep(std::time::Duration::from_micros(
                        u64::from(frame * 7 % 5) * 200,
                    ));
                    Ok(frame)
                },
                |frame| {
                    written.push(frame);
                    Ok(())
                },
            )
            .unwrap();
            assert_eq!(written, (0..count).collect::<Vec<_>>());
        }
    }

    #[test]
    fn a_failed_frame_a_failed_write_or_a_panic_ends_the_export_with_its_error() {
        let make = |frame| match frame {
            9 => bail!("frame 9 is broken"),
            _ => Ok(frame),
        };
        let broken = in_order(1000, 4, make, |_| Ok(())).unwrap_err();
        assert_eq!(broken.to_string(), "frame 9 is broken");

        let full = in_order(1000, 4, Ok, |frame| match frame {
            5 => bail!("disk full"),
            _ => Ok(()),
        });
        assert_eq!(full.unwrap_err().to_string(), "disk full");

        let panicked = in_order(
            1000,
            4,
            |frame| {
                assert_ne!(frame, 6, "a panic made for this test");
                Ok(frame)
            },
            |_| Ok(()),
        );
        assert!(panicked.is_err());
    }
}
