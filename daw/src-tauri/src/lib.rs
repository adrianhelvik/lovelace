pub mod agent_link;
#[cfg(test)]
mod alloc_count;
mod analysis;
mod audio;
mod audio_device;
mod browser_demo;
mod cli;
mod cpu_meter;
mod equalizer;
mod export;
mod file_browser;
mod kit;
mod lace_import;
mod mcp;
mod live;
use lovelace::analysis::loudness;
pub mod menu;
mod midi;
mod mixdown;
mod modulators;
mod pad_duck;
mod midi_input;
mod monitor;
mod plugins;
#[cfg(test)]
mod presets;
mod project;
mod project_document;
mod qa;
mod recents;
mod recording;
mod recovery;
mod resample;
mod session;
mod song_signals;
mod song_text;
mod sound_search;
mod tempo_map;
mod video;
mod vocal;
#[cfg(test)]
mod voices_agree;
#[cfg(test)]
mod transforms_agree;

pub use cli::run_command_line;
use audio::{AudioEngine, CHANNELS, SAMPLE_RATE};
use midi_input::MidiListener;
use monitor::MonitorBus;
use project::{blank_session, default_session, ProjectFile, PROJECT_EXTENSION};
use recording::{
    InputDeviceInfo, InputMeter, RecordCheckpoint, RecordInfo, RecordResult, Recorder,
};
use serde::Serialize;
use session::Session;
use std::sync::Arc;
use tempo_map::TempoMap;
use tauri::{AppHandle, Emitter, Manager, State};

/// Resolve and stamp the session's plugin imports in place, so the subsequent
/// `to_lace()` or `to_song_text()` emits the `from "…" import { … }` lines for whatever plugin
/// instruments/effects the session actually references. Called before every
/// emit/render path so plugins resolve without the frontend tracking imports.
fn apply_plugin_imports(session: &mut Session) {
    session.imports = plugins::resolve_imports(session, &plugins::plugins_dir());
}

