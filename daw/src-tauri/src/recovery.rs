//! Crash-recovery snapshots for work that has not reached an explicit save.
//!
//! Two alternating slots keep the previous valid snapshot while the next one
//! is written and synced. A crash during replacement can therefore lose at
//! most the newest debounce window, not the prior recovery point.

use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Manager};

use crate::session::Session;

const RECOVERY_VERSION: u32 = 1;
const SLOT_A: &str = "recovery-a.json";
const SLOT_B: &str = "recovery-b.json";
const TEMP_FILE: &str = "recovery-write.tmp";
const CLEAR_MARKER: &str = "recovery-cleared";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SourceDraft {
    pub text: String,
    pub baseline: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecoveryDraft {
    pub version: u32,
    #[serde(default)]
    pub sequence: u64,
    pub session: Session,
    pub project_path: Option<String>,
    pub source_draft: Option<SourceDraft>,
    pub updated_at_ms: u64,
}

fn recovery_dir(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app
        .path()
        .app_config_dir()
        .map_err(|error| format!("recovery config dir: {error}"))?;
    std::fs::create_dir_all(&dir)
        .map_err(|error| format!("create recovery dir {}: {error}", dir.display()))?;
    Ok(dir)
}

fn read_slot(path: &Path) -> Option<RecoveryDraft> {
    let raw = std::fs::read_to_string(path).ok()?;
    let draft: RecoveryDraft = serde_json::from_str(&raw).ok()?;
    (draft.version == RECOVERY_VERSION).then_some(draft)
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
        .max_by_key(|draft| (draft.sequence, draft.updated_at_ms))
}

fn save_to(dir: &Path, mut draft: RecoveryDraft) -> Result<(), String> {
    std::fs::create_dir_all(dir)
        .map_err(|error| format!("create recovery dir {}: {error}", dir.display()))?;
    draft.version = RECOVERY_VERSION;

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
    Ok(load_from(&recovery_dir(&app)?))
}

#[tauri::command]
pub fn recovery_put(app: AppHandle, draft: RecoveryDraft) -> Result<(), String> {
    save_to(&recovery_dir(&app)?, draft)
}

#[tauri::command]
pub fn recovery_clear(app: AppHandle) -> Result<(), String> {
    clear_from(&recovery_dir(&app)?)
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
            session,
            project_path: None,
            source_draft: None,
            updated_at_ms,
        }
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
        assert_eq!(loaded.session.title.as_deref(), Some("three"));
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
        assert_eq!(loaded.session.title.as_deref(), Some("safe"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn interrupted_temporary_write_does_not_replace_the_valid_snapshot() {
        let dir = temp_dir("interrupted");
        let _ = std::fs::remove_dir_all(&dir);
        save_to(&dir, draft(10, "safe")).unwrap();
        std::fs::write(dir.join(TEMP_FILE), b"partial").unwrap();

        let loaded = load_from(&dir).expect("valid recovery");
        assert_eq!(loaded.session.title.as_deref(), Some("safe"));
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
        assert_eq!(loaded.session.title.as_deref(), Some("new edit"));
        assert!(!dir.join(CLEAR_MARKER).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
