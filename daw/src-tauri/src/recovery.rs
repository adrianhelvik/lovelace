//! Crash-recovery snapshots for work that has not reached an explicit save.
//!
//! Two alternating slots keep the previous valid snapshot while the next one
//! is written and synced. A crash during replacement can therefore lose at
//! most the newest debounce window, not the prior recovery point.

use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::io::Write;
use std::path::{Path, PathBuf};
use tauri::AppHandle;

use crate::project_document::ProjectDocument;

const RECOVERY_VERSION: u32 = 2;
const SLOT_A: &str = "recovery-a.json";
const SLOT_B: &str = "recovery-b.json";
const TEMP_FILE: &str = "recovery-write.tmp";
const CLEAR_MARKER: &str = "recovery-cleared";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SourceDraft {
    pub text: String,
    pub baseline: String,
}

/// A microphone take that was still in flight when this Session checkpoint was
/// published. Every path is a short, independently valid WAV segment; together
/// they form a contiguous prefix of the take.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecordingDraft {
    pub segment_paths: Vec<String>,
    pub target_track_id: u32,
    #[serde(default)]
    pub target_song_id: Option<u32>,
    pub sample_rate: u32,
    pub channels: u16,
    pub duration_secs: f64,
    pub start_beat: f64,
    pub latency_hint_ms: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecoveryDraft {
    pub version: u32,
    #[serde(default)]
    pub sequence: u64,
    pub project: ProjectDocument,
    pub active_song_id: u32,
    pub project_path: Option<String>,
    pub source_draft: Option<SourceDraft>,
    #[serde(default)]
    pub recording_draft: Option<RecordingDraft>,
    pub updated_at_ms: u64,
}

fn recovery_dir(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = crate::profile_dir(app)?;
    std::fs::create_dir_all(&dir)
        .map_err(|error| format!("create recovery dir {}: {error}", dir.display()))?;
    Ok(dir)
}

pub(crate) fn recording_checkpoints_dir(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = recovery_dir(app)?.join("recording-checkpoints");
    std::fs::create_dir_all(&dir)
        .map_err(|error| format!("create recording checkpoint dir {}: {error}", dir.display()))?;
    Ok(dir)
}

/// Resolve checkpoint paths supplied by the frontend without allowing this
/// narrow cleanup/recovery surface to read arbitrary files. Segments are always
/// direct children of Lovelace's private checkpoint directory.
pub(crate) fn checked_recording_paths(
    app: &AppHandle,
    paths: &[String],
) -> Result<Vec<PathBuf>, String> {
    let root = recording_checkpoints_dir(app)?
        .canonicalize()
        .map_err(|error| format!("resolve recording checkpoint directory: {error}"))?;
    paths
        .iter()
        .map(|raw| {
            let path = PathBuf::from(raw);
            let canonical = path.canonicalize().map_err(|error| {
                format!("open recording checkpoint {}: {error}", path.display())
            })?;
            if canonical.parent() != Some(root.as_path()) {
                return Err(format!(
                    "recording checkpoint is outside Lovelace recovery storage: {}",
                    path.display()
                ));
            }
            Ok(canonical)
        })
        .collect()
}

pub(crate) fn delete_recording_paths(app: &AppHandle, paths: &[String]) -> Result<(), String> {
    let root = recording_checkpoints_dir(app)?
        .canonicalize()
        .map_err(|error| format!("resolve recording checkpoint directory: {error}"))?;
    for raw in paths {
        let path = PathBuf::from(raw);
        if !path.exists() {
            continue;
        }
        let canonical = path
            .canonicalize()
            .map_err(|error| format!("resolve recording checkpoint {}: {error}", path.display()))?;
        if canonical.parent() != Some(root.as_path()) {
            return Err(format!(
                "refusing to delete a file outside recording recovery: {}",
                path.display()
            ));
        }
        std::fs::remove_file(&canonical)
            .map_err(|error| format!("delete recording checkpoint {}: {error}", path.display()))?;
    }
    Ok(())
}

