//! A way to drive a development build of the app from scripts.
//!
//! When `LOVELACE_QA_DIR` is set, a debug build watches that folder for a file
//! called `run.js`. It runs the file's contents in the page as the body of an
//! async function, deletes the file, and writes what the function returned (or
//! the error it threw) to `result.txt` in the same folder. A script can click
//! through the app this way without touching the keyboard or the mouse.
//! The window title of such a copy starts with "SCRIPTED TEST COPY".
//!
//! A release build never watches the folder.

use std::path::PathBuf;

fn qa_dir() -> Option<PathBuf> {
    std::env::var_os("LOVELACE_QA_DIR").filter(|dir| !dir.is_empty()).map(PathBuf::from)
}

/// Starts the watcher thread. Does nothing when `LOVELACE_QA_DIR` is not set.
#[cfg(debug_assertions)]
pub fn watch(app: tauri::AppHandle) {
    use tauri::Manager;

    let Some(dir) = qa_dir() else { return };
    std::thread::spawn(move || loop {
        std::thread::sleep(std::time::Duration::from_millis(150));
        let Some(window) = app.webview_windows().into_values().next() else { continue };
        mark_title(&window);
        let script = dir.join("run.js");
        let Ok(body) = std::fs::read_to_string(&script) else { continue };
        let _ = std::fs::remove_file(&script);
        let wrapped = format!(
            "(async () => {{ let text; try {{ text = String(await (async () => {{ {body}\n }})()); }} \
             catch (error) {{ text = 'ERROR: ' + (error && error.stack || error); }} \
             await window.__TAURI_INTERNALS__.invoke('qa_result', {{ text }}); }})()"
        );
        let _ = window.eval(&wrapped);
    });
}

/// What the title bar of a scripted copy starts with.
#[cfg(debug_assertions)]
const TITLE_MARK: &str = "SCRIPTED TEST COPY · ";

/// Keeps [`TITLE_MARK`] at the front of the window title, so a person at the
/// computer can tell a copy that scripts are driving from their own window.
/// The page sets the title whenever the project changes, so this runs on
/// every pass of the watcher.
#[cfg(debug_assertions)]
fn mark_title(window: &tauri::WebviewWindow) {
    if let Ok(title) = window.title() {
        if !title.starts_with(TITLE_MARK) {
            let _ = window.set_title(&format!("{TITLE_MARK}{title}"));
        }
    }
}

/// Receives a script's result from the page and writes it to `result.txt`.
#[tauri::command]
pub fn qa_result(text: String) -> Result<(), String> {
    let Some(dir) = qa_dir() else { return Ok(()) };
    let pending = dir.join("result.txt.part");
    std::fs::write(&pending, text).map_err(|e| e.to_string())?;
    std::fs::rename(&pending, dir.join("result.txt")).map_err(|e| e.to_string())
}
