use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};

use crate::session::{Bus, Clip, Duck, EffectSpec, Note, Session, Track};

pub const PROJECT_VERSION: u32 = 2;
use crate::project_document::ProjectDocument;
pub const PROJECT_EXTENSION: &str = "lvld";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectFile {
    pub version: u32,
    pub project: ProjectDocument,
}

#[derive(Debug)]
pub enum ProjectError {
    Io(std::io::Error),
    Json(serde_json::Error),
    UnsupportedVersion(u32),
    InvalidDocument(String),
    /// A save that did not complete. The message says which file and why.
    Save(String),
}

impl std::fmt::Display for ProjectError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ProjectError::InvalidDocument(error) => write!(f, "invalid project: {error}"),
            ProjectError::Save(message) => f.write_str(message),
            ProjectError::Io(e) => write!(f, "io: {e}"),
            ProjectError::Json(e) => write!(f, "json: {e}"),
            ProjectError::UnsupportedVersion(v) => {
                write!(f, "unsupported project version {v} (this build supports {PROJECT_VERSION})")
            }
        }
    }
}

impl std::error::Error for ProjectError {}

impl From<std::io::Error> for ProjectError {
    fn from(e: std::io::Error) -> Self {
        ProjectError::Io(e)
    }
}

impl From<serde_json::Error> for ProjectError {
    fn from(e: serde_json::Error) -> Self {
        ProjectError::Json(e)
    }
}

impl ProjectFile {
    pub fn new(project: impl Into<ProjectDocument>) -> Self {
        Self {
            version: PROJECT_VERSION,
            project: project.into(),
        }
    }

    /// Writes the project to `path` so that a crash or a full disk never
    /// leaves a damaged file. See [`replace_project_file`].
    pub fn save(&self, path: impl AsRef<Path>) -> Result<(), ProjectError> {
        self.project.validate().map_err(ProjectError::InvalidDocument)?;
        let json = serde_json::to_string_pretty(self)?;
        replace_project_file(path.as_ref(), json.as_bytes(), |file, contents| file.write_all(contents))
    }

    pub fn load(path: impl AsRef<Path>) -> Result<Self, ProjectError> {
        Self::from_json(&std::fs::read_to_string(path)?)
    }

    fn from_json(raw: &str) -> Result<Self, ProjectError> {
        let value: serde_json::Value = serde_json::from_str(raw)?;
        let version = value.get("version").and_then(|value| value.as_u64())
            .ok_or_else(|| ProjectError::InvalidDocument("missing project version".into()))?;
        let project = match version {
            1 => {
                let session: Session = serde_json::from_value(value.get("session").cloned()
                    .ok_or_else(|| ProjectError::InvalidDocument("missing legacy session".into()))?)?;
                Self::new(session)
            }
            2 => serde_json::from_value(value)?,
            other => return Err(ProjectError::UnsupportedVersion(other.min(u32::MAX as u64) as u32)),
        };
        project.project.validate().map_err(ProjectError::InvalidDocument)?;
        Ok(project)
    }
}

/// The file that holds the previous version of a project: `song.lvld.bak`
/// next to `song.lvld`. Only a complete project that loads is ever kept
/// there, so the user can rename it back by hand after a bad save.
pub fn backup_path(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".bak");
    path.with_file_name(name)
}

/// Replaces the file at `path` with `contents`, which `write` puts into an
/// open file.
///
/// 1. `write` fills a new file in the same folder, which is then flushed to disk.
/// 2. When the file at `path` is a complete project that differs from
///    `contents`, it is copied to [`backup_path`] the same way.
/// 3. The new file is renamed over `path`. On one volume the rename is
///    atomic: a reader sees the old file or the new one, never a part.
/// 4. The folder is flushed to disk, so the rename survives a crash.
///
/// When a step fails, the file at `path` is unchanged and no new file stays behind.
fn replace_project_file(
    path: &Path,
    contents: &[u8],
    write: impl FnOnce(&mut File, &[u8]) -> std::io::Result<()>,
) -> Result<(), ProjectError> {
    let failed = |reason: String| {
        ProjectError::Save(format!(
            "Lovelace could not save {}, because {reason}. The project file on disk is unchanged.",
            path.display()
        ))
    };
    if path.file_name().is_none() {
        return Err(failed("it is a folder path, not a file path".into()));
    }
    // A link stays a link: the save replaces the file it points to.
    let is_link = std::fs::symlink_metadata(path).is_ok_and(|meta| meta.file_type().is_symlink());
    let path = if is_link {
        std::fs::canonicalize(path).map_err(|e| failed(format!("the file it links to cannot be found: {e}")))?
    } else {
        path.to_path_buf()
    };

    let mut staged = StagedFile::create(&path)
        .map_err(|e| failed(format!("it could not create a new file in that folder: {e}")))?;
    write(staged.file(), contents)
        .and_then(|()| staged.file().sync_all())
        .map_err(|e| failed(format!("writing the new version failed: {e}")))?;
    if let Ok(meta) = std::fs::metadata(&path) {
        // The new file gets the permissions the old one had.
        let _ = staged.file().set_permissions(meta.permissions());
    }

    keep_previous_version(&path, contents).map_err(failed)?;

    staged
        .rename_over(&path)
        .map_err(|e| failed(format!("it could not replace the file with the new version: {e}")))?;
    sync_folder(&path).map_err(|e| {
        ProjectError::Save(format!(
            "Lovelace saved {}, but could not flush its folder to disk: {e}. A crash now could undo the save.",
            path.display()
        ))
    })
}

/// Copies the project at `path` to [`backup_path`], unless it is missing, is
/// already `contents`, or is not a complete project. A damaged file never
/// replaces the backup, because the backup is the last version that loads.
/// The error says why the copy failed.
fn keep_previous_version(path: &Path, contents: &[u8]) -> Result<(), String> {
    let previous = match std::fs::read(path) {
        Ok(previous) => previous,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(format!("it could not read the previous version to keep as a backup: {e}")),
    };
    if previous == contents {
        return Ok(());
    }
    let loads = std::str::from_utf8(&previous).is_ok_and(|text| ProjectFile::from_json(text).is_ok());
    if !loads {
        return Ok(());
    }
    let backup = backup_path(path);
    let failed = |e: std::io::Error| format!("it could not write the backup {}: {e}", backup.display());
    let mut staged = StagedFile::create(&backup).map_err(failed)?;
    staged.file().write_all(&previous).and_then(|()| staged.file().sync_all()).map_err(failed)?;
    staged.rename_over(&backup).map_err(failed)
}