fn read_slot(path: &Path) -> Option<RecoveryDraft> {
    let raw = std::fs::read_to_string(path).ok()?;
    let mut value: serde_json::Value = serde_json::from_str(&raw).ok()?;
    match value.get("version")?.as_u64()? {
        1 => {
            let session: crate::session::Session = serde_json::from_value(value.get("session")?.clone()).ok()?;
            let project = ProjectDocument::from(session);
            value.as_object_mut()?.remove("session");
            value["version"] = serde_json::json!(RECOVERY_VERSION);
            value["project"] = serde_json::to_value(project).ok()?;
            value["active_song_id"] = serde_json::json!(1);
            if value.get("recording_draft").is_some_and(|recording| recording.is_object()) {
                value["recording_draft"]["target_song_id"] = serde_json::json!(1);
            }
        }
        2 => {}
        _ => return None,
    }
    let draft: RecoveryDraft = serde_json::from_value(value).ok()?;
    validate_draft(&draft).ok()?;
    Some(draft)
}

fn validate_draft(draft: &RecoveryDraft) -> Result<(), String> {
    if draft.version != RECOVERY_VERSION { return Err("unsupported recovery version".into()); }
    draft.project.validate()?;
    if !draft.project.songs.iter().any(|song| song.id == draft.active_song_id) {
        return Err("recovery active song is missing".into());
    }
    if let Some(id) = draft.recording_draft.as_ref().and_then(|recording| recording.target_song_id) {
        if !draft.project.songs.iter().any(|song| song.id == id) { return Err("recording target song is missing".into()); }
    }
    Ok(())
}

fn load_from(dir: &Path) -> Option<RecoveryDraft> {
    // An interrupted explicit discard must not resurrect a slot that had not
    // yet been removed. The next clear/put finishes this tiny tombstone.
    if dir.join(CLEAR_MARKER).exists() {
        return None;
    }
    [SLOT_A, SLOT_B]
        .into_iter()
        .filter_map(|name| read_slot(&dir.join(name)))
        .filter(|draft| recording_audio_is_usable(dir, draft))
        .max_by_key(|draft| (draft.sequence, draft.updated_at_ms))
}

fn recording_audio_is_usable(dir: &Path, draft: &RecoveryDraft) -> bool {
    let Some(recording) = draft.recording_draft.as_ref() else {
        return true;
    };
    if recording.segment_paths.is_empty() {
        return false;
    }
    let checkpoint_dir = match dir.join("recording-checkpoints").canonicalize() {
        Ok(path) => path,
        Err(_) => return false,
    };
    recording.segment_paths.iter().all(|raw| {
        let path = match PathBuf::from(raw).canonicalize() {
            Ok(path) => path,
            Err(_) => return false,
        };
        if path.parent() != Some(checkpoint_dir.as_path()) {
            return false;
        }
        lovelace::audio::sample::SampleData::load_wav(&path).is_ok_and(|sample| {
            sample.sample_rate == recording.sample_rate
                && sample.channels as u16 == recording.channels
                && sample.length_samples > 0
        })
    })
}

fn recording_paths_in_slots(dir: &Path) -> HashSet<PathBuf> {
    if dir.join(CLEAR_MARKER).exists() {
        return HashSet::new();
    }
    [SLOT_A, SLOT_B]
        .into_iter()
        .filter_map(|name| read_slot(&dir.join(name)))
        .filter_map(|draft| draft.recording_draft)
        .flat_map(|recording| recording.segment_paths)
        .map(PathBuf::from)
        .collect()
}

/// Startup is the only safe time to prune unreferenced segment files: no input
/// stream is active, and both valid rotating recovery slots have been read.
/// This cleans a segment published just before a crash but not yet linked from
/// recovery metadata, while retaining both the newest and fallback prefixes.
fn prune_orphan_recording_paths(dir: &Path) -> Result<(), String> {
    let checkpoint_dir = dir.join("recording-checkpoints");
    let entries = match std::fs::read_dir(&checkpoint_dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(format!("scan recording checkpoints: {error}")),
    };
    let keep = recording_paths_in_slots(dir);
    for entry in entries {
        let entry = entry.map_err(|error| format!("scan recording checkpoint: {error}"))?;
        let path = entry.path();
        if entry
            .file_type()
            .map_err(|error| format!("inspect recording checkpoint {}: {error}", path.display()))?
            .is_file()
            && !keep.contains(&path)
        {
            std::fs::remove_file(&path).map_err(|error| {
                format!("prune recording checkpoint {}: {error}", path.display())
            })?;
        }
    }
    Ok(())
}

