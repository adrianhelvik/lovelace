//! Recently-opened-project list, persisted to a small JSON file in the app
//! config dir. Keeps at most [`MAX_RECENTS`] paths, most-recent first.
//!
//! The file is a tiny JSON object — `{ "paths": ["/a", "/b", …] }` — so older
//! / future shapes degrade gracefully (a missing file => empty list, a parse
//! error => empty list).

use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use tauri::{AppHandle, Manager, Runtime};

const MAX_RECENTS: usize = 10;
const FILE_NAME: &str = "recents.json";

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Recents {
    #[serde(default)]
    pub paths: Vec<String>,
}

impl Recents {
    /// Push `path` to the front, removing any prior occurrence (case-sensitive
    /// path match) and capping the list at [`MAX_RECENTS`].
    pub fn push(&mut self, path: String) {
        self.paths.retain(|p| p != &path);
        self.paths.insert(0, path);
        self.paths.truncate(MAX_RECENTS);
    }
}

fn store_path<R: Runtime>(app: &AppHandle<R>) -> Result<PathBuf, String> {
    let dir = app
        .path()
        .app_config_dir()
        .map_err(|e| format!("config dir: {e}"))?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("mkdir {}: {e}", dir.display()))?;
    Ok(dir.join(FILE_NAME))
}

pub fn load<R: Runtime>(app: &AppHandle<R>) -> Recents {
    let Ok(path) = store_path(app) else {
        return Recents::default();
    };
    let Ok(raw) = std::fs::read_to_string(&path) else {
        return Recents::default();
    };
    serde_json::from_str(&raw).unwrap_or_default()
}

/// The stored paths, most recent first.
pub fn load_paths<R: Runtime>(app: &AppHandle<R>) -> Vec<String> {
    load(app).paths
}

/// Store `recents` and rebuild the menu's Open Recent list from them.
pub fn save(app: &AppHandle, recents: &Recents) -> Result<(), String> {
    let path = store_path(app)?;
    let json = serde_json::to_string_pretty(recents).map_err(|e| format!("encode: {e}"))?;
    std::fs::write(&path, json).map_err(|e| format!("write {}: {e}", path.display()))?;
    crate::menu::refresh_recents(app);
    Ok(())
}

#[tauri::command]
pub fn recents_get(app: AppHandle) -> Vec<String> {
    load(&app).paths
}

#[tauri::command]
pub fn recents_push(app: AppHandle, path: String) -> Result<Vec<String>, String> {
    let mut r = load(&app);
    r.push(path);
    save(&app, &r)?;
    Ok(r.paths)
}

#[tauri::command]
pub fn recents_clear(app: AppHandle) -> Result<(), String> {
    save(&app, &Recents::default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn push_dedupes_and_moves_to_front() {
        let mut r = Recents::default();
        r.push("a".into());
        r.push("b".into());
        r.push("a".into());
        assert_eq!(r.paths, vec!["a", "b"]);
    }

    #[test]
    fn push_caps_at_max() {
        let mut r = Recents::default();
        for i in 0..(MAX_RECENTS + 5) {
            r.push(format!("p{i}"));
        }
        assert_eq!(r.paths.len(), MAX_RECENTS);
        // Most recent is at the front.
        assert_eq!(r.paths[0], format!("p{}", MAX_RECENTS + 4));
    }

    #[test]
    fn empty_default() {
        let r = Recents::default();
        assert!(r.paths.is_empty());
    }
}
