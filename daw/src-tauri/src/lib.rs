mod audio;
mod midi;
mod project;
mod session;

use audio::{AudioEngine, CHANNELS, SAMPLE_RATE};
use project::{default_session, ProjectFile, PROJECT_EXTENSION};
use session::Session;
use tauri::{Manager, State};

#[tauri::command]
fn emit_lace(session: Session) -> Result<String, String> {
    session.to_lace().map_err(|e| e.to_string())
}

#[tauri::command]
fn new_project_session() -> Session {
    default_session()
}

#[tauri::command]
fn save_project(session: Session, path: String) -> Result<(), String> {
    ProjectFile::new(session)
        .save(&path)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn open_project(path: String) -> Result<Session, String> {
    ProjectFile::load(&path)
        .map(|p| p.session)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn project_extension() -> &'static str {
    PROJECT_EXTENSION
}

/// (Re-)render the session and start playback. Always renders fresh so edits
/// take effect immediately; the engine resumes from the current playhead
/// position (clamped to the new buffer), so pause→edit→play continues in
/// place. The frontend uses `transport_resume` for the cheap path when
/// nothing has changed since the last render.
#[tauri::command]
fn transport_play(
    session: Session,
    metronome: bool,
    engine: State<'_, AudioEngine>,
) -> Result<(), String> {
    let lace = if metronome {
        session.to_lace_with_metronome()
    } else {
        session.to_lace()
    }
    .map_err(|e| e.to_string())?;
    let duration_secs = estimate_duration_seconds(&session);
    let samples = lovelace::render_to_samples(
        &lace,
        &lovelace::RenderConfig {
            sample_rate: SAMPLE_RATE as f64,
            duration_seconds: duration_secs,
            channels: CHANNELS as usize,
            rng_seed: None,
        },
    )
    .map_err(|e| format!("render: {e}"))?;
    engine.load_and_play(samples, SAMPLE_RATE, CHANNELS)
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

/// Render the session to a WAV file. When `start_beat`/`end_beat` describe a
/// valid range (`end_beat > start_beat >= 0`, both finite) only those bars are
/// written — the whole song is still rendered, then sliced, so the audio inside
/// the region is bit-for-bit what playback produces. Pass `0.0`/`0.0` (or any
/// empty/negative range) to bounce the whole song.
#[tauri::command]
fn bounce_session(
    session: Session,
    path: String,
    start_beat: f64,
    end_beat: f64,
) -> Result<(), String> {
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
    if !region {
        return lovelace::render(&lace, &path, cfg).map_err(|e| format!("bounce: {e}"));
    }
    let samples = lovelace::render_to_samples(&lace, &cfg).map_err(|e| format!("bounce: {e}"))?;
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
        let stem = Session {
            tracks: vec![t],
            ..session.clone()
        };
        let lace = stem.to_lace().map_err(|e| e.to_string())?;
        // All stems share the full song's length so they line up on import.
        let duration = estimate_duration_seconds(&session);
        // De-dup / sanitise the file name.
        let mut base: String = track
            .name
            .chars()
            .map(|c| if c.is_alphanumeric() || c == ' ' || c == '-' || c == '_' { c } else { '_' })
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
        lovelace::render(
            &lace,
            &path,
            lovelace::RenderConfig {
                sample_rate: SAMPLE_RATE as f64,
                duration_seconds: duration,
                channels: CHANNELS as usize,
                rng_seed: None,
            },
        )
        .map_err(|e| format!("stem {name}: {e}"))?;
        written.push(path.to_string_lossy().into_owned());
    }
    Ok(written)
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

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let handle = app.handle().clone();
            let engine = AudioEngine::new(handle).map_err(|e| e.to_string())?;
            app.manage(engine);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            emit_lace,
            new_project_session,
            save_project,
            open_project,
            project_extension,
            transport_play,
            transport_resume,
            transport_pause,
            transport_stop,
            transport_seek,
            transport_set_loop,
            bounce_session,
            export_stems,
            export_midi,
            import_midi,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