fn save_to(dir: &Path, mut draft: RecoveryDraft) -> Result<(), String> {
    std::fs::create_dir_all(dir)
        .map_err(|error| format!("create recovery dir {}: {error}", dir.display()))?;
    validate_draft(&draft)?;

    let current_slot = [SLOT_A, SLOT_B]
        .into_iter()
        .filter_map(|name| read_slot(&dir.join(name)).map(|draft| (name, draft.sequence)))
        .max_by_key(|(_, sequence)| *sequence);
    draft.sequence = current_slot
        .as_ref()
        .map_or(1, |(_, sequence)| sequence.saturating_add(1));
    let target = dir.join(
        if current_slot
            .as_ref()
            .is_some_and(|(name, _)| *name == SLOT_A)
        {
            SLOT_B
        } else {
            SLOT_A
        },
    );
    let temporary = dir.join(TEMP_FILE);
    let json = serde_json::to_vec_pretty(&draft)
        .map_err(|error| format!("encode recovery snapshot: {error}"))?;

    let mut file = std::fs::File::create(&temporary)
        .map_err(|error| format!("create recovery snapshot {}: {error}", temporary.display()))?;
    file.write_all(&json)
        .map_err(|error| format!("write recovery snapshot {}: {error}", temporary.display()))?;
    file.sync_all()
        .map_err(|error| format!("sync recovery snapshot {}: {error}", temporary.display()))?;
    drop(file);

    // The target is the older slot. Removing it cannot endanger the current
    // valid snapshot in the other slot, including on platforms whose rename
    // cannot replace an existing file.
    match std::fs::remove_file(&target) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => {
            return Err(format!(
                "replace recovery snapshot {}: {error}",
                target.display()
            ));
        }
    }
    std::fs::rename(&temporary, &target)
        .map_err(|error| format!("publish recovery snapshot {}: {error}", target.display()))?;
    #[cfg(unix)]
    std::fs::File::open(dir)
        .and_then(|directory| directory.sync_all())
        .map_err(|error| format!("sync recovery directory {}: {error}", dir.display()))?;
    match std::fs::remove_file(dir.join(CLEAR_MARKER)) {
        Ok(()) => {
            #[cfg(unix)]
            std::fs::File::open(dir)
                .and_then(|directory| directory.sync_all())
                .map_err(|error| {
                    format!(
                        "sync activated recovery directory {}: {error}",
                        dir.display()
                    )
                })?;
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(format!("activate recovery snapshot: {error}")),
    }
    Ok(())
}

fn clear_from(dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dir)
        .map_err(|error| format!("create recovery dir {}: {error}", dir.display()))?;
    let marker = dir.join(CLEAR_MARKER);
    let marker_file = std::fs::File::create(&marker)
        .map_err(|error| format!("create recovery clear marker: {error}"))?;
    marker_file
        .sync_all()
        .map_err(|error| format!("sync recovery clear marker: {error}"))?;
    drop(marker_file);
    #[cfg(unix)]
    std::fs::File::open(dir)
        .and_then(|directory| directory.sync_all())
        .map_err(|error| format!("sync recovery clear intent {}: {error}", dir.display()))?;

    for name in [SLOT_A, SLOT_B, TEMP_FILE] {
        let path = dir.join(name);
        match std::fs::remove_file(&path) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => {
                return Err(format!(
                    "clear recovery snapshot {}: {error}",
                    path.display()
                ));
            }
        }
    }
    #[cfg(unix)]
    std::fs::File::open(dir)
        .and_then(|directory| directory.sync_all())
        .map_err(|error| format!("sync cleared recovery directory {}: {error}", dir.display()))?;
    std::fs::remove_file(&marker)
        .map_err(|error| format!("finish recovery clear {}: {error}", marker.display()))?;
    #[cfg(unix)]
    std::fs::File::open(dir)
        .and_then(|directory| directory.sync_all())
        .map_err(|error| format!("sync finished recovery clear {}: {error}", dir.display()))?;
    Ok(())
}

#[tauri::command]
pub fn recovery_get(app: AppHandle) -> Result<Option<RecoveryDraft>, String> {
    let dir = recovery_dir(&app)?;
    let draft = load_from(&dir);
    prune_orphan_recording_paths(&dir)?;
    Ok(draft)
}

#[tauri::command]
pub fn recovery_put(app: AppHandle, draft: RecoveryDraft) -> Result<(), String> {
    save_to(&recovery_dir(&app)?, draft)
}

