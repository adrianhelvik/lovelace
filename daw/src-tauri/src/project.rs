use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};

use crate::session::{AutoPoint, Clip, Duck, EffectSpec, Note, Session, Track};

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
pub(crate) fn note(pitch: u8, start_beats: f64, length_beats: f64, velocity: f32) -> Note {
    Note { pitch, start_beats, length_beats, velocity, ..Default::default() }
}

/// One looped/placed clip carrying `notes`, positioned at `start_bars` for
/// `length_bars`. `looped` tiles the content to fill the span.
pub(crate) fn clip(id: u32, start_bars: f64, length_bars: f64, looped: bool, notes: Vec<Note>) -> Clip {
    Clip { id, start_bars, length_bars, loop_clip: looped, notes, ..Default::default() }
}

/// Base track with sensible defaults — the composition only overrides what it
/// cares about (instrument, effects, volume, pan, colour, automation, clips).
pub(crate) fn base_track(id: u32, name: &str, instrument: &str) -> Track {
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

pub(crate) fn fx(kind: &str, params: &[f64]) -> EffectSpec {
    EffectSpec { kind: kind.into(), params: params.to_vec(), ..Default::default() }
}

/// The bundled demo song "Copper Sunrise": 16 bars of melodic house in F minor
/// at 124 BPM, over the chords Fm, D♭, A♭ and E♭, one per bar. Each track plays
/// only where it has clips, so the timeline is the arrangement: the pad and the
/// arp open the song, the kick and the hats come in at bar 2, the bass and the
/// sub at bar 4, and the lead plays the hook over the last eight bars.
pub fn default_session() -> Session {
    // A delay that follows the tempo at a note length of `beats`. The first
    // number is the same time in seconds at 124 BPM, for when the following
    // is turned off.
    let delay = |beats: f64, feedback: f64, mix: f64| {
        fx("delay", &[(beats * 60.0 / 124.0 * 10_000.0).round() / 10_000.0, feedback, mix, beats])
    };

    // Pad: three-note chords, one whole note per bar, over a 4-bar loop.
    let pad_notes = vec![
        // Fm (F3 A♭3 C4)
        note(53, 0.0, 4.0, 0.62), note(56, 0.0, 4.0, 0.62), note(60, 0.0, 4.0, 0.62),
        // D♭ (D♭3 F3 A♭3)
        note(49, 4.0, 4.0, 0.62), note(53, 4.0, 4.0, 0.62), note(56, 4.0, 4.0, 0.62),
        // A♭ (A♭3 C4 E♭4)
        note(56, 8.0, 4.0, 0.62), note(60, 8.0, 4.0, 0.62), note(63, 8.0, 4.0, 0.62),
        // E♭ (E♭3 G3 B♭3)
        note(51, 12.0, 4.0, 0.62), note(55, 12.0, 4.0, 0.62), note(58, 12.0, 4.0, 0.62),
    ];

    // Arp: eighth notes up and back through each bar's chord tones.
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

    // Bass: offbeat eighths on each bar's root, in the gaps between the kicks.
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

    // Sub: one whole note per bar, an octave below the bass root.
    let sub_bar = |start: f64, root: u8| -> Vec<Note> { vec![note(root, start, 4.0, 0.95)] };
    let mut sub_notes = Vec::new();
    sub_notes.extend(sub_bar(0.0, 29)); // F1
    sub_notes.extend(sub_bar(4.0, 25)); // D♭1
    sub_notes.extend(sub_bar(8.0, 32)); // A♭1
    sub_notes.extend(sub_bar(12.0, 27)); // E♭1

    // Kick: four on the floor with an accent on the downbeat. A 1-bar loop.
    let kick_notes = vec![
        note(36, 0.0, 0.5, 0.98),
        note(36, 1.0, 0.5, 0.85),
        note(36, 2.0, 0.5, 0.9),
        note(36, 3.0, 0.5, 0.85),
    ];

    // Hats: offbeat eighths. A 1-bar loop.
    let hat_notes = vec![
        note(72, 0.5, 0.25, 0.5),
        note(72, 1.5, 0.25, 0.55),
        note(72, 2.5, 0.25, 0.5),
        note(72, 3.5, 0.25, 0.6),
    ];

    // Lead: an 8-bar hook in two phrases. The second phrase answers the first
    // a register higher and peaks on A♭5. The velocities shape the phrase,
    // and the lead's filter opens on the accented notes.
    let lead_notes = vec![
        // First phrase (bars 0–3).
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
        // Second phrase (bars 4–7): the same chords, a step higher.
        note(75, 16.0, 1.0, 0.88), // E♭5
        note(77, 17.0, 1.0, 0.95), // F5
        note(72, 18.0, 0.5, 0.72), // C5
        note(68, 18.5, 0.5, 0.8),  // A♭4
        note(72, 19.0, 1.0, 0.82), // C5
        note(73, 20.0, 1.5, 0.9),  // D♭5 (dotted quarter)
        note(77, 21.5, 0.5, 0.7),  // F5
        note(80, 22.0, 1.0, 0.98), // A♭5 (the peak)
        note(77, 23.0, 1.0, 0.8),  // F5
        note(75, 24.0, 1.0, 0.92), // E♭5
        note(72, 25.0, 0.5, 0.7),  // C5
        note(75, 25.5, 0.5, 0.82), // E♭5
        note(68, 26.0, 1.0, 0.85), // A♭4
        note(72, 27.0, 1.0, 0.72), // C5
        note(70, 28.0, 2.0, 0.9),  // B♭4 (half)
        note(68, 30.0, 1.0, 0.68), // A♭4
        note(65, 31.0, 1.0, 0.86), // F4, home
    ];

    // Kick: drive 0.5 gives a short, punchy hit. Its body sits at about
    // 52 Hz, close to A♭1, a note of the key. The click at the start of each
    // hit stands about 3 dB above the body. A clipper takes that off, which
    // costs 0.1 dB of loudness and lets the kick sit 3 dB higher in the mix
    // for the same peak. The kick is the loudest part of the song.
    let mut kick = base_track(1, "Kick", "kick(0.5)");
    kick.effects = vec![fx("clip", &[-13.0, 0.3])];
    kick.volume = 1.3;
    kick.color = Some("#e8563f".into());
    kick.clips = vec![clip(10, 2.0, 14.0, true, kick_notes)];

    // Bass: a plucked saw. The envelope falls fast to a low sustain, so each
    // offbeat note is a short pluck. A harder note opens the filter further.
    // On the track, a high-pass leaves the lowest octave to the sub, and a
    // little drive adds harmonics that keep the bass audible on small
    // speakers. Each pluck starts with a spike of a few milliseconds that
    // stands far above the note. The clipper takes 6 dB off those spikes
    // for under 1 dB of loudness, so the bass does not set the peaks of the
    // mix.
    let mut bass = base_track(2, "Bass", "saw(@pitch) -> lpf(300 + @velocity*900, 0.45) -> adsr(0.002, 0.22, 0.25, 0.06)");
    bass.effects = vec![fx("hpf", &[70.0, 0.1]), fx("drive", &[0.25, 1.0]), fx("clip", &[-9.0, 0.3])];
    bass.volume = 0.82;
    bass.color = Some("#d99a3a".into());
    bass.clips = vec![clip(20, 4.0, 12.0, true, bass_notes)];

    // Sub: a clean sine in the centre that holds each bar's root. A held
    // sine carries a lot of energy, so its fader sits low. The kick ducks it
    // (see `ducks` below), so the kick and the sub never peak together.
    let mut sub = base_track(8, "Sub", "sine(@pitch) -> adsr(0.01, 0.1, 1.0, 0.08)");
    sub.volume = 0.17;
    sub.color = Some("#8a5a2a".into());
    sub.clips = vec![clip(80, 4.0, 12.0, true, sub_notes)];

    // Pad: a spread supersaw. Its detuned voices sit at different places
    // between left and right, which makes the pad wide. The slow attack
    // swells into each chord, and the long release lets one chord melt into
    // the next. On the track, a high-pass leaves the low end to the kick and
    // the bass, a wide 3 dB dip at 350 Hz keeps the chords from crowding
    // the low mids, a low-pass keeps the saws warm, a chorus adds movement
    // and a reverb of about 2 s gives the pad space. At the end of the
    // chain the pad is made 30 % wider, since it is the part that fills the
    // sides while the kick, the bass and the sub hold the centre. The kick
    // ducks the whole track, reverb included, so the pad pumps in time.
    //
    // Over the first four bars the low-pass opens from 600 Hz to 2 kHz and
    // the fader rises from 0.55 to 0.875. The intro starts dark and quiet
    // and grows into the drop.
    let mut pad = base_track(3, "Pad", "supersaw(@pitch, 7, 18, 0.8) -> adsr(0.45, 0.8, 0.85, 1.4)");
    let mut pad_filter = fx("lpf", &[2000.0, 0.2]);
    pad_filter.param_automation.insert(0, vec![
        AutoPoint { beat: 0.0, value: 600.0, curve: Default::default() },
        AutoPoint { beat: 16.0, value: 2000.0, curve: Default::default() },
    ]);
    pad.effects = vec![
        fx("hpf", &[210.0, 0.1]),
        fx("eq_peak", &[350.0, -3.0, 0.8]),
        pad_filter,
        fx("chorus", &[0.6, 3.0, 0.3]),
        fx("reverb", &[0.62, 0.45, 0.3]),
        fx("width", &[1.3]),
    ];
    pad.volume = 0.875;
    pad.automation.insert("volume".into(), vec![
        AutoPoint { beat: 0.0, value: 0.55, curve: Default::default() },
        AutoPoint { beat: 16.0, value: 0.875, curve: Default::default() },
    ]);
    pad.color = Some("#6a8cc7".into());
    pad.clips = vec![clip(30, 0.0, 16.0, true, pad_notes)];

    // Lead: a saw with a medium envelope. A harder note opens the filter
    // further, so the accents are brighter. A light chorus widens it, and a
    // dotted-eighth delay and a short reverb carry it between the notes.
    let mut lead = base_track(4, "Lead", "saw(@pitch) -> lpf(2400 + @velocity*4200, 0.3) -> adsr(0.01, 0.35, 0.7, 0.25)");
    lead.effects = vec![fx("chorus", &[0.5, 2.5, 0.25]), delay(0.75, 0.3, 0.22), fx("reverb", &[0.5, 0.4, 0.25])];
    lead.volume = 0.85;
    lead.pan = -0.1;
    lead.color = Some("#c77dbb".into());
    lead.clips = vec![clip(40, 8.0, 8.0, false, lead_notes)];

    // Arp: a short square pluck whose filter closes as the note decays. A
    // high-pass keeps it out of the pad's body, a clipper takes 3 dB off
    // the spike at the start of each pluck, and a dotted-sixteenth delay
    // fills the gaps between the notes.
    let mut arp = base_track(5, "Arp", "square(@pitch) -> lpf_env(1200, 4500, 0.3) -> adsr(0.002, 0.2, 0.0, 0.1)");
    arp.effects = vec![
        fx("hpf", &[400.0, 0.1]),
        fx("clip", &[-12.0, 0.3]),
        delay(0.375, 0.3, 0.22),
        fx("reverb", &[0.5, 0.4, 0.3]),
    ];
    arp.volume = 1.45;
    arp.pan = 0.3;
    arp.color = Some("#5fb98e".into());
    arp.clips = vec![clip(50, 0.0, 16.0, true, arp_notes)];

    // Hats: a short, bright offbeat hat, a little swung and panned left. A
    // low-pass at 14 kHz takes off the top octave, where the hat's noise
    // makes peaks between the samples.
    let mut hats = base_track(6, "Hats", "hat(0.08)");
    hats.effects = vec![fx("lpf", &[14000.0, 0.1])];
    hats.volume = 1.9;
    hats.pan = -0.25;
    hats.swing = Some(0.12);
    hats.color = Some("#9aa0a6".into());
    hats.clips = vec![clip(60, 2.0, 14.0, true, hat_notes)];

    // The kick ducks the pad and the sub, the way a sidechain compressor
    // does on a house record. Both dip by about 6 dB at each hit, the depth
    // at which a duck is heard as pumping. The pad comes back within the
    // beat, in 100 ms. A longer release keeps the wide pad down for longer
    // and takes the mix over its crest factor check and under the width
    // the demo must reach. The sub comes back faster, so the kick has the
    // low end to itself at each hit and the sub fills the gap after it.
    // These are the ducks the track menu creates, between two tracks with
    // no bus.
    let duck = |target: u32, amount_db: f64, attack_ms: f64, release_ms: f64| Duck {
        trigger: "t_1".into(), trigger_pad: None,
        target: format!("t_{target}"),
        amount_db,
        attack_ms: Some(attack_ms),
        release_ms: Some(release_ms),
        source: None,
        modified: true,
    };

    Session {
        bpm: 124.0,
        time_signature: (4, 4),
        master_volume: 1.0,
        master_pan: 0.0,
        swing: 0.0,
        markers: vec![],
        title: Some("Copper Sunrise".into()),
        author: None,
        notes: None,
        metronome_volume: 0.5,
        // Gain, then a true-peak limiter. The mix reaches the master at
        // about -21 LUFS with its peaks near -6.5 dBFS. The gain brings the
        // song to about -14 LUFS, the level streaming services play at. The
        // limiter holds the true peak at -1 dBTP and takes off under 2 dB,
        // only on the highest peaks. The dynamics are set in the mix, so
        // the master chain has no compressor.
        master_effects: vec![fx("gain", &[7.2]), fx("limit", &[-1.0, 0.1])],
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
        buses: Vec::new(),
        master_mix: Vec::new(),
        ducks: vec![duck(3, -6.5, 4.0, 100.0), duck(8, -8.0, 2.0, 80.0)],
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

        // Render the whole song the way the app plays it and check the peak.
        let samples = render_whole(&session);
        assert!(!samples.is_empty(), "render produced no audio");
        let peak = samples.iter().fold(0.0f32, |m, &s| m.max(s.abs()));
        assert!(peak > 0.0, "render is silent");
        assert!(peak < 1.0, "default song clips (peak {peak} >= full scale)");
    }

    /// The default song with only the kick and `target`, and no master
    /// effects, so the target's level can be read from the mix.
    fn kick_and(target: u32) -> Session {
        let mut session = default_session();
        session.tracks.retain(|track| track.id == 1 || track.id == target);
        session.ducks.retain(|duck| duck.target == format!("t_{target}"));
        session.master_effects.clear();
        session
    }

    /// Renders `session` the way the app plays it (`mixdown::render_mix`),
    /// from its start to the end of its tail.
    fn render_whole(session: &Session) -> Vec<f32> {
        crate::mixdown::render_mix(session, &crate::plugins::plugins_dir(), None).expect("render")
    }

    /// What `target` adds to the mix: the render with it, less the render
    /// with its fader at zero. The kick is the same in both.
    fn target_alone(session: &Session, target: u32) -> Vec<f32> {
        let mut silent = session.clone();
        let track = silent.tracks.iter_mut().find(|track| track.id == target).unwrap();
        track.volume = 0.0;
        track.automation.clear();
        let (with, without) = (render_whole(session), render_whole(&silent));
        with.iter().zip(&without).map(|(a, b)| a - b).collect()
    }

    /// RMS in dB of interleaved stereo `samples` over each beat's window from
    /// `from_ms` to `to_ms` after the beat, for the beats `beats`, averaged
    /// as power.
    fn level_after_beats(samples: &[f32], beats: std::ops::Range<u32>, from_ms: f64, to_ms: f64) -> f64 {
        let seconds_per_beat = 60.0 / 124.0;
        let mut sum = 0.0f64;
        let mut count = 0usize;
        for beat in beats {
            let start = ((beat as f64 * seconds_per_beat + from_ms / 1000.0) * 44_100.0) as usize * 2;
            let end = ((beat as f64 * seconds_per_beat + to_ms / 1000.0) * 44_100.0) as usize * 2;
            for &x in &samples[start..end.min(samples.len())] {
                sum += (x as f64).powi(2);
                count += 1;
            }
        }
        10.0 * (sum / count.max(1) as f64).log10()
    }

    #[test]
    fn default_song_duck_pumps_the_pad_audibly() {
        // The duck goes straight from the Kick track to the Pad track, as the
        // track menu makes it, with no bus between them.
        let session = kick_and(3);
        assert!(session.buses.is_empty());
        assert_eq!((session.ducks[0].trigger.as_str(), session.ducks[0].target.as_str()), ("t_1", "t_3"));

        let ducked = target_alone(&session, 3);
        let mut no_duck = session.clone();
        no_duck.ducks.clear();
        let steady = target_alone(&no_duck, 3);

        // Bars 4 to 7, after the pad's fader has finished rising. The kick
        // plays on every beat.
        let (hit, before_next) = ((20.0, 80.0), (400.0, 470.0));
        let dip = |pad: &[f32]| {
            level_after_beats(pad, 16..32, before_next.0, before_next.1)
                - level_after_beats(pad, 16..32, hit.0, hit.1)
        };
        assert!(dip(&steady).abs() < 1.0, "without the duck the pad holds steady: {:.1} dB", dip(&steady));
        assert!(dip(&ducked) > 5.0, "the pad dips by {:.1} dB after each kick, want more than 5 dB", dip(&ducked));
        let recovered = level_after_beats(&ducked, 16..32, before_next.0, before_next.1)
            - level_after_beats(&steady, 16..32, before_next.0, before_next.1);
        assert!(recovered > -2.0, "the pad is back within 2 dB before the next kick: {recovered:.1} dB");
    }

    #[test]
    fn default_song_sub_makes_room_for_each_kick() {
        let session = kick_and(8);
        let ducked = target_alone(&session, 8);
        let mut no_duck = session.clone();
        no_duck.ducks.clear();
        let steady = target_alone(&no_duck, 8);
        // Bars 4 to 15, where the sub holds a note under every kick. The
        // kick's body sounds for its first 60 ms or so.
        let body = |sub: &[f32]| level_after_beats(sub, 16..64, 20.0, 60.0);
        let before_next = |sub: &[f32]| level_after_beats(sub, 16..64, 400.0, 470.0);
        let dip = before_next(&ducked) - body(&ducked);
        assert!(dip > 6.0, "the sub dips by {dip:.1} dB under the kick's body, want more than 6 dB");
        let recovered = before_next(&ducked) - before_next(&steady);
        assert!(recovered > -1.0, "the sub is back within 1 dB before the next kick: {recovered:.1} dB");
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

    /// The analysis report of `session`, rendered the way the app plays it.
    fn report_of(session: &Session) -> lovelace::analysis::Report {
        let mut session = session.clone();
        crate::apply_plugin_imports(&mut session);
        crate::analysis::analyze(&session, &crate::plugins::plugins_dir(), &crate::analysis::Request::default()).expect("analysis")
    }

    #[test]
    fn the_analysis_catches_copper_sunrise_known_bad() {
        // The analyzer must catch a weak mix without being told what to look
        // for. `scripts/fixtures/copper_sunrise.lace` is a frozen copy of an
        // early demo that is quiet and narrow. Do not regenerate it. It is a
        // .lace program, so it is rendered by the engine, as `lovelace
        // analyze` renders a .lace file.
        let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../scripts/fixtures/copper_sunrise.lace");
        let lace = std::fs::read_to_string(&fixture)
            .unwrap_or_else(|e| panic!("read frozen known-bad fixture {fixture:?}: {e}"));
        let cfg = lovelace::RenderConfig {
            sample_rate: 44_100.0,
            duration_seconds: 1.0, // the render extends to the full scheduled tail
            channels: 2,
            rng_seed: Some(lovelace::DEFAULT_RNG_SEED),
        };
        let samples = lovelace::render_to_samples(&lace, &cfg).expect("render");
        let audio = lovelace::analysis::Audio::new(&samples, 2, 44_100);
        let report = lovelace::analysis::analyze(&lovelace::analysis::Input::mix(audio), &lovelace::analysis::Options::default());

        let stereo = report.stereo.as_ref().expect("the render must be stereo for the width analysis");
        let loudness = report.findings.iter().find(|f| f.id == "loudness-target").expect("a loudness finding");
        assert_eq!(loudness.level, lovelace::analysis::Level::Check, "a quiet master is a check: {loudness:?}");
        assert!(loudness.measured["integrated_lufs"] < -16.0, "{loudness:?}");
        // Its spread supersaw pad keeps some width, so it is not mono. It is
        // still narrower than the width the demo song must reach.
        let width = stereo.side_to_mid_db.expect("stereo render has side/mid");
        assert!(width < -12.0, "side/mid {width:.1} dB, want narrower than -12 dB");
    }

    #[test]
    fn new_default_song_raises_no_problem_or_check_and_is_full_bodied() {
        let report = report_of(&default_session());
        let raised: Vec<(&str, String)> = report
            .findings
            .iter()
            .filter(|f| f.level != lovelace::analysis::Level::Note)
            .map(|f| (f.id, f.finding.clone()))
            .collect();
        assert!(raised.is_empty(), "the demo must raise no problem or check; got {raised:?}");

        let lufs = report.level.integrated_lufs.expect("the demo is not silent");
        // Within 1 LU of -14 LUFS, the level most streaming services play at.
        assert!((-15.0..=-13.0).contains(&lufs), "integrated loudness {lufs:.2} LUFS, want -15 to -13");
        let true_peak = report.level.true_peak_dbtp.expect("the demo is not silent");
        assert!(true_peak <= -1.0, "true peak {true_peak:.2} dBTP, want at most -1");

        let width = report.stereo.as_ref().and_then(|s| s.side_to_mid_db).expect("stereo render has side/mid");
        assert!(width > -12.0, "side/mid {width:.1} dB, want wider than -12 dB");

        // No range strays far from the tonal target, the slope of released
        // music. The target judges the ranges from 100 Hz to 4 kHz.
        for range in report.tone.target.ranges.iter().filter(|range| range.judged) {
            let deviation = range.deviation_db.expect("every range has energy");
            assert!(deviation.abs() <= 8.0, "{} is {deviation:+.1} dB from the target", range.name);
        }

        // The arrangement builds: pad and arp (bars 0-1), then the kick and
        // hats (2-3), then the bass and sub (4-7), then the lead (8-15). Each
        // stage is louder than the one before, and the drop is clearly louder
        // than the intro.
        let bars = &report.over_time.windows;
        assert_eq!(report.over_time.grid, "bars");
        let bar_rms = |range: std::ops::Range<usize>| {
            let rms: Vec<f64> = bars[range].iter().map(|bar| bar.rms_dbfs.expect("bar is not silent")).collect();
            rms.iter().sum::<f64>() / rms.len() as f64
        };
        let stages = [bar_rms(0..2), bar_rms(2..4), bar_rms(4..8), bar_rms(8..16)];
        for pair in stages.windows(2) {
            assert!(pair[1] > pair[0] + 0.5, "each stage is louder than the one before: {stages:.1?}");
        }
        assert!(stages[3] - stages[0] >= 3.0, "the drop is at least 3 dB above the intro: {stages:.1?}");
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

    /// Not a real test — renders the default song the way the app plays it
    /// to a WAV at `WAV_EMIT_OUT` when set, so it can be auditioned.
    #[test]
    fn dump_default_wav() {
        if let Ok(out) = std::env::var("WAV_EMIT_OUT") {
            let samples = render_whole(&default_session());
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