/// The song as text for the code view: tracks are named after their names.
#[tauri::command]
fn emit_lace(mut session: Session) -> Result<String, String> {
    apply_plugin_imports(&mut session);
    session.to_song_text().map_err(|e| e.to_string())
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

/// Decode a WAV or MP3 file and return its duration in seconds. The decoded
/// audio stays in the cache that `file()` reads, so the render that follows
/// does not decode it again. Used by the frontend's 'Load sample…' flow to
/// size the freshly-loaded clip to match the file's natural length. Returns
/// an error string on bad path / unsupported format — the frontend silently
/// falls back to the
/// default clip length on failure.
#[tauri::command]
fn read_audio_duration(path: String) -> Result<f64, String> {
    let sample = lovelace::audio::sample::load_audio_cached(std::path::Path::new(&path))
        .map_err(|e| format!("failed to read the audio file: {e}"))?;
    if sample.sample_rate == 0 {
        return Err("the audio file has a sample rate of zero".to_string());
    }
    Ok(sample.length_samples as f64 / sample.sample_rate as f64)
}

/// The hits and the tempo of an audio file. The detector runs on a worker
/// thread, and its result is kept until the file changes.
#[tauri::command]
async fn analyze_beats(path: String) -> Result<lovelace::audio::beats::BeatAnalysis, String> {
    tauri::async_runtime::spawn_blocking(move || {
        lovelace::audio::sample::analyze_beats_cached(std::path::Path::new(&path))
            .map(|analysis| (*analysis).clone())
            .map_err(|e| format!("failed to read the audio file: {e}"))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// A downsampled peak envelope for a WAV, split by channel. `left` is always
/// present (for mono it is the single channel; for stereo it is L). `right` is
/// `Some` only for a stereo (2+ channel) source and carries the R envelope, so
/// the DAW can draw two mirrored lanes; mono sources leave it `None` and the
/// clip draws a single combined lane. (Serialised to `{left, right}` for the
/// frontend.)
#[derive(Serialize)]
struct AudioPeaks {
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
fn read_audio_peaks(path: String, buckets: u32) -> Result<AudioPeaks, String> {
    let sample = lovelace::audio::sample::load_audio_cached(std::path::Path::new(&path))
        .map_err(|e| format!("failed to read the audio file: {e}"))?;
    let n = (buckets.clamp(16, 1024)) as usize;
    if sample.length_samples == 0 || sample.buffer.is_empty() {
        return Ok(AudioPeaks { left: vec![0.0; n], right: None });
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
    Ok(AudioPeaks { left, right })
}

/// Play the session from the current playhead, mixed live from stems.
///
/// Each track renders alone into a stem on a background thread; the audio
/// callback mixes them through the session's mixer, so fader, pan, mute, solo
/// and master moves are heard while playing (`transport_set_mix`). Stems and
/// the mix program are cached by their `.lace` text: Play after a mixer-only
/// edit renders nothing, and an edit to one track re-renders only that track.
/// Playback starts as soon as every stem has rendered past the playhead.
///
/// Reserve the command number of a start that renders first: a Play or an
/// audition. This command is not `async`, so Tauri runs it when its message
/// arrives, in order with the other commands that are not `async`. An `async`
/// command only starts when the runtime polls its task, so it could take its
/// number after a Stop sent behind it.
#[tauri::command]
fn transport_reserve(engine: State<'_, AudioEngine>) -> Result<u64, String> {
    engine.number()
}

/// Play the session with the number `serial` from `transport_reserve`, and
/// reply with it. A Stop or a Pause sent after the reserve has a higher
/// number, and the start then does not play. `only_if_playing` marks a
/// re-render of the playing song, which does not start a song that stopped.
#[tauri::command]
async fn transport_play(
    mut session: Session,
    metronome: bool,
    serial: u64,
    only_if_playing: Option<bool>,
    app: AppHandle,
) -> Result<u64, String> {
    apply_plugin_imports(&mut session);
    tauri::async_runtime::spawn_blocking(move || {
        let engine = app.state::<AudioEngine>();
        engine.play_song(&session, metronome, report_render_error(&app), serial, only_if_playing.unwrap_or(false))
    })
    .await
    .map_err(|e| format!("play: {e}"))??;
    Ok(serial)
}

/// A stem that fails to compile is reported here and plays as silence.
fn report_render_error(app: &AppHandle) -> live::Report {
    let app = app.clone();
    Arc::new(move |message: String| {
        let _ = app.emit("transport://error", format!("render: {message}"));
    })
}

/// Bring an edit into the song while it keeps playing. Only tracks whose
/// content changed re-render; each keeps playing its old stem until the new one
/// reaches the playhead, then crossfades. `end_beat` is accepted for older
/// callers and not needed.
#[tauri::command]
async fn transport_swap(
    mut session: Session,
    metronome: bool,
    end_beat: f64,
    app: AppHandle,
) -> Result<(), String> {
    let _ = end_beat;
    apply_plugin_imports(&mut session);
    tauri::async_runtime::spawn_blocking(move || {
        let engine = app.state::<AudioEngine>();
        engine.swap_song(&session, metronome, report_render_error(&app))
    })
    .await
    .map_err(|e| format!("swap: {e}"))?
}

/// Apply fader, pan, mute, solo and master settings to the playing song.
/// Takes only the mixer fields of the session, so a fader drag stays cheap.
#[tauri::command]
async fn transport_set_mix(mix: mixdown::MixView, app: AppHandle) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || app.state::<AudioEngine>().set_mix(&mix, report_render_error(&app)))
        .await
        .map_err(|e| format!("mix: {e}"))?
}

/// Resume paused playback without re-rendering. The frontend calls this only
/// when the session and metronome setting are unchanged since the last render.
/// Like every transport command below, it replies with its command number.
#[tauri::command]
fn transport_resume(engine: State<'_, AudioEngine>) -> Result<u64, String> {
    engine.resume()
}

#[tauri::command]
fn transport_pause(engine: State<'_, AudioEngine>) -> Result<u64, String> {
    engine.pause()
}

#[tauri::command]
fn transport_stop(engine: State<'_, AudioEngine>) -> Result<u64, String> {
    engine.stop()
}

/// The song's tempo map from the tempo arguments of a transport command.
/// `bpm` is the starting tempo. A caller that leaves out `tempo_changes` gets
/// one constant tempo, and one that leaves out `time_signature` gets 4/4.
fn transport_tempo(bpm: f64, tempo_changes: Option<Vec<session::TempoChange>>, time_signature: Option<(u8, u8)>) -> TempoMap {
    let beats_per_bar = time_signature.map_or(4.0, |(numerator, _)| numerator as f64);
    TempoMap::new(bpm, beats_per_bar, &tempo_changes.unwrap_or_default())
}

/// The interleaved sample offset where `beat` sounds in the rendered song.
/// It is a whole sample frame, so the L/R channels stay aligned.
fn song_offset_at(beat: f64, tempo: &TempoMap) -> usize {
    song_offset_at_rate(beat, tempo, SAMPLE_RATE)
}

/// [`song_offset_at`] in a render at `rate`.
fn song_offset_at_rate(beat: f64, tempo: &TempoMap, rate: u32) -> usize {
    tempo.frame_at(beat, rate).saturating_mul(CHANNELS as usize)
}

/// Move the playhead to `beat`. Works whether stopped, paused, or playing
/// (when stopped before the first render the position is just remembered, and
/// `transport_play` resumes from it). `bpm`, `tempo_changes` and
/// `time_signature` are the song's own, so a beat after a tempo change lands
/// where the render plays it.
#[tauri::command]
fn transport_seek(
    beat: f64,
    bpm: f64,
    tempo_changes: Option<Vec<session::TempoChange>>,
    time_signature: Option<(u8, u8)>,
    engine: State<'_, AudioEngine>,
) -> Result<u64, String> {
    engine.seek(song_offset_at(beat, &transport_tempo(bpm, tempo_changes, time_signature)))
}

/// Set (or clear) the playback loop region, in beats. The tempo arguments
/// work as in `transport_seek`.
#[tauri::command]
fn transport_set_loop(
    enabled: bool,
    start_beat: f64,
    end_beat: f64,
    bpm: f64,
    tempo_changes: Option<Vec<session::TempoChange>>,
    time_signature: Option<(u8, u8)>,
    engine: State<'_, AudioEngine>,
) -> Result<(), String> {
    let tempo = transport_tempo(bpm, tempo_changes, time_signature);
    engine.set_loop(enabled, song_offset_at(start_beat, &tempo), song_offset_at(end_beat, &tempo))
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
    // Live notes go straight to the engine, so the track's transpose is added
    // to them here. Scheduled phrases get it from `|> transpose` in the source.
    let live_transpose = match content {
        "notes" => session.tracks.iter().find(|track| track.id == track_id).map_or(0, |track| track.transpose),
        _ => 0,
    };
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
    Ok(prepared.start_at_output_sample(offset).with_transpose(live_transpose))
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

/// Validate a `.lace` file before accepting its editable representation.
#[tauri::command]
async fn import_lace(path: String) -> Result<Session, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let path = std::path::Path::new(&path);
        let source = std::fs::read_to_string(path).map_err(|e| format!("read lace: {e}"))?;
        evaluate_lace_source_impl(&source, path.parent())
    })
    .await
    .map_err(|e| format!("source import join: {e}"))?
}

/// Parse, import, and compile an in-memory editor draft before it is allowed to
/// replace the GUI Session. The returned Session is therefore both editable
/// and known to construct the same native audio graph used by playback.
fn evaluate_lace_source_impl(
    source: &str,
    base_dir: Option<&std::path::Path>,
) -> Result<Session, String> {
    let program = lace_import::parse_lace_source(source)?;
    let config = lovelace::RenderConfig {
        sample_rate: SAMPLE_RATE as f64,
        duration_seconds: 1.0,
        channels: CHANNELS as usize,
        rng_seed: None,
    };
    // Validate the original before import can drop any expressions. Use
    // the same run to measure clips whose length depends on the singer.
    let durations = lovelace::sample_durations_with_base(
        &program,
        base_dir.map(std::path::Path::to_path_buf).unwrap_or_else(plugins::plugins_dir),
        &config,
    )
    .map_err(|e| format!("compile: {e}"))?;
    let mut session = lace_import::import_lace_program(source, base_dir, &program, durations)?;
    apply_plugin_imports(&mut session);
    if session.tracks.iter().any(|track| !track.is_group) {
        let canonical_source = session.to_lace().map_err(|e| format!("emit: {e}"))?;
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
/// `serial` is the number from `transport_reserve`, as for a Play.
#[tauri::command]
async fn audition_lace(path: String, serial: u64, engine: State<'_, AudioEngine>) -> Result<(), String> {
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
    engine.load_and_play(samples, SAMPLE_RATE, CHANNELS, serial)
}

/// The mix of `session` as playback hears it. When `start_beat`/`end_beat`
/// describe a valid range (`end_beat > start_beat >= 0`, both finite), only
/// those bars are kept. The whole song is still rendered, then cut, so the
/// audio inside the range is bit-for-bit the same.
fn render_session_range(session: &Session, start_beat: f64, end_beat: f64) -> Result<Vec<f32>, String> {
    render_session_range_at(session, start_beat, end_beat, SAMPLE_RATE)
}

/// [`render_session_range`], rendered by the engine at `rate`.
fn render_session_range_at(session: &Session, start_beat: f64, end_beat: f64, rate: u32) -> Result<Vec<f32>, String> {
    let mut samples = mixdown::render_mix_at(session, &plugins::plugins_dir(), None, false, false, rate)?.mix;
    let region = end_beat.is_finite()
        && start_beat.is_finite()
        && start_beat >= 0.0
        && end_beat > start_beat;
    if region {
        let tempo = TempoMap::of(session);
        let lo = song_offset_at_rate(start_beat, &tempo, rate).min(samples.len());
        let hi = song_offset_at_rate(end_beat, &tempo, rate).min(samples.len()).max(lo);
        samples.truncate(hi);
        samples.drain(..lo);
    }
    Ok(samples)
}

/// Render the session through the mixer and write it to `path`. Pass
/// `0.0`/`0.0` (or any empty or negative range) for the whole song, or a beat
/// range for only those bars. `options` picks the format and an optional
/// loudness target. Without it the file is a dithered 16-bit WAV. Returns
/// what was written, with its loudness and true peak after any gain.
#[tauri::command]
fn bounce_session(
    mut session: Session,
    path: String,
    start_beat: f64,
    end_beat: f64,
    options: Option<export::ExportOptions>,
) -> Result<export::ExportReport, String> {
    apply_plugin_imports(&mut session);
    let options = options.unwrap_or_default();
    let rate = options.render_rate();
    let samples = render_session_range_at(&session, start_beat, end_beat, rate).map_err(|e| format!("bounce: {e}"))?;
    export::write_audio(std::path::Path::new(&path), &samples, rate, CHANNELS, &options)
}

/// Measure the loudness of the session's mix, rendered offline as an export
/// would write it. A beat range works as in `bounce_session`.
#[tauri::command]
async fn measure_session_loudness(
    mut session: Session,
    start_beat: Option<f64>,
    end_beat: Option<f64>,
) -> Result<loudness::LoudnessReport, String> {
    tauri::async_runtime::spawn_blocking(move || {
        apply_plugin_imports(&mut session);
        let samples = render_session_range(&session, start_beat.unwrap_or(0.0), end_beat.unwrap_or(0.0))
            .map_err(|e| format!("loudness: {e}"))?;
        Ok(loudness::measure(&samples, CHANNELS as usize, SAMPLE_RATE))
    })
    .await
    .map_err(|e| format!("loudness join: {e}"))?
}

/// Renders the session the way the app plays it (render_mix, with per-track
/// stems, the session's ducks and the bar grid from the tempo map) and
/// returns the engine's analysis report. See `analysis.rs` for what a stem
/// contains. The engine cannot report gain reduction yet, so the report has
/// none.
#[tauri::command]
async fn analyze_session(
    mut session: Session,
    profile: Option<String>,
    reference_path: Option<String>,
) -> Result<lovelace::analysis::Report, String> {
    tauri::async_runtime::spawn_blocking(move || {
        apply_plugin_imports(&mut session);
        let request = analysis::Request { profile, reference_path, stems: true, low_end_crossover_hz: None };
        analysis::analyze(&session, &plugins::plugins_dir(), &request)
    })
    .await
    .map_err(|e| format!("analysis join: {e}"))?
}

/// The delivery profiles, for the panel's picker.
#[tauri::command]
fn analysis_profiles() -> Vec<lovelace::analysis::Profile> {
    lovelace::analysis::profiles::all()
}

/// Which stems an export writes, and over which part of the song.
#[derive(Clone, Copy, Debug, PartialEq, serde::Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct StemChoice {
    /// One file per track: the track alone through its fader, pan, sends
    /// and the buses it feeds. The track stems add up to the master before
    /// its effects.
    pub tracks: bool,
    /// One file per bus: what the bus plays in the whole mix, after its
    /// effects. A bus stem holds sound the track stems also hold.
    pub buses: bool,
    /// One file per group: the sum of its tracks' stems.
    pub groups: bool,
}

impl Default for StemChoice {
    fn default() -> Self {
        Self { tracks: true, buses: false, groups: false }
    }
}

/// A file name the file system takes: letters, digits, spaces, `-` and `_`.
fn stem_file_name(name: &str) -> String {
    name.chars()
        .map(|c| if c.is_alphanumeric() || c == ' ' || c == '-' || c == '_' { c } else { '_' })
        .collect::<String>()
        .trim()
        .to_string()
}

/// The stems `choice` asks for, written to `dir`, named for what they are:
/// "03 Bass.wav", "Group Drums.wav", "Bus Reverb.wav". A track's number is
/// its place among the song's tracks. A beat range in `start_beat` and
/// `end_beat` keeps only those bars, as `bounce_session` does. The stems
/// are rendered at the export's sample rate and leave out the master
/// effects, so the track stems add up to the master before them.
///
/// With a loudness target, every stem gets the gain that normalises the
/// mix, so the stems keep their balance.
fn write_stems(
    session: &Session,
    dir: &std::path::Path,
    options: &export::ExportOptions,
    choice: &StemChoice,
    start_beat: f64,
    end_beat: f64,
) -> Result<Vec<export::ExportReport>, String> {
    let rate = options.render_rate();
    let base = plugins::plugins_dir();
    let render = mixdown::render_mix_at(session, &base, None, true, false, rate).map_err(|e| format!("stems: {e}"))?;
    let tempo = TempoMap::of(session);
    let range = (start_beat.is_finite() && end_beat.is_finite() && start_beat >= 0.0 && end_beat > start_beat)
        .then(|| (song_offset_at_rate(start_beat, &tempo, rate), song_offset_at_rate(end_beat, &tempo, rate)));
    let cut = |mut samples: Vec<f32>| -> Vec<f32> {
        if let Some((lo, hi)) = range {
            let lo = lo.min(samples.len());
            samples.truncate(hi.min(samples.len()).max(lo));
            samples.drain(..lo);
        }
        samples
    };
    let (gain_db, ceiling_limited) = match &options.normalize {
        Some(normalize) => export::normalization_of(&cut(render.mix.clone()), CHANNELS, rate, normalize),
        None => (0.0, false),
    };

    let mut stems: Vec<(String, Vec<f32>)> = Vec::new();
    let tracks: Vec<&session::Track> = session.tracks.iter().filter(|t| !t.is_group).collect();
    if choice.tracks {
        for (number, track) in tracks.iter().enumerate() {
            let audio = mixdown::premaster_pass(&render, &base, &[track.id]).map_err(|e| format!("stem {}: {e}", track.name))?;
            let name = match stem_file_name(&track.name) {
                n if n.is_empty() => format!("{:02} Track {}", number + 1, track.id),
                n => format!("{:02} {n}", number + 1),
            };
            stems.push((name, audio));
        }
    }
    if choice.groups {
        for group in session.tracks.iter().filter(|t| t.is_group) {
            let members: Vec<u32> = tracks.iter().filter(|t| t.group_id == Some(group.id)).map(|t| t.id).collect();
            let audio = mixdown::premaster_pass(&render, &base, &members).map_err(|e| format!("group {}: {e}", group.name))?;
            stems.push((format!("Group {}", stem_file_name(&group.name)), audio));
        }
    }
    if choice.buses {
        for bus in &session.buses {
            if let Some(audio) = mixdown::bus_pass(&render, &base, &bus.name).map_err(|e| format!("bus {}: {e}", bus.name))? {
                stems.push((format!("Bus {}", stem_file_name(&bus.name)), audio));
            }
        }
    }

    let mut written = Vec::new();
    let mut used_names: std::collections::HashSet<String> = std::collections::HashSet::new();
    for (base_name, audio) in stems {
        let mut name = base_name.clone();
        let mut n = 2;
        while !used_names.insert(name.clone()) {
            name = format!("{base_name} ({n})");
            n += 1;
        }
        let path = dir.join(format!("{name}.{}", options.format.extension()));
        let report = export::write_audio_at_gain(&path, &cut(audio), rate, CHANNELS, options.format, gain_db, ceiling_limited)
            .map_err(|e| format!("stem {name}: {e}"))?;
        written.push(report);
    }
    Ok(written)
}

/// Write the track stems of the whole song (see `write_stems`) and return
/// the written paths.
#[tauri::command]
fn export_stems(
    mut session: Session,
    dir: String,
    options: Option<export::ExportOptions>,
) -> Result<Vec<String>, String> {
    apply_plugin_imports(&mut session);
    let reports = write_stems(&session, std::path::Path::new(&dir), &options.unwrap_or_default(), &StemChoice::default(), 0.0, 0.0)?;
    Ok(reports.into_iter().map(|r| r.path).collect())
}

/// Write the stems `choice` asks for (see `write_stems`) and return what
/// each file holds. Without a choice it writes the track stems. Pass
/// `0.0`/`0.0` or leave out the beats for the whole song.
#[tauri::command]
fn export_stems_report(
    mut session: Session,
    dir: String,
    options: Option<export::ExportOptions>,
    choice: Option<StemChoice>,
    start_beat: Option<f64>,
    end_beat: Option<f64>,
) -> Result<Vec<export::ExportReport>, String> {
    apply_plugin_imports(&mut session);
    write_stems(
        &session,
        std::path::Path::new(&dir),
        &options.unwrap_or_default(),
        &choice.unwrap_or_default(),
        start_beat.unwrap_or(0.0),
        end_beat.unwrap_or(0.0),
    )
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
    let secs = TempoMap::of(session).seconds_at(total_beats);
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
    engine: State<'_, AudioEngine>,
) -> Result<RecordInfo, String> {
    meter.stop();
    let status = engine.audio_status();
    recorder.start(
        start_beat,
        count_in_secs.unwrap_or(0.0),
        device,
        meter.shared_level(),
        monitor.inner().clone(),
        status.output_latency_ms,
        status.settings.record_offset_ms,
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
async fn list_input_devices() -> Result<Vec<InputDeviceInfo>, String> {
    // CoreAudio device discovery can wait on an unresponsive hardware driver.
    // Keep the event loop available for editing and offline export meanwhile.
    tauri::async_runtime::spawn_blocking(recording::list_input_devices)
        .await
        .map_err(|e| format!("input device discovery join: {e}"))?
}

/// The outputs the system has, for the Audio dialog.
#[tauri::command]
async fn list_output_devices() -> Result<Vec<audio_device::OutputDevice>, String> {
    // Device discovery can wait on a driver that does not answer. The event
    // loop stays free meanwhile.
    tauri::async_runtime::spawn_blocking(audio::list_output_devices)
        .await
        .map_err(|e| format!("output device discovery join: {e}"))
}

/// The output that plays and the settings it was opened with.
#[tauri::command]
fn audio_status(engine: State<'_, AudioEngine>) -> audio_device::AudioStatus {
    engine.audio_status()
}

/// Keep the Audio settings and open the output they choose. The song and the
/// playhead stay. The page hears the result as an `audio://status` event.
#[tauri::command]
fn set_audio_settings(settings: audio_device::AudioSettings, engine: State<'_, AudioEngine>) -> Result<(), String> {
    engine.set_audio_settings(settings)
}

/// The input latency the system reports for `device` (or the system input),
/// in ms. `None` where the system does not say.
#[tauri::command]
async fn input_latency_ms(device: Option<String>) -> Result<Option<f64>, String> {
    tauri::async_runtime::spawn_blocking(move || recording::input_latency_ms(device.as_deref()))
        .await
        .map_err(|e| format!("input latency join: {e}"))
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

/// What the app opens when it starts, instead of the most recent project.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum StartupRequest {
    /// The bundled demo song.
    Demo,
    /// The project file at `path`.
    Project { path: String },
}

/// Reads the startup request from the command line: `lovelace-daw song.lvld`
/// opens that project, and `lovelace-daw --demo` opens the demo song. A
/// launcher that cannot pass arguments sets `LOVELACE_OPEN` to `demo` or to a
/// project path instead. The command line wins over the variable.
fn startup_request_from(args: &[String], open_var: Option<&str>) -> Option<StartupRequest> {
    let from_word = |word: &str| match word {
        "" => None,
        "demo" | "--demo" => Some(StartupRequest::Demo),
        flag if flag.starts_with('-') => None,
        path => Some(StartupRequest::Project { path: path.to_string() }),
    };
    args.iter()
        .find_map(|arg| from_word(arg))
        .or_else(|| open_var.and_then(from_word))
}

#[tauri::command]
fn startup_request() -> Option<StartupRequest> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    startup_request_from(&args, std::env::var("LOVELACE_OPEN").ok().as_deref())
}

/// The folder for the app's own state: recent projects and crash recovery.
/// `LOVELACE_PROFILE_DIR` moves it, so a second copy of the app can run next
/// to the first without the two overwriting each other's recovery data.
pub(crate) fn profile_dir<R: tauri::Runtime>(app: &tauri::AppHandle<R>) -> Result<std::path::PathBuf, String> {
    match std::env::var_os("LOVELACE_PROFILE_DIR") {
        Some(dir) if !dir.is_empty() => Ok(std::path::PathBuf::from(dir)),
        _ => app.path().app_config_dir().map_err(|e| format!("config dir: {e}")),
    }
}

/// Appends an error the page did not catch to `page-errors.log` in the
/// profile folder, so a fault that leaves the page stuck can be read later.
/// The log starts over once it passes 1 MB.
#[tauri::command]
fn log_page_error(app: tauri::AppHandle, text: String) -> Result<(), String> {
    use std::io::Write;
    let dir = profile_dir(&app)?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let path = dir.join("page-errors.log");
    let too_big = std::fs::metadata(&path).map(|m| m.len() > 1_000_000).unwrap_or(false);
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .append(!too_big)
        .truncate(too_big)
        .open(&path)
        .map_err(|e| e.to_string())?;
    let seconds = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    writeln!(file, "--- {seconds} (unix seconds)\n{text}").map_err(|e| e.to_string())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .menu(menu::build_menu)
        .on_menu_event(|app, event| menu::handle_event(app, event.id().as_ref()))
        .setup(|app| {
            let handle = app.handle().clone();
            menu::manage(&handle);
            menu::refresh_recents(&handle);
            // One shared monitoring bus: the output engine drains it, the input
            // streams feed it. Cloned into both so the passthrough crosses the
            // two audio callbacks over a lock-free ring (sprint 575).
            let monitor = Arc::new(MonitorBus::new());
            let settings_dir = profile_dir(&handle).ok();
            let engine = AudioEngine::new(handle, monitor.clone(), settings_dir).map_err(|e| e.to_string())?;
            app.manage(engine);
            app.manage(Recorder::default());
            app.manage(InputMeter::default());
            app.manage(MidiListener::default());
            app.manage(monitor);
            app.manage(sound_search::SoundSearchState::default());
            app.manage(video::VideoState::default());
            agent_link::start(app.handle());
            #[cfg(debug_assertions)]
            qa::watch(app.handle().clone());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            video::video_prepare,
            video::video_release,
            video::video_frame,
            video::video_layers,
            video::video_audio,
            video::video_read,
            video::video_write,
            video::video_still,
            video::video_media_size,
            video::video_export,
            log_page_error,
            sound_search::sound_search_available,
            sound_search::search_sounds,
            emit_lace,
            new_project_session,
            demo_project_session,
            startup_request,
            qa::qa_result,
            agent_link::agent_reply,
            save_project,
            open_project,
            project_extension,
            read_audio_duration,
            analyze_beats,
            read_audio_peaks,
            transport_reserve,
            transport_play,
            transport_swap,
            transport_set_mix,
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
            measure_session_loudness,
            analyze_session,
            analysis_profiles,
            export_stems,
            export_stems_report,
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
            list_output_devices,
            audio_status,
            set_audio_settings,
            input_latency_ms,
            start_input_meter,
            stop_input_meter,
            set_input_monitoring,
            get_input_level,
            list_midi_inputs,
            start_midi_input,
            stop_midi_input,
            vocal::vocal_view,
            plugins::list_plugins,
            file_browser::file_folders,
            file_browser::file_folder_add,
            file_browser::file_folder_remove,
            file_browser::file_folder_list,
            file_browser::file_search,
            file_browser::file_info,
            file_browser::missing_audio_files,
            recents::recents_get,
            recents::recents_push,
            recents::recents_clear,
            menu::menu_set_text_editing,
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

    /// A song at 120 BPM that slows to 60 BPM at bar 2, with one note at beat
    /// 12. The note sounds 8 seconds in: 8 beats at 120 BPM, then 4 at 60.
    fn song_that_slows_down() -> Session {
        let notes = serde_json::json!([{ "pitch": 69, "start_beats": 12.0, "length_beats": 1.0, "velocity": 0.8 }]);
        let mut session = mixdown::tests::session(vec![mixdown::tests::track(1, "sine(@pitch)", notes)]);
        session.tracks[0].clips[0].length_bars = 4.0;
        session.tempo_changes = vec![session::TempoChange { bar: 2.0, bpm: 60.0, time_signature: None }];
        session
    }

    fn first_sound(samples: &[f32]) -> usize {
        samples.iter().position(|s| s.abs() > 0.01).expect("the render has sound")
    }

    #[test]
    fn seeking_to_a_beat_after_a_tempo_change_lands_where_the_render_plays_it() {
        let session = song_that_slows_down();
        let rendered = mixdown::render_mix(&session, &plugins::plugins_dir(), None).unwrap();
        let onset = first_sound(&rendered);
        let eight_seconds = 8 * SAMPLE_RATE as usize * CHANNELS as usize;
        assert!(onset.abs_diff(eight_seconds) < 64, "the render plays the note at sample {onset}");
        let offset = song_offset_at(12.0, &TempoMap::of(&session));
        assert!(offset.abs_diff(onset) < 64, "seek to beat 12 lands at sample {offset}, the note sounds at {onset}");
    }

    #[test]
    fn a_range_export_after_a_tempo_change_starts_at_the_range() {
        let session = song_that_slows_down();
        let path = std::env::temp_dir().join(format!("lovelace_range_{}.wav", std::process::id()));
        bounce_session(session, path.to_string_lossy().into_owned(), 12.0, 13.0, None).unwrap();
        let wav = lovelace::audio::sample::SampleData::load_wav(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        let one_beat_at_60 = SAMPLE_RATE as usize * CHANNELS as usize;
        assert!(wav.buffer.len().abs_diff(one_beat_at_60) <= 2, "the range is {} samples long", wav.buffer.len());
        assert!(first_sound(&wav.buffer) < 64, "the note starts {} samples into the range", first_sound(&wav.buffer));
    }

    /// Two sine tracks, each holding one long note for two bars.
    /// The same song exported at 44.1, 48 and 96 kHz: each file says its
    /// rate, is as long, and has the same spectrum where all three reach.
    #[test]
    fn an_export_at_48_or_96_khz_sounds_like_one_at_44_1() {
        use lovelace::analysis::{spectrum, Audio};
        let session = two_track_song();
        let dir = export_dir("rates");
        let mut renders = Vec::new();
        for rate in export::EXPORT_RATES {
            let path = dir.join(format!("{rate}.wav"));
            let options = export::ExportOptions { format: export::ExportFormat::Wav32Float, normalize: None, sample_rate: Some(rate) };
            let report = bounce_session(session.clone(), path.to_string_lossy().into_owned(), 0.0, 0.0, Some(options)).unwrap();
            assert_eq!(report.sample_rate, rate);
            let file = lovelace::audio::sample::SampleData::load_wav(&path).unwrap();
            assert_eq!(file.sample_rate, rate);
            renders.push((rate, file.buffer.to_vec(), report));
        }
        let (_, base, base_report) = &renders[0];
        let base_spectrum = spectrum::third_octaves(&spectrum::Spectrum::of(&Audio::new(base, 2, 44_100)));
        let loudest = base_spectrum.iter().filter_map(|b| b.level_dbfs).fold(f64::MIN, f64::max);
        for (rate, samples, report) in &renders[1..] {
            assert!((report.duration_seconds - base_report.duration_seconds).abs() < 0.05,
                "{rate} Hz lasts {} s, 44.1 kHz lasts {} s", report.duration_seconds, base_report.duration_seconds);
            let loudness = (report.integrated_lufs.unwrap() - base_report.integrated_lufs.unwrap()).abs();
            assert!(loudness < 0.3, "{rate} Hz is {loudness} LU off");
            let bands = spectrum::third_octaves(&spectrum::Spectrum::of(&Audio::new(samples, 2, *rate)));
            for (a, b) in base_spectrum.iter().zip(&bands) {
                let (Some(la), Some(lb)) = (a.level_dbfs, b.level_dbfs) else { continue };
                if a.center_hz >= 100.0 && a.center_hz <= 10_000.0 && la > loudest - 20.0 {
                    assert!((la - lb).abs() < 1.0, "at {rate} Hz the band at {} Hz reads {lb} dB, at 44.1 kHz {la} dB", a.center_hz);
                }
            }
        }
    }

    #[test]
    fn mp3_exports_at_96_khz_render_at_48_khz() {
        let options = export::ExportOptions { format: export::ExportFormat::Mp3_320, normalize: None, sample_rate: Some(96_000) };
        assert_eq!(options.render_rate(), 48_000);
    }

    fn two_track_song() -> Session {
        let note = |pitch: u8| serde_json::json!([{ "pitch": pitch, "start_beats": 0.0, "length_beats": 8.0, "velocity": 0.8 }]);
        let mut session = mixdown::tests::session(vec![
            mixdown::tests::track(1, "sine(@pitch)", note(69)),
            mixdown::tests::track(2, "sine(@pitch)", note(76)),
        ]);
        for track in &mut session.tracks {
            track.clips[0].length_bars = 2.0;
        }
        session
    }

    fn export_dir(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("lovelace_cmd_{tag}_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_bounce_without_options_writes_a_16_bit_wav_and_reports_its_loudness() {
        let session = two_track_song();
        let path = export_dir("bounce_plain").join("mix.wav");
        let report = bounce_session(session.clone(), path.to_string_lossy().into_owned(), 0.0, 0.0, None).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        assert_eq!(&bytes[..4], b"RIFF");
        assert_eq!(u16::from_le_bytes([bytes[34], bytes[35]]), 16, "bits per sample");
        assert_eq!(report.format, export::ExportFormat::Wav16);
        assert_eq!(report.gain_db, 0.0);
        let mix = mixdown::render_mix(&session, &plugins::plugins_dir(), None).unwrap();
        let expected = loudness::measure(&mix, 2, SAMPLE_RATE);
        let close = |a: Option<f64>, b: Option<f64>| (a.unwrap() - b.unwrap()).abs() < 0.01;
        assert!(close(report.integrated_lufs, expected.integrated_lufs), "{report:?} vs {expected:?}");
        assert!(close(report.true_peak_dbtp, expected.true_peak_dbtp), "{report:?} vs {expected:?}");
        assert!((report.duration_seconds - expected.duration_seconds).abs() < 1e-6);
    }

    #[test]
    fn a_bounce_with_a_loudness_target_writes_flac_at_that_loudness() {
        let path = export_dir("bounce_target").join("mix.flac");
        let options = export::ExportOptions {
            format: export::ExportFormat::Flac24,
            normalize: Some(export::Normalize { target_lufs: -30.0, ceiling_dbtp: -1.0 }),
            sample_rate: None,
        };
        let report = bounce_session(two_track_song(), path.to_string_lossy().into_owned(), 0.0, 0.0, Some(options)).unwrap();
        assert!((report.integrated_lufs.unwrap() + 30.0).abs() <= 0.1, "{report:?}");
        assert!(!report.ceiling_limited);
        assert!(std::fs::read(&path).unwrap().starts_with(b"fLaC"));
    }

    #[test]
    fn stems_with_a_loudness_target_all_get_the_gain_of_the_mix() {
        let session = two_track_song();
        let normalize = export::Normalize { target_lufs: -20.0, ceiling_dbtp: -1.0 };
        let options = export::ExportOptions { format: export::ExportFormat::Wav24, normalize: Some(normalize), sample_rate: None };
        let dir = export_dir("stems_target");
        let reports = write_stems(&session, &dir, &options, &StemChoice::default(), 0.0, 0.0).unwrap();
        assert_eq!(reports.len(), 2);
        let mix = mixdown::render_mix(&session, &plugins::plugins_dir(), None).unwrap();
        let (mix_gain, _) = export::normalization_of(&mix, CHANNELS, SAMPLE_RATE, &normalize);
        for report in &reports {
            assert!(report.path.ends_with(".wav"), "{report:?}");
            assert!((report.gain_db - mix_gain).abs() < 1e-9, "{report:?} vs the mix gain {mix_gain}");
        }
        let paths = export_stems(session, dir.to_string_lossy().into_owned(), None).unwrap();
        assert_eq!(paths, reports.iter().map(|r| r.path.clone()).collect::<Vec<_>>());
    }

    /// Two tracks in a group "Keys", a third that plays into the bus
    /// "verb" through a low-pass, and a drive on the master.
    fn grouped_song_with_a_bus() -> Session {
        let note = |pitch: u8| serde_json::json!([{ "pitch": pitch, "start_beats": 0.0, "length_beats": 8.0, "velocity": 0.6 }]);
        let mut keys = mixdown::tests::track(10, "sine(@pitch)", serde_json::json!([]));
        keys.name = "Keys".into();
        keys.is_group = true;
        keys.clips.clear();
        let mut tracks = vec![
            keys,
            mixdown::tests::track(1, "sine(@pitch)", note(69)),
            mixdown::tests::track(2, "triangle(@pitch)", note(76)),
            mixdown::tests::track(3, "saw(@pitch)", note(57)),
        ];
        tracks[1].group_id = Some(10);
        tracks[2].group_id = Some(10);
        tracks[1].name = "Bass".into();
        tracks[3].name = "Lead/Pad".into();
        for track in tracks.iter_mut().skip(1) {
            track.clips[0].length_bars = 2.0;
        }
        let mut session = mixdown::tests::session(tracks);
        session.buses = serde_json::from_value(serde_json::json!([
            { "id": 5, "name": "verb", "inputs": [3], "effects": [{ "kind": "lpf", "params": [2000.0, 0.7] }] }
        ]))
        .unwrap();
        session.master_effects = serde_json::from_value(serde_json::json!([{ "kind": "drive", "params": [0.8, 1.0] }])).unwrap();
        session
    }

    fn read_stem(path: &str) -> Vec<f32> {
        lovelace::audio::sample::SampleData::load_wav(std::path::Path::new(path)).unwrap().buffer.to_vec()
    }

    fn float_stems() -> export::ExportOptions {
        export::ExportOptions { format: export::ExportFormat::Wav32Float, normalize: None, sample_rate: None }
    }

    /// The track stems add up to the master as it sounds before its
    /// effects: the same song rendered without them.
    #[test]
    fn the_track_stems_add_up_to_the_master_without_its_effects() {
        let session = grouped_song_with_a_bus();
        let dir = export_dir("stems_sum");
        let reports = write_stems(&session, &dir, &float_stems(), &StemChoice::default(), 0.0, 0.0).unwrap();
        assert_eq!(reports.len(), 3);
        let stems: Vec<Vec<f32>> = reports.iter().map(|r| read_stem(&r.path)).collect();
        let mut dry = session.clone();
        dry.master_effects.clear();
        let master = mixdown::render_mix(&dry, &plugins::plugins_dir(), None).unwrap();
        let with_effects = mixdown::render_mix(&session, &plugins::plugins_dir(), None).unwrap();
        let mut worst = 0.0f32;
        let mut moved = 0.0f32;
        for (i, m) in master.iter().enumerate() {
            let sum: f32 = stems.iter().map(|s| s.get(i).copied().unwrap_or(0.0)).sum();
            worst = worst.max((sum - m).abs());
            moved = moved.max((sum - with_effects[i]).abs());
        }
        assert!(worst < 1e-4, "the stems add up to within {worst} of the master without its effects");
        assert!(moved > 1e-2, "the master's drive is left out of the stems");
    }

    /// Stems of tracks, groups and buses over the loop region: each named
    /// for what it holds, each as long as the region, and a group's stem is
    /// the sum of its tracks' stems.
    #[test]
    fn stems_of_tracks_groups_and_buses_cover_only_the_loop_region() {
        let session = grouped_song_with_a_bus();
        let dir = export_dir("stems_all");
        let choice = StemChoice { tracks: true, buses: true, groups: true };
        // Beats 2 to 6 at 120 BPM: two seconds.
        let reports = write_stems(&session, &dir, &float_stems(), &choice, 2.0, 6.0).unwrap();
        let names: Vec<String> = reports.iter().map(|r| std::path::Path::new(&r.path).file_name().unwrap().to_string_lossy().into_owned()).collect();
        assert_eq!(names, ["01 Bass.wav", "02 Track 2.wav", "03 Lead_Pad.wav", "Group Keys.wav", "Bus verb.wav"]);
        for report in &reports {
            assert!((report.duration_seconds - 2.0).abs() < 1e-3, "{report:?}");
        }
        let stem = |name: &str| read_stem(&reports[names.iter().position(|n| n == name).unwrap()].path);
        let (bass, other, group) = (stem("01 Bass.wav"), stem("02 Track 2.wav"), stem("Group Keys.wav"));
        let worst = group.iter().zip(bass.iter().zip(&other)).map(|(g, (a, b))| (g - (a + b)).abs()).fold(0.0f32, f32::max);
        assert!(worst < 1e-5, "the group's stem is {worst} off the sum of its tracks");
        let bus = stem("Bus verb.wav");
        assert!(bus.iter().any(|s| s.abs() > 0.01), "the bus stem holds the bus");
    }

    #[test]
    fn the_loudness_command_measures_the_offline_mix() {
        let session = two_track_song();
        let report = tauri::async_runtime::block_on(measure_session_loudness(session.clone(), None, None)).unwrap();
        let mix = mixdown::render_mix(&session, &plugins::plugins_dir(), None).unwrap();
        assert_eq!(report, loudness::measure(&mix, 2, SAMPLE_RATE));
        assert!(report.integrated_lufs.is_some());
        let first_bar = tauri::async_runtime::block_on(measure_session_loudness(session, Some(0.0), Some(4.0))).unwrap();
        assert!((first_bar.duration_seconds - 2.0).abs() < 0.01, "{first_bar:?}");
    }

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
    fn source_round_trip_keeps_every_night_relay_section_audible() {
        let original = include_str!("../../../examples/sketches/night_relay.lace");
        let first = evaluate_lace_source_impl(original, None).expect("import composition");
        let edited = first.to_song_text().expect("emit editable source");
        let second = evaluate_lace_source_impl(&edited, None).expect("apply source");
        let emitted = second.to_lace().expect("emit reapplied song");
        let config = lovelace::RenderConfig {
            sample_rate: 44_100.0,
            duration_seconds: 1.0,
            channels: 2,
            rng_seed: Some(lovelace::DEFAULT_RNG_SEED),
        };
        let samples = lovelace::render_to_samples(&emitted, &config).expect("render song");
        for section in &second.sections {
            let start = (section.start_bar * 4.0 * 60.0 / second.bpm * 44_100.0) as usize * 2;
            let end = (((section.start_bar + section.length_bars) * 4.0 * 60.0
                / second.bpm * 44_100.0) as usize * 2).min(samples.len());
            assert!(end > start, "section {} missing from render", section.name);
            let energy: f64 = samples[start..end].iter().map(|&s| (s as f64).powi(2)).sum();
            let rms = (energy / (end - start) as f64).sqrt();
            assert!(rms > 0.001, "section {} became silent: RMS {rms}", section.name);
        }
    }

    #[test]
    fn source_evaluation_rejects_runtime_errors_before_import_can_drop_material() {
        let invalid = r#"
            synth Voice = sine(@pitch)
            pattern pulse = { C4:4 }
            track broken { Voice plays pulse * 4 }
            section main { broken }
            song sketch { main }
            play(sketch)
        "#;
        let error = evaluate_lace_source_impl(invalid, None)
            .expect_err("an invalid pattern expression must not become a successful empty song");
        assert!(error.contains("cannot multiply Pattern"), "unexpected error: {error}");
    }

    #[test]
    fn the_command_line_chooses_what_opens_at_startup() {
        let args = |words: &[&str]| words.iter().map(|w| w.to_string()).collect::<Vec<_>>();
        let project = |path: &str| Some(StartupRequest::Project { path: path.into() });
        assert_eq!(startup_request_from(&args(&[]), None), None);
        assert_eq!(startup_request_from(&args(&["--demo"]), None), Some(StartupRequest::Demo));
        assert_eq!(startup_request_from(&args(&["song.lvld"]), None), project("song.lvld"));
        assert_eq!(startup_request_from(&args(&["--no-watch", "song.lvld"]), None), project("song.lvld"));
        assert_eq!(startup_request_from(&args(&[]), Some("demo")), Some(StartupRequest::Demo));
        assert_eq!(startup_request_from(&args(&[]), Some("/songs/a.lvld")), project("/songs/a.lvld"));
        assert_eq!(startup_request_from(&args(&["song.lvld"]), Some("demo")), project("song.lvld"));
        assert_eq!(startup_request_from(&args(&[]), Some("")), None);
    }

    #[test]
    fn a_voice_ending_on_a_bar_line_does_not_add_a_silent_bar() {
        // At 84 BPM two bars are 137142.857... frames at the voice rate.
        let source = r#"
            ctx tempo = 84
            sample line_one = sing([{ ipa: "mi", pitch: C4, length: 2bars }])
            song tune { section first { line_one at beat(0) } }
            play(tune)
        "#;
        let session = evaluate_lace_source_impl(source, None).unwrap();
        assert_eq!(session.tracks[0].clips[0].length_bars, 2.0);
        assert_eq!(session.sections[0].length_bars, 2.0);

        let extended = source.replace("length: 2bars", "length: 5.715");
        let session = evaluate_lace_source_impl(&extended, None).unwrap();
        assert!(session.tracks[0].clips[0].length_bars > 2.0);
        assert_eq!(session.sections[0].length_bars, 3.0);

        let marked = format!("{extended}\nsection \"pickup\" at bar(0) to bar(1)\n");
        let session = evaluate_lace_source_impl(&marked, None).unwrap();
        assert_eq!(session.sections[0].name, "pickup");
        assert_eq!(session.sections[0].length_bars, 1.0);
    }

    #[test]
    fn editing_a_note_keeps_the_spoken_pickup_and_updates_the_clip_length() {
        let source = r#"
            ctx tempo = 120
            phrase call {
                "Take me" /tʰeɪk mi/
                "home" /hoʊm/ @land A3:2beats
            }
            sample line_one = speak(call)
            song tune { section first { line_one at beat(0) } }
            play(tune)
        "#;
        let original = evaluate_lace_source_impl(source, None).unwrap();
        let text = original.to_lace().unwrap();
        assert!(text.contains(r#""Take me" /tʰeɪk mi/"#));
        let longer = text.replace("@land A3:2beats", "@land A3:5beats");
        let revised = evaluate_lace_source_impl(&longer, None).unwrap();
        let duration = |session: &Session| session.tracks[0].clips[0].length_bars;
        assert!(duration(&original) > 0.5, "the pickup should precede two beats");
        assert!((duration(&revised) - duration(&original) - 0.75).abs() < 1e-6);

        let restored = evaluate_lace_source_impl(&text, None).unwrap();
        assert_eq!(restored.to_lace().unwrap(), text);
        assert_eq!(duration(&restored), duration(&original));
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
        assert!(error.starts_with("line 1:"), "unexpected error: {error}");
    }

    #[test]
    fn read_audio_peaks_tracks_the_envelope() {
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
        let peaks = read_audio_peaks(path.to_string_lossy().to_string(), 64).expect("peaks");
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
    fn read_audio_peaks_separates_stereo_channels() {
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
        let peaks = read_audio_peaks(path.to_string_lossy().to_string(), 64).expect("peaks");
        let _ = std::fs::remove_file(&path);

        let right = peaks.right.expect("stereo source must have a right lane");
        assert_eq!(peaks.left.len(), 64);
        assert_eq!(right.len(), 64);
        // Left channel is loud; right channel is silent — the separation is visible.
        assert!(peaks.left[5] > 0.5, "left lane should be loud, got {}", peaks.left[5]);
        assert!(right.iter().all(|&p| p < 0.05), "right lane should be silent");
    }
}