#[tauri::command]
pub fn recovery_clear(app: AppHandle) -> Result<(), String> {
    let dir = recovery_dir(&app)?;
    let recording_paths: Vec<String> = recording_paths_in_slots(&dir)
        .into_iter()
        .map(|path| path.to_string_lossy().into_owned())
        .collect();
    clear_from(&dir)?;
    delete_recording_paths(&app, &recording_paths)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::blank_session;

    fn temp_dir(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("lovelace_recovery_{name}_{}", std::process::id()))
    }

    fn draft(updated_at_ms: u64, title: &str) -> RecoveryDraft {
        let mut session = blank_session();
        session.title = Some(title.into());
        RecoveryDraft {
            version: RECOVERY_VERSION,
            sequence: 0,
            project: ProjectDocument::from(session),
            active_song_id: 1,
            project_path: None,
            source_draft: None,
            recording_draft: None,
            updated_at_ms,
        }
    }

    #[test]
    fn legacy_recovery_migrates_and_multisong_recovery_keeps_inactive_music() {
        let dir = temp_dir("multisong");
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).unwrap();
        let legacy = serde_json::json!({ "version": 1, "sequence": 1,
            "session": blank_session(), "project_path": null, "source_draft": null,
            "recording_draft": null, "updated_at_ms": 10 });
        std::fs::write(dir.join(SLOT_A), legacy.to_string()).unwrap();
        let mut recovered = load_from(&dir).unwrap();
        assert_eq!(recovered.version, 2);
        assert_eq!(recovered.active_song_id, 1);
        let mut second = recovered.project.songs[0].clone();
        recovered.project.songs[0].video = Some(crate::project_document::VideoDocument {
            source: "documentsize 640x480\n".into(),
            path: None,
        });
        second.id = 2;
        second.name = "Inactive arrangement".into();
        second.bpm = 93.0;
        recovered.project.songs.push(second);
        recovered.project.next_song_id = 3;
        recovered.active_song_id = 2;
        save_to(&dir, recovered.clone()).unwrap();
        let loaded = load_from(&dir).unwrap();
        assert_eq!(loaded.active_song_id, 2);
        let video = loaded.project.songs[0].video.as_ref().unwrap();
        assert_eq!(video.source, "documentsize 640x480\n");
        assert!(serde_json::to_value(video).unwrap().get("path").is_none());
        assert_eq!(serde_json::to_value(loaded.project).unwrap(), serde_json::to_value(recovered.project).unwrap());
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn alternating_slots_keep_only_the_two_newest_recovery_points() {
        let dir = temp_dir("alternating");
        let _ = std::fs::remove_dir_all(&dir);
        save_to(&dir, draft(10, "one")).unwrap();
        save_to(&dir, draft(20, "two")).unwrap();
        save_to(&dir, draft(30, "three")).unwrap();

        let loaded = load_from(&dir).expect("latest recovery");
        assert_eq!(loaded.updated_at_ms, 30);
        assert_eq!(loaded.project.title.as_deref(), Some("three"));
        let slots = [SLOT_A, SLOT_B]
            .into_iter()
            .filter(|name| dir.join(name).exists())
            .count();
        assert_eq!(slots, 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn corrupt_newest_slot_falls_back_to_the_previous_valid_snapshot() {
        let dir = temp_dir("fallback");
        let _ = std::fs::remove_dir_all(&dir);
        save_to(&dir, draft(10, "safe")).unwrap();
        save_to(&dir, draft(20, "newest")).unwrap();
        let newest = [SLOT_A, SLOT_B]
            .into_iter()
            .find(|name| read_slot(&dir.join(name)).is_some_and(|draft| draft.updated_at_ms == 20))
            .expect("newest slot");
        std::fs::write(dir.join(newest), b"{truncated").unwrap();

        let loaded = load_from(&dir).expect("fallback recovery");
        assert_eq!(loaded.updated_at_ms, 10);
        assert_eq!(loaded.project.title.as_deref(), Some("safe"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn interrupted_temporary_write_does_not_replace_the_valid_snapshot() {
        let dir = temp_dir("interrupted");
        let _ = std::fs::remove_dir_all(&dir);
        save_to(&dir, draft(10, "safe")).unwrap();
        std::fs::write(dir.join(TEMP_FILE), b"partial").unwrap();

        let loaded = load_from(&dir).expect("valid recovery");
        assert_eq!(loaded.project.title.as_deref(), Some("safe"));
        clear_from(&dir).unwrap();
        assert!(load_from(&dir).is_none());
        assert!(!dir.join(TEMP_FILE).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn interrupted_discard_marker_hides_old_slots_until_a_new_edit() {
        let dir = temp_dir("discard_marker");
        let _ = std::fs::remove_dir_all(&dir);
        save_to(&dir, draft(10, "old")).unwrap();
        std::fs::write(dir.join(CLEAR_MARKER), b"").unwrap();

        assert!(load_from(&dir).is_none(), "discarded slot must stay hidden");
        save_to(&dir, draft(20, "new edit")).unwrap();
        let loaded = load_from(&dir).expect("new recovery after discard");
        assert_eq!(loaded.project.title.as_deref(), Some("new edit"));
        assert!(!dir.join(CLEAR_MARKER).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn startup_prunes_only_segments_unreferenced_by_both_valid_slots() {
        let dir = temp_dir("recording_prune");
        let _ = std::fs::remove_dir_all(&dir);
        let checkpoints = dir.join("recording-checkpoints");
        std::fs::create_dir_all(&checkpoints).unwrap();
        let first = checkpoints.join("recording-1-segment-000001.wav");
        let second = checkpoints.join("recording-1-segment-000002.wav");
        let orphan = checkpoints.join("recording-1-segment-000003.wav");
        for path in [&first, &second, &orphan] {
            std::fs::write(path, b"fixture").unwrap();
        }

        let mut previous = draft(10, "previous prefix");
        previous.recording_draft = Some(RecordingDraft {
            segment_paths: vec![first.to_string_lossy().into_owned()],
            target_song_id: Some(1),
            target_track_id: 1,
            sample_rate: 48_000,
            channels: 1,
            duration_secs: 2.0,
            start_beat: 0.0,
            latency_hint_ms: 0.0,
        });
        save_to(&dir, previous).unwrap();
        let mut newest = draft(20, "newest prefix");
        newest.recording_draft = Some(RecordingDraft {
            segment_paths: vec![
                first.to_string_lossy().into_owned(),
                second.to_string_lossy().into_owned(),
            ],
            target_song_id: Some(1),
            target_track_id: 1,
            sample_rate: 48_000,
            channels: 1,
            duration_secs: 4.0,
            start_beat: 0.0,
            latency_hint_ms: 0.0,
        });
        save_to(&dir, newest).unwrap();

        prune_orphan_recording_paths(&dir).unwrap();
        assert!(first.exists(), "fallback slot prefix must remain readable");
        assert!(second.exists(), "newest slot prefix must remain readable");
        assert!(!orphan.exists(), "unpublished crash tail should be pruned");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn corrupt_newest_audio_prefix_falls_back_to_previous_slot() {
        let dir = temp_dir("audio_fallback");
        let _ = std::fs::remove_dir_all(&dir);
        let checkpoints = dir.join("recording-checkpoints");
        std::fs::create_dir_all(&checkpoints).unwrap();
        let first = checkpoints.join("recording-2-segment-000001.wav");
        let corrupt = checkpoints.join("recording-2-segment-000002.wav");
        lovelace::write_wav(&first, &[0.1, 0.2, 0.3], 48_000, 1).unwrap();
        std::fs::write(&corrupt, b"RIFF truncated").unwrap();

        let recording = |paths: Vec<String>| RecordingDraft {
            segment_paths: paths,
            target_song_id: Some(1),
            target_track_id: 1,
            sample_rate: 48_000,
            channels: 1,
            duration_secs: 0.1,
            start_beat: 0.0,
            latency_hint_ms: 0.0,
        };
        let mut previous = draft(10, "safe audio prefix");
        previous.recording_draft = Some(recording(vec![first.to_string_lossy().into_owned()]));
        save_to(&dir, previous).unwrap();
        let mut newest = draft(20, "corrupt audio prefix");
        newest.recording_draft = Some(recording(vec![
            first.to_string_lossy().into_owned(),
            corrupt.to_string_lossy().into_owned(),
        ]));
        save_to(&dir, newest).unwrap();

        let loaded = load_from(&dir).expect("previous usable recording prefix");
        assert_eq!(loaded.project.title.as_deref(), Some("safe audio prefix"));
        assert_eq!(loaded.updated_at_ms, 10);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