/// Flushes the folder that holds `path`, so a rename in it reaches the disk.
/// Only Unix can open a folder to flush it.
fn sync_folder(path: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        let folder = path.parent().filter(|folder| !folder.as_os_str().is_empty()).unwrap_or(Path::new("."));
        File::open(folder)?.sync_all()?;
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

/// A new file next to `target`, written in full before it is renamed over
/// `target`. Its name starts with a dot and is unique to this save. When it
/// is dropped before the rename, the file is removed.
struct StagedFile {
    path: PathBuf,
    file: Option<File>,
}

impl StagedFile {
    fn create(target: &Path) -> std::io::Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let mut name = std::ffi::OsString::from(".");
        name.push(target.file_name().unwrap_or_default());
        name.push(format!(".saving-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        let path = target.with_file_name(name);
        let file = std::fs::OpenOptions::new().write(true).create_new(true).open(&path)?;
        Ok(Self { path, file: Some(file) })
    }

    fn file(&mut self) -> &mut File {
        self.file.as_mut().expect("the staged file is open until the rename")
    }

    fn rename_over(mut self, target: &Path) -> std::io::Result<()> {
        // Windows cannot rename a file that is still open.
        drop(self.file.take());
        std::fs::rename(&self.path, target)?;
        self.path = PathBuf::new();
        Ok(())
    }
}

impl Drop for StagedFile {
    fn drop(&mut self) {
        drop(self.file.take());
        if !self.path.as_os_str().is_empty() {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

/// A quiet, structurally complete project for `New`.
///
/// New means the user's music, not the bundled demo. Keeping this as a real
/// `Session` (rather than a frontend-only special case) makes browser fallback,
/// Tauri, save/reopen, and tests agree on the blank-project contract.
pub fn blank_session() -> Session {
    Session {
        bpm: 120.0,
        time_signature: (4, 4),
        tracks: Vec::new(),
        master_volume: 1.0,
        master_pan: 0.0,
        swing: 0.0,
        markers: Vec::new(),
        title: None,
        author: None,
        notes: None,
        metronome_volume: 0.5,
        master_effects: Vec::new(),
        loop_region: None,
        master_automation_view: None,
        master_fx_bypass: false,
        master_automation: std::collections::HashMap::new(),
        master_muted: false,
        imports: Vec::new(),
        preserved: Default::default(),
        instruments: Vec::new(),
        patterns: Vec::new(),
        tempo_changes: Vec::new(),
        effect_chains: Vec::new(),
        sections: Vec::new(),
        buses: Vec::new(),
        master_mix: Vec::new(),
        ducks: Vec::new(),
        graph_synths: Vec::new(),
    }
}

/// Thin ctor so the demo composition below reads like a score.
fn note(pitch: u8, start_beats: f64, length_beats: f64, velocity: f32) -> Note {
    Note { pitch, start_beats, length_beats, velocity, ..Default::default() }
}

/// One looped/placed clip carrying `notes`, positioned at `start_bars` for
/// `length_bars`. `looped` tiles the content to fill the span.
fn clip(id: u32, start_bars: f64, length_bars: f64, looped: bool, notes: Vec<Note>) -> Clip {
    Clip { id, start_bars, length_bars, loop_clip: looped, notes, ..Default::default() }
}

/// Base track with sensible defaults — the composition only overrides what it
/// cares about (instrument, effects, volume, pan, colour, automation, clips).
fn base_track(id: u32, name: &str, instrument: &str) -> Track {
    Track {
        id,
        name: name.into(),
        instrument: instrument.into(),
        source_synth: None,
        muted: false,
        solo: false,
        volume: 1.0,
        pan: 0.0,
        transpose: 0,
        effects: vec![],
        collapsed: false,
        height: None,
        locked: false,
        is_group: false,
        group_id: None,
        automation: Default::default(),
        automation_view: None,
        delay_beats: 0.0,
        solo_defeat: false,
        fx_bypass: false,
        icon: None,
        drum_view: false,
        swing: None,
        effect_chain_id: None,
        sends: Vec::new(),
        macros: Vec::new(),
        notes: None,
        color: None,
        clips: vec![],
    }
}

fn fx(kind: &str, params: &[f64]) -> EffectSpec {
    EffectSpec { kind: kind.into(), params: params.to_vec(), ..Default::default() }
}

/// Bundled demo song — "Copper Sunrise": 16 bars of melodic house in
/// F minor at 124 BPM (i–VI–III–VII: Fm–D♭–A♭–E♭). It arranges itself: a soft
/// pad + arp intro, drums and a plucky offbeat bass build in, and a
/// velocity-shaped lead hook lands the drop — with a sidechain-style volume
/// pump on the pad. Rich enough to say "this DAW can DO that", small enough to
/// stay an inviting starting point. See planning/sprint-583-default-song-banger.md.
pub fn default_session() -> Session {

    // ── Chord tones (MIDI). Progression Fm – D♭ – A♭ – E♭, one chord per bar.
    // Pad: three-note voicings, whole notes, over a 4-bar (16-beat) loop.
    let pad_notes = vec![
        // bar 0 — Fm (F3 A♭3 C4)
        note(53, 0.0, 4.0, 0.62), note(56, 0.0, 4.0, 0.62), note(60, 0.0, 4.0, 0.62),
        // bar 1 — D♭ (D♭3 F3 A♭3)
        note(49, 4.0, 4.0, 0.62), note(53, 4.0, 4.0, 0.62), note(56, 4.0, 4.0, 0.62),
        // bar 2 — A♭ (A♭3 C4 E♭4)
        note(56, 8.0, 4.0, 0.62), note(60, 8.0, 4.0, 0.62), note(63, 8.0, 4.0, 0.62),
        // bar 3 — E♭ (E♭3 G3 B♭3)
        note(51, 12.0, 4.0, 0.62), note(55, 12.0, 4.0, 0.62), note(58, 12.0, 4.0, 0.62),
    ];

    // Arp: 8th-note run through each bar's chord tones, up-and-back.
    let arp_bar = |start: f64, tones: [u8; 4]| -> Vec<Note> {
        let seq = [tones[0], tones[1], tones[2], tones[3], tones[2], tones[1], tones[0], tones[1]];
        seq.iter()
            .enumerate()
            .map(|(i, &p)| note(p, start + i as f64 * 0.5, 0.5, if i % 2 == 0 { 0.5 } else { 0.42 }))
            .collect()
    };
    let mut arp_notes = Vec::new();
    arp_notes.extend(arp_bar(0.0, [65, 68, 72, 77])); // Fm
    arp_notes.extend(arp_bar(4.0, [61, 65, 68, 73])); // D♭
    arp_notes.extend(arp_bar(8.0, [68, 72, 75, 80])); // A♭
    arp_notes.extend(arp_bar(12.0, [63, 67, 70, 75])); // E♭

    // Bass: plucky offbeat 8ths on each bar's root — sits in the gaps of the
    // four-on-the-floor kick so the groove pumps without any sidechain wiring.
    let bass_bar = |start: f64, root: u8| -> Vec<Note> {
        [0.5f64, 1.5, 2.5, 3.5]
            .iter()
            .map(|&o| note(root, start + o, 0.5, 0.9))
            .collect::<Vec<_>>()
    };
    let mut bass_notes = Vec::new();
    bass_notes.extend(bass_bar(0.0, 41)); // F2
    bass_notes.extend(bass_bar(4.0, 37)); // D♭2
    bass_notes.extend(bass_bar(8.0, 44)); // A♭2
    bass_notes.extend(bass_bar(12.0, 39)); // E♭2

    // Sub: one sustained sine per bar an octave below the bass root, giving the
    // mix real 30–60 Hz weight the plucky saw bass can't (a pure sine sub under a
    // mid-forward bass is the standard EDM low-end split — see Snoman, *Dance
    // Music Manual*, 3e, ch. "Bass"). Whole notes so the foundation never gaps;
    // centred (mono bass) so the low end stays phase-solid.
    let sub_bar = |start: f64, root: u8| -> Vec<Note> { vec![note(root, start, 4.0, 0.95)] };
    let mut sub_notes = Vec::new();
    sub_notes.extend(sub_bar(0.0, 29)); // F1
    sub_notes.extend(sub_bar(4.0, 25)); // D♭1
    sub_notes.extend(sub_bar(8.0, 32)); // A♭1
    sub_notes.extend(sub_bar(12.0, 27)); // E♭1

    // Kick: four-on-the-floor, downbeat accented. 1-bar loop.
    let kick_notes = vec![
        note(36, 0.0, 0.5, 0.98),
        note(36, 1.0, 0.5, 0.85),
        note(36, 2.0, 0.5, 0.9),
        note(36, 3.0, 0.5, 0.85),
    ];

    // Hats: offbeat 8ths. 1-bar loop.
    let hat_notes = vec![
        note(72, 0.5, 0.25, 0.5),
        note(72, 1.5, 0.25, 0.55),
        note(72, 2.5, 0.25, 0.5),
        note(72, 3.5, 0.25, 0.6),
    ];

    // Lead hook: two 4-bar phrases over the 8-bar drop — a STATEMENT (bars 0–3)
    // and an ANSWER (bars 4–7) that climbs a register higher (up to A♭5), so the
    // hook develops instead of just repeating. Velocity-shaped so the filter
    // (`lpf(1200 + @velocity*4200, …)`) opens on the accents. Played once, not
    // looped (see the clip below).
    let lead_notes = vec![
        // Statement (bars 0–3).
        note(72, 0.0, 1.0, 0.9),   // C5
        note(70, 1.0, 0.5, 0.72),  // B♭4
        note(68, 1.5, 0.5, 0.8),   // A♭4
        note(72, 2.0, 1.0, 0.85),  // C5
        note(68, 3.0, 1.0, 0.7),   // A♭4
        note(65, 4.0, 1.5, 0.92),  // F4 (dotted quarter)
        note(68, 5.5, 0.5, 0.68),  // A♭4
        note(73, 6.0, 1.0, 0.98),  // D♭5
        note(72, 7.0, 1.0, 0.8),   // C5
        note(75, 8.0, 1.0, 0.96),  // E♭5
        note(72, 9.0, 0.5, 0.74),  // C5
        note(68, 9.5, 0.5, 0.8),   // A♭4
        note(70, 10.0, 1.0, 0.86), // B♭4
        note(68, 11.0, 1.0, 0.7),  // A♭4
        note(65, 12.0, 2.0, 0.9),  // F4 (half)
        note(68, 14.0, 1.0, 0.7),  // A♭4
        note(72, 15.0, 1.0, 0.86), // C5
        // Answer (bars 4–7) — same chords, a step higher, cresting on A♭5.
        note(75, 16.0, 1.0, 0.88), // E♭5
        note(77, 17.0, 1.0, 0.95), // F5
        note(72, 18.0, 0.5, 0.72), // C5
        note(68, 18.5, 0.5, 0.8),  // A♭4
        note(72, 19.0, 1.0, 0.82), // C5
        note(73, 20.0, 1.5, 0.9),  // D♭5 (dotted quarter)
        note(77, 21.5, 0.5, 0.7),  // F5
        note(80, 22.0, 1.0, 0.98), // A♭5 (peak)
        note(77, 23.0, 1.0, 0.8),  // F5
        note(75, 24.0, 1.0, 0.92), // E♭5
        note(72, 25.0, 0.5, 0.7),  // C5
        note(75, 25.5, 0.5, 0.82), // E♭5
        note(68, 26.0, 1.0, 0.85), // A♭4
        note(72, 27.0, 1.0, 0.72), // C5
        note(70, 28.0, 2.0, 0.9),  // B♭4 (half — settles)
        note(68, 30.0, 1.0, 0.68), // A♭4
        note(65, 31.0, 1.0, 0.86), // F4 (resolves home)
    ];

    // Sidechain pump on the pad: a REAL `duck { trigger: kick_bus, target:
    // pad_bus }` (sprint 584d) replaces the old ~112-breakpoint volume
    // automation. The kick bus's envelope ducks the pad bus on every kick hit —
    // and because the kick only enters at bar 2, the pump starts itself; no
    // "hold flat until beat 8" bookkeeping. The pad sits at 0.5 (what the old
    // pump's baseline held it to) so removing the automation doesn't double its
    // level; the duck dips it from there. Depth/timing = the classic house pump
    // at 124 BPM (quarter ≈ 484 ms): a firm −8 dB dip, ~4 ms grab, ~190 ms
    // release so it recovers just before the next downbeat.

    // ── Tracks. Each track plays only where it has clips, so the flat timeline
    // itself is the arrangement: pad+arp from bar 0, drums from bar 2, bass from
    // bar 4, lead hook from bar 8 — an intro that grows into a full drop.
    // Width from ONE wide supersaw (sprint 593). The pad is a single spread
    // supersaw whose detuned voices render a genuinely decorrelated L/R image
    // per voice (`SuperSaw::process` with spread), and — now that stereo
    // survives a bus (dual-inject, sprint 593) — that width reaches `pad_bus`
    // intact instead of collapsing to the track pan. The pad's tone-shaping and
    // space (lpf/chorus/reverb) live on the BUS, whose FX run per channel (L in
    // the graph, R on the cloned `bus_fx_right`), so they preserve and even add
    // to the width rather than folding it. One track, one bus, one duck — the
    // sprint-586 doubled hard-panned workaround retired. (Owsinski, *The Mixing
    // Engineer's Handbook*, 4e, "Stereo & Width"; Izhaki, *Mixing Audio*, 2e §16
    // on decorrelation.)
    let mut pad = base_track(3, "Pad", "supersaw(@pitch, 9, 20, 0.9)");
    pad.color = Some("#6a8cc7".into());
    pad.volume = 0.825; // the duck pumps from here (bus carries the tone/space FX)
    pad.pan = 0.0;
    pad.clips = vec![clip(30, 0.0, 16.0, true, pad_notes)];

    let mut arp = base_track(5, "Arp", "saw(@pitch)");
    arp.effects = vec![fx("hpf", &[480.0, 0.1]), fx("delay", &[0.1814, 0.3, 0.22]), fx("reverb", &[0.5, 0.3, 0.16])];
    arp.volume = 0.63;
    arp.pan = 0.22;
    arp.color = Some("#5fb98e".into());
    arp.clips = vec![clip(50, 0.0, 16.0, true, arp_notes)];

    let mut kick = base_track(1, "Kick", "kick(0.9)");
    kick.volume = 1.425;
    kick.color = Some("#e8563f".into());
    kick.clips = vec![clip(10, 2.0, 14.0, true, kick_notes)];

    let mut hats = base_track(6, "Hats", "hat(0.05)");
    hats.volume = 1.425;
    hats.pan = -0.18;
    hats.swing = Some(0.12);
    hats.color = Some("#9aa0a6".into());
    hats.clips = vec![clip(60, 2.0, 14.0, true, hat_notes)];

    let mut bass = base_track(2, "Bass", "saw(@pitch) -> lpf(420 + @velocity*600, 0.5)");
    bass.effects = vec![fx("drive", &[0.3])];
    bass.volume = 1.35;
    bass.color = Some("#d99a3a".into());
    bass.clips = vec![clip(20, 4.0, 12.0, true, bass_notes)];

    let mut sub = base_track(8, "Sub", "sine(@pitch) -> lpf(180, 0.3)");
    sub.volume = 0.55;
    sub.color = Some("#8a5a2a".into());
    sub.clips = vec![clip(80, 4.0, 12.0, true, sub_notes)];

    let mut lead = base_track(4, "Lead", "saw(@pitch) -> lpf(1200 + @velocity*4200, 0.4)");
    lead.effects = vec![fx("delay", &[0.3629, 0.28, 0.24]), fx("reverb", &[0.6, 0.25, 0.18])];
    lead.volume = 1.08;
    lead.pan = -0.1;
    lead.color = Some("#c77dbb".into());
    lead.clips = vec![clip(40, 8.0, 8.0, false, lead_notes)];

    Session {
        bpm: 124.0,
        time_signature: (4, 4),
        // The faders carry the mix level into the glue compressor and
        // limiter, so the master fader stays at unity after them.
        master_volume: 1.0,
        master_pan: 0.0,
        swing: 0.0,
        markers: vec![],
        title: Some("Copper Sunrise".into()),
        author: None,
        notes: None,
        metronome_volume: 0.5,
        // Glue bus compression + a brick-wall limiter so the mix stays under
        // 0 dBFS no matter what the user piles on next.
        master_effects: vec![fx("compress", &[-16.0, 3.0, 0.008, 0.14, 10.5]), fx("limit", &[-1.0, 0.05])],
        loop_region: None,
        master_automation_view: None,
        master_fx_bypass: false,
        master_muted: false,
        imports: Vec::new(),
        preserved: Default::default(),
        instruments: Vec::new(),
        patterns: Vec::new(),
        tempo_changes: Vec::new(),
        effect_chains: Vec::new(),
        sections: Vec::new(),
        // Kick and pad each get a bus so the pad can be sidechained to the kick.
        // Routing a track to a bus removes it from the direct master sum, so
        // these don't double-count. Track ids: kick = 1, pad = 3.
        // The pad's tone/space FX live on `pad_bus` (not the track) so they run
        // per channel and preserve the wide supersaw's stereo image through the
        // bus (sprint 593); the duck ducks the whole bus after the FX.
        buses: vec![
            Bus { id: 1, name: "kick_bus".into(), inputs: vec![1], effects: vec![], source: None, modified: false },
            Bus { id: 2, name: "pad_bus".into(), inputs: vec![3], effects: vec![fx("lpf", &[2400.0, 0.2]), fx("chorus", &[0.3, 5.0, 0.3]), fx("reverb", &[0.7, 0.26, 0.22])], source: None, modified: false },
        ],
        master_mix: Vec::new(),
        // The house pump: the kick bus ducks the pad bus −8 dB, 4 ms attack,
        // 190 ms release (recovers just before the next 124-BPM downbeat).
        ducks: vec![Duck {
            trigger: "kick_bus".into(),
            target: "pad_bus".into(),
            amount_db: -8.0,
            attack_ms: Some(4.0),
            release_ms: Some(190.0),
            source: None,
            modified: false,
        }],
        graph_synths: Vec::new(),
        master_automation: std::collections::HashMap::new(),
        tracks: vec![kick, bass, sub, pad, lead, arp, hats],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    fn unique_path() -> std::path::PathBuf {
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir().join(format!(
            "lovelace_daw_test_{}_{}.{}",
            std::process::id(),
            id,
            PROJECT_EXTENSION
        ))
    }

    /// An empty folder of its own, so a test can see every file a save leaves.
    fn empty_folder() -> std::path::PathBuf {
        let folder = unique_path().with_extension("folder");
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    fn files_in(folder: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(folder).unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    fn project_titled(title: &str) -> ProjectFile {
        let mut session = blank_session();
        session.title = Some(title.into());
        ProjectFile::new(session)
    }

    #[test]
    fn saving_over_a_project_keeps_the_previous_version_as_the_backup() {
        let folder = empty_folder();
        let path = folder.join("song.lvld");
        project_titled("first").save(&path).unwrap();
        let first = std::fs::read(&path).unwrap();
        assert_eq!(files_in(&folder), ["song.lvld"], "a first save has nothing to back up");

        project_titled("second").save(&path).unwrap();
        assert_eq!(std::fs::read(backup_path(&path)).unwrap(), first);
        assert_eq!(ProjectFile::load(&path).unwrap().project.title.as_deref(), Some("second"));

        // Saving the same project again must not turn the backup into a copy of it.
        project_titled("second").save(&path).unwrap();
        assert_eq!(std::fs::read(backup_path(&path)).unwrap(), first);
        assert_eq!(files_in(&folder), ["song.lvld", "song.lvld.bak"]);
        std::fs::remove_dir_all(folder).ok();
    }

    #[test]
    fn a_save_that_fails_midway_leaves_the_project_unchanged_and_no_new_file() {
        let folder = empty_folder();
        let path = folder.join("song.lvld");
        project_titled("first").save(&path).unwrap();
        project_titled("second").save(&path).unwrap();
        let (saved, backup) = (std::fs::read(&path).unwrap(), std::fs::read(backup_path(&path)).unwrap());

        let json = serde_json::to_string_pretty(&project_titled("third")).unwrap();
        let disk_fills_up = |file: &mut File, contents: &[u8]| {
            file.write_all(&contents[..contents.len() / 2])?;
            Err(std::io::Error::other("No space left on device"))
        };
        let error = replace_project_file(&path, json.as_bytes(), disk_fills_up).unwrap_err().to_string();

        assert!(error.contains("song.lvld") && error.contains("No space left on device"), "{error}");
        assert_eq!(std::fs::read(&path).unwrap(), saved);
        assert_eq!(std::fs::read(backup_path(&path)).unwrap(), backup);
        assert_eq!(files_in(&folder), ["song.lvld", "song.lvld.bak"]);
        std::fs::remove_dir_all(folder).ok();
    }

    #[cfg(unix)]
    #[test]
    fn a_save_into_a_read_only_folder_fails_and_leaves_the_project_unchanged() {
        use std::os::unix::fs::PermissionsExt;
        let folder = empty_folder();
        let path = folder.join("song.lvld");
        project_titled("first").save(&path).unwrap();
        let saved = std::fs::read(&path).unwrap();
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o555)).unwrap();

        let result = project_titled("second").save(&path);

        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o755)).unwrap();
        let error = result.unwrap_err().to_string();
        assert!(error.contains("could not create a new file"), "{error}");
        assert_eq!(std::fs::read(&path).unwrap(), saved);
        assert_eq!(files_in(&folder), ["song.lvld"]);
        std::fs::remove_dir_all(folder).ok();
    }

    #[test]
    fn a_damaged_project_never_replaces_the_backup() {
        let folder = empty_folder();
        let path = folder.join("song.lvld");
        project_titled("first").save(&path).unwrap();
        project_titled("second").save(&path).unwrap();
        let backup = std::fs::read(backup_path(&path)).unwrap();
        std::fs::write(&path, b"{\"version\": 2, \"project\": {\"sche").unwrap();

        project_titled("third").save(&path).unwrap();

        assert_eq!(std::fs::read(backup_path(&path)).unwrap(), backup);
        assert_eq!(ProjectFile::load(&path).unwrap().project.title.as_deref(), Some("third"));
        std::fs::remove_dir_all(folder).ok();
    }

    #[test]
    fn a_saved_project_loads_back_equal() {
        let folder = empty_folder();
        let path = folder.join("song.lvld");
        let project = ProjectFile::new(default_session());
        project.save(&path).unwrap();
        let loaded = ProjectFile::load(&path).unwrap();
        assert_eq!(serde_json::to_value(&loaded).unwrap(), serde_json::to_value(&project).unwrap());
        std::fs::remove_dir_all(folder).ok();
    }

    #[cfg(unix)]
    #[test]
    fn saving_through_a_link_replaces_the_file_it_points_to() {
        let folder = empty_folder();
        let real = folder.join("real.lvld");
        let link = folder.join("link.lvld");
        project_titled("first").save(&real).unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();

        project_titled("second").save(&link).unwrap();

        assert!(std::fs::symlink_metadata(&link).unwrap().file_type().is_symlink());
        assert_eq!(ProjectFile::load(&real).unwrap().project.title.as_deref(), Some("second"));
        assert_eq!(files_in(&folder), ["link.lvld", "real.lvld", "real.lvld.bak"]);
        std::fs::remove_dir_all(folder).ok();
    }

    #[test]
    fn blank_session_is_quiet_and_ready_for_the_users_first_track() {
        let session = blank_session();

        assert!(session.tracks.is_empty());
        assert_eq!(session.bpm, 120.0);
        assert_eq!(session.time_signature, (4, 4));
        assert_eq!(session.master_volume, 1.0);
        assert!(session.title.is_none());
        assert!(session.master_effects.is_empty());
        assert!(session.buses.is_empty());
        assert!(session.preserved.regions.is_empty());
    }

    #[test]
    fn first_instrument_loop_survives_every_persistent_boundary_and_renders() {
        use crate::session::LoopRegion;

        // Mirrors the GUI's primary blank-project path: one default instrument,
        // one editable bar, four drawn notes, and the starter bar looping.
        let mut session = blank_session();
        let notes = vec![
            note(60, 0.0, 0.5, 0.8),
            note(64, 1.0, 0.5, 0.8),
            note(67, 2.0, 0.5, 0.8),
            note(72, 3.0, 0.5, 0.8),
        ];
        let mut track = base_track(
            1,
            "track 1",
            "sine(@pitch) -> adsr(0.01, 0.1, 0.7, 0.2)",
        );
        track.clips = vec![clip(1, 0.0, 1.0, false, notes.clone())];
        session.tracks.push(track);
        session.loop_region = Some(LoopRegion {
            start_beats: 0.0,
            end_beats: 4.0,
            enabled: true,
        });

        let path = unique_path();
        ProjectFile::new(session).save(&path).expect("save first loop");
        let reopened = ProjectFile::load(&path).expect("reopen first loop");
        std::fs::remove_file(&path).ok();

        assert_eq!(reopened.project.project_song_session(1).unwrap().tracks.len(), 1);
        assert_eq!(reopened.project.project_song_session(1).unwrap().tracks[0].clips[0].notes, notes);
        assert_eq!(
            reopened.project.project_song_session(1).unwrap().loop_region,
            Some(LoopRegion {
                start_beats: 0.0,
                end_beats: 4.0,
                enabled: true,
            })
        );

        let source = reopened.project.project_song_session(1).unwrap().to_lace().expect("emit reopened loop");
        let reimported = crate::lace_import::import_lace_source(&source, None)
            .expect("re-import emitted loop");
        assert_eq!(reimported.tracks[0].clips[0].notes, notes);

        let samples = lovelace::render_to_samples(
            &source,
            &lovelace::RenderConfig {
                sample_rate: 44_100.0,
                duration_seconds: 2.0,
                channels: 2,
                rng_seed: Some(lovelace::DEFAULT_RNG_SEED),
            },
        )
        .expect("render first loop");
        let peak = samples.iter().fold(0.0f32, |max, sample| max.max(sample.abs()));
        assert!(peak > 0.01, "first loop should be audible, peak={peak}");
    }

    #[test]
    fn round_trip_default_session() {
        let session = default_session();
        let original = ProjectFile::new(session);
        let path = unique_path();

        original.save(&path).unwrap();
        let loaded = ProjectFile::load(&path).unwrap();
        std::fs::remove_file(&path).ok();

        assert_eq!(loaded.version, PROJECT_VERSION);
        assert_eq!(loaded.project.project_song_session(1).unwrap().bpm, original.project.project_song_session(1).unwrap().bpm);
        assert_eq!(
            loaded.project.project_song_session(1).unwrap().tracks.len(),
            original.project.project_song_session(1).unwrap().tracks.len()
        );
        let lo = &loaded.project.project_song_session(1).unwrap().tracks[0].clips[0].notes;
        let or = &original.project.project_song_session(1).unwrap().tracks[0].clips[0].notes;
        assert_eq!(lo.len(), or.len());
        for (a, b) in lo.iter().zip(or.iter()) {
            assert_eq!(a.pitch, b.pitch);
            assert!((a.start_beats - b.start_beats).abs() < 1e-9);
            assert!((a.length_beats - b.length_beats).abs() < 1e-9);
        }
    }

    #[test]
    fn default_session_emits_and_renders_below_full_scale() {
        // The bundled demo must emit a valid `.lace` program that the runtime
        // renders without error and whose peak stays under 0 dBFS (no clipping).
        let session = default_session();
        let lace = session.to_lace().expect("default session emits valid .lace");
        assert!(lace.contains("play("), "emitted program must end in a play(...)");

        // Render the first ~6 seconds and check the peak. (A full 16-bar render
        // is unnecessary to prove non-clipping; the loudest material — the drop —
        // is exercised well within a longer window, but 6s keeps the test fast
        // while still covering the pad/arp/kick/bass build-up.)
        let config = lovelace::RenderConfig {
            sample_rate: 44_100.0,
            duration_seconds: 6.0,
            channels: 2,
            rng_seed: Some(lovelace::DEFAULT_RNG_SEED),
        };
        let samples = lovelace::render_to_samples(&lace, &config)
            .expect("default session renders without error");
        assert!(!samples.is_empty(), "render produced no audio");
        let peak = samples.iter().fold(0.0f32, |m, &s| m.max(s.abs()));
        assert!(peak > 0.0, "render is silent");
        assert!(peak < 1.0, "default song clips (peak {peak} >= full scale)");
    }

    #[test]
    fn default_song_duck_pumps_the_pad_audibly() {
        // Sprint 584d: the real `duck { kick_bus → pad_bus }` must AUDIBLY pump.
        // Prove it by rendering the song with the duck and again with the duck
        // removed (buses intact), then comparing the signal energy in a short
        // window right after each kick downbeat once the kick has entered
        // (bar 2 = beat 8). The kick is identical in both renders, so a lower
        // with-duck energy in those windows can only come from the pad ducking.
        let cfg = lovelace::RenderConfig {
            sample_rate: 44_100.0,
            duration_seconds: 6.0,
            channels: 2,
            rng_seed: Some(lovelace::DEFAULT_RNG_SEED),
        };
        let render = |s: &Session| -> Vec<f32> {
            let lace = s.to_lace().expect("emit");
            lovelace::render_to_samples(&lace, &cfg).expect("render")
        };
        let ducked = render(&default_session());
        let mut no_duck_session = default_session();
        no_duck_session.ducks.clear();
        let dry = render(&no_duck_session);

        // Sum |sample| over ~90 ms right after each kick onset (beats 8..=11 →
        // seconds beat/(124/60)). Interleaved stereo → step by channels.
        let sr = cfg.sample_rate as usize;
        let ch = cfg.channels as usize;
        let sec_per_beat = 60.0 / 124.0;
        let window_energy = |buf: &[f32]| -> f64 {
            let mut e = 0.0f64;
            for beat in 8..12 {
                let t0 = beat as f64 * sec_per_beat;
                let start = (t0 * sr as f64) as usize * ch;
                let end = ((t0 + 0.090) * sr as f64) as usize * ch;
                for &x in buf.iter().take(end.min(buf.len())).skip(start.min(buf.len())) {
                    e += x.abs() as f64;
                }
            }
            e
        };
        let ducked_e = window_energy(&ducked);
        let dry_e = window_energy(&dry);
        assert!(
            ducked_e < dry_e * 0.95,
            "duck not audibly pumping: kick-window energy ducked={ducked_e:.1} vs dry={dry_e:.1}",
        );
    }

    #[test]
    fn default_session_lace_reimports_cleanly() {
        // Emit → import round trip: the emitted `.lace` must import back into a
        // usable Session (the path the DAW's "open .lace" uses), so a fresh
        // session is never a dead end.
        let lace = default_session().to_lace().expect("emit");
        let path = std::env::temp_dir().join(format!(
            "lovelace_daw_default_{}_{}.lace",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::write(&path, &lace).unwrap();
        let imported = crate::lace_import::import_lace_file(&path).expect("import emitted default .lace");
        std::fs::remove_file(&path).ok();
        assert!(!imported.tracks.is_empty(), "import produced no tracks");
        // The six voices survive as audible material (some may split into voice
        // lanes on import, so assert a floor, not equality).
        assert!(
            imported.tracks.iter().any(|t| t.clips.iter().any(|c| !c.notes.is_empty())),
            "import produced no notes"
        );
    }

    #[test]
    fn debug_analyze_catches_copper_sunrise_known_bad() {
        // The analyzer MUST catch a genuinely weak mix — essentially mono and
        // quiet/unglued — WITHOUT being told what to look for. It renders the
        // FROZEN known-bad specimen `scripts/fixtures/copper_sunrise.lace`
        // (preserved on purpose — do NOT regenerate it). The companion test
        // below checks that the default song is flag-free. The bass-light flag
        // has its own test in `lovelace::analysis`.
        let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../scripts/fixtures/copper_sunrise.lace");
        let lace = std::fs::read_to_string(&fixture)
            .unwrap_or_else(|e| panic!("read frozen known-bad fixture {fixture:?}: {e}"));
        let cfg = lovelace::RenderConfig {
            sample_rate: 44_100.0,
            duration_seconds: 1.0, // extended to the full scheduled tail
            channels: 2,
            rng_seed: Some(lovelace::DEFAULT_RNG_SEED),
        };
        let samples = lovelace::render_to_samples(&lace, &cfg).expect("render");
        let a = lovelace::analysis::analyze(&samples, 2, 44_100.0, 124.0);

        let has = |code: &str| a.flags.iter().any(|f| f.code == code);
        assert!(has("mono"), "expected mono flag (stereo render); flags: {:?}",
            a.flags.iter().map(|f| &f.code).collect::<Vec<_>>());
        assert!(has("low-loudness"), "expected low-loudness flag; flags: {:?}",
            a.flags.iter().map(|f| &f.code).collect::<Vec<_>>());

        // Sanity-check the headline numbers against the externally measured
        // ground truth (mono-summed), within generous tolerances.
        assert!((a.rms_dbfs - (-20.4)).abs() < 1.5, "RMS {:.1}", a.rms_dbfs);
        assert!((a.side_mid_db.unwrap() - (-27.4)).abs() < 2.0, "side/mid {:?}", a.side_mid_db);
        assert!(a.stereo, "render must be stereo for width analysis");
    }

    #[test]
    fn new_default_song_is_flag_free_and_full_bodied() {
        // Sprint 586: the re-sculpted "Copper Sunrise" must raise NONE of the
        // analyzer's verdict flags, and hit the loudness/crest/peak/width targets
        // in the sprint doc's "Done when". This is the inverse of the known-bad
        // acceptance test above — it pins that the fix stayed fixed.
        let lace = default_session().to_lace().expect("emit");
        let cfg = lovelace::RenderConfig {
            sample_rate: 44_100.0,
            duration_seconds: 1.0, // extended to the full scheduled tail
            channels: 2,
            rng_seed: Some(lovelace::DEFAULT_RNG_SEED),
        };
        let samples = lovelace::render_to_samples(&lace, &cfg).expect("render");
        let a = lovelace::analysis::analyze(&samples, 2, 44_100.0, 124.0);

        assert!(
            a.flags.is_empty(),
            "new default song must raise no flags; got: {:?}",
            a.flags.iter().map(|f| &f.code).collect::<Vec<_>>()
        );
        // Loudness/glue targets.
        assert!(a.rms_dbfs >= -13.0, "RMS too quiet: {:.1} dBFS (want >= -13)", a.rms_dbfs);
        assert!(a.crest_db <= 11.0, "crest too high: {:.1} dB (want <= 11)", a.crest_db);
        assert!(a.peak_dbfs <= -1.0, "peak too hot: {:.1} dBFS (want <= -1)", a.peak_dbfs);
        // Width target: side/mid better (less negative) than -12 dB.
        let sm = a.side_mid_db.expect("stereo render has side/mid");
        assert!(sm > -12.0, "not wide enough: side/mid {:.1} dB (want > -12)", sm);
    }

    /// Not a real test — writes the emitted `.lace` to a scratch path when
    /// `LACE_EMIT_OUT` is set, so the composition can be rendered/auditioned.
    #[test]
    fn dump_default_lace() {
        if let Ok(out) = std::env::var("LACE_EMIT_OUT") {
            let lace = default_session().to_lace().unwrap();
            std::fs::write(out, lace).unwrap();
        }
    }

    /// Not a real test — renders the default song to a WAV at `WAV_EMIT_OUT`
    /// when set, so the composition can be auditioned (sprint 593 fresh WAV).
    #[test]
    fn dump_default_wav() {
        if let Ok(out) = std::env::var("WAV_EMIT_OUT") {
            let lace = default_session().to_lace().unwrap();
            let cfg = lovelace::RenderConfig {
                sample_rate: 44_100.0,
                duration_seconds: 1.0, // extended to the full scheduled tail
                channels: 2,
                rng_seed: Some(lovelace::DEFAULT_RNG_SEED),
            };
            let samples = lovelace::render_to_samples(&lace, &cfg).expect("render");
            lovelace::write_wav(&out, &samples, 44_100, 2).expect("write wav");
        }
    }

    #[test]
    fn master_volume_round_trips() {
        let mut session = default_session();
        session.master_volume = 0.6;
        let path = unique_path();
        ProjectFile::new(session).save(&path).unwrap();
        let loaded = ProjectFile::load(&path).unwrap();
        std::fs::remove_file(&path).ok();
        assert!((loaded.project.project_song_session(1).unwrap().master_volume - 0.6).abs() < 1e-9);
    }

    #[test]
    fn old_project_without_master_volume_defaults_to_unity() {
        let path = unique_path();
        // A v1 project that predates the master_volume field.
        let raw = serde_json::json!({
            "version": 1,
            "session": {
                "bpm": 128.0,
                "time_signature": [4, 4],
                "tracks": [],
            },
        });
        std::fs::write(&path, serde_json::to_string(&raw).unwrap()).unwrap();
        let loaded = ProjectFile::load(&path).unwrap();
        std::fs::remove_file(&path).ok();
        assert_eq!(loaded.project.project_song_session(1).unwrap().master_volume, 1.0);
    }

    #[test]
    fn session_loop_region_round_trips_and_defaults_none() {
        use crate::session::LoopRegion;
        let mut session = default_session();
        session.loop_region = Some(LoopRegion {
            start_beats: 4.0,
            end_beats: 16.0,
            enabled: true,
        });
        let path = unique_path();
        ProjectFile::new(session).save(&path).unwrap();
        let loaded = ProjectFile::load(&path).unwrap();
        std::fs::remove_file(&path).ok();
        let lr = loaded.project.project_song_session(1).unwrap().loop_region.expect("region must persist");
        assert!((lr.start_beats - 4.0).abs() < 1e-9);
        assert!((lr.end_beats - 16.0).abs() < 1e-9);
        assert!(lr.enabled);

        // A disabled-but-set region also round-trips (you can dim a loop
        // without forgetting it).
        let mut session = default_session();
        session.loop_region = Some(LoopRegion {
            start_beats: 0.0,
            end_beats: 8.0,
            enabled: false,
        });
        let path = unique_path();
        ProjectFile::new(session).save(&path).unwrap();
        let loaded = ProjectFile::load(&path).unwrap();
        std::fs::remove_file(&path).ok();
        let lr = loaded.project.project_song_session(1).unwrap().loop_region.expect("region must persist");
        assert!(!lr.enabled);

        // Older project files that predate the field deserialize cleanly
        // with the loop absent.
        let raw = serde_json::json!({
            "version": 1,
            "session": {
                "bpm": 120.0,
                "time_signature": [4, 4],
                "tracks": [],
            },
        });
        let path = unique_path();
        std::fs::write(&path, serde_json::to_string(&raw).unwrap()).unwrap();
        let loaded = ProjectFile::load(&path).unwrap();
        std::fs::remove_file(&path).ok();
        assert!(loaded.project.project_song_session(1).unwrap().loop_region.is_none());
    }

    #[test]
    fn track_drum_view_round_trips_and_defaults_false() {
        // 1) Setting it persists.
        let mut session = default_session();
        session.tracks[0].drum_view = true;
        let path = unique_path();
        ProjectFile::new(session).save(&path).unwrap();
        let loaded = ProjectFile::load(&path).unwrap();
        std::fs::remove_file(&path).ok();
        assert!(loaded.project.project_song_session(1).unwrap().tracks[0].drum_view);

        // 2) A project file from before this field existed (no `drum_view`
        //    key on the track) loads with `false` thanks to `#[serde(default)]`.
        let raw = serde_json::json!({
            "version": 1,
            "session": {
                "bpm": 120.0,
                "time_signature": [4, 4],
                "tracks": [{
                    "id": 1,
                    "name": "old",
                    "instrument": "sine(@pitch)",
                    "clips": [],
                }],
            },
        });
        let path = unique_path();
        std::fs::write(&path, serde_json::to_string(&raw).unwrap()).unwrap();
        let loaded = ProjectFile::load(&path).unwrap();
        std::fs::remove_file(&path).ok();
        assert!(!loaded.project.project_song_session(1).unwrap().tracks[0].drum_view);
    }

    #[test]
    fn track_macros_round_trip_and_default_empty() {
        use crate::session::{Macro, MacroMapping};
        // 1) A track with macros (mixed effect + synth mappings) persists
        //    names, positions and mappings across save/load.
        let mut session = default_session();
        session.tracks[0].macros = vec![Macro {
            name: "Brightness".into(),
            value: 0.75,
            cc: Some(74),
            mappings: vec![
                MacroMapping {
                    kind: "effect".into(),
                    effect: Some(0),
                    param: Some(1),
                    synth_param: None,
                    min: 200.0,
                    max: 8000.0,
                },
                MacroMapping {
                    kind: "synth".into(),
                    effect: None,
                    param: None,
                    synth_param: Some("cutoff".into()),
                    min: 400.0,
                    max: 12000.0,
                },
            ],
        }];
        let path = unique_path();
        ProjectFile::new(session).save(&path).unwrap();
        let loaded = ProjectFile::load(&path).unwrap();
        std::fs::remove_file(&path).ok();
        let macros = &loaded.project.project_song_session(1).unwrap().tracks[0].macros;
        assert_eq!(macros.len(), 1);
        assert_eq!(macros[0].name, "Brightness");
        assert!((macros[0].value - 0.75).abs() < 1e-9);
        assert_eq!(macros[0].mappings.len(), 2);
        assert_eq!(macros[0].mappings[0].kind, "effect");
        assert_eq!(macros[0].mappings[0].effect, Some(0));
        assert_eq!(macros[0].mappings[1].synth_param.as_deref(), Some("cutoff"));
        assert!((macros[0].mappings[1].max - 12000.0).abs() < 1e-9);
        // sprint 579: the MIDI CC learn binding persists across save/load.
        assert_eq!(macros[0].cc, Some(74));

        // 2) `synthParam` is the camelCase JSON key the frontend writes.
        let json = serde_json::to_string(&ProjectFile::new({
            let mut s = default_session();
            s.tracks[0].macros = vec![Macro {
                name: "M".into(),
                value: 0.0,
                cc: None,
                mappings: vec![MacroMapping {
                    kind: "synth".into(),
                    synth_param: Some("morph".into()),
                    min: 0.0,
                    max: 1.0,
                    ..Default::default()
                }],
            }];
            s
        }))
        .unwrap();
        assert!(json.contains("\"synthParam\""));

        // 3) A project file predating the field loads with no macros.
        let raw = serde_json::json!({
            "version": 1,
            "session": {
                "bpm": 120.0,
                "time_signature": [4, 4],
                "tracks": [{
                    "id": 1,
                    "name": "old",
                    "instrument": "sine(@pitch)",
                    "clips": [],
                }],
            },
        });
        let path = unique_path();
        std::fs::write(&path, serde_json::to_string(&raw).unwrap()).unwrap();
        let loaded = ProjectFile::load(&path).unwrap();
        std::fs::remove_file(&path).ok();
        assert!(loaded.project.project_song_session(1).unwrap().tracks[0].macros.is_empty());
    }

    #[test]
    fn rejects_future_version() {
        let path = unique_path();
        let raw = serde_json::json!({
            "version": 999,
            "session": default_session(),
        });
        std::fs::write(&path, serde_json::to_string(&raw).unwrap()).unwrap();
        let err = ProjectFile::load(&path).err();
        std::fs::remove_file(&path).ok();
        match err {
            Some(ProjectError::UnsupportedVersion(999)) => {}
            other => panic!("expected UnsupportedVersion(999), got {:?}", other),
        }
    }

    #[test]
    fn json_is_human_readable() {
        let project = ProjectFile::new(default_session());
        let json = serde_json::to_string_pretty(&project).unwrap();
        assert!(json.contains("\"version\": 2"));
        assert!(json.contains("\"bpm\": 124"));
        assert!(json.contains("\"tracks\""));
        assert!(json.contains("\"pitch\": 60"));
    }
}
