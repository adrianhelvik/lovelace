//! The song open in the app's window, reached over the agent link
//! (`crate::agent_link`).

use std::path::PathBuf;

use serde_json::{json, Value};

use crate::agent_link;
use crate::session::Session;

/// The word a tool takes as `song` for the song open in the app.
pub const OPEN: &str = "open";

/// The song showing in the window, as the page holds it now.
pub struct OpenSong {
    /// The song as the page sent it. A change is a patch to this.
    pub raw: Value,
    /// `raw` read as a song.
    pub session: Session,
    /// What `apply` hands back, so the page can tell whether the song
    /// changed since.
    pub base: Value,
    /// The song's name in the project.
    pub name: String,
    /// One sentence about which app, project and song this is.
    pub about: String,
}

/// The profile folder a call reaches: `app_profile` when the call gives
/// one, else the default.
fn profile(app_profile: Option<&str>) -> Result<PathBuf, String> {
    match app_profile {
        Some(dir) => Ok(PathBuf::from(dir)),
        None => agent_link::default_profile_dir().ok_or_else(|| "There is no home folder, so the app's profile folder is unknown. Pass app_profile.".to_string()),
    }
}

fn call(app_profile: Option<&str>, request: Value) -> Result<(Value, PathBuf), String> {
    let dir = profile(app_profile)?;
    let answer = agent_link::ask(&dir, &request)?;
    match answer.get("ok") {
        Some(ok) => Ok((ok.clone(), dir)),
        None => Err(answer.get("error").and_then(Value::as_str).unwrap_or("The Lovelace app refused the call.").to_string()),
    }
}

fn describe(answer: &Value, dir: &std::path::Path) -> String {
    let song = answer.get("song_name").and_then(Value::as_str).unwrap_or("?");
    let project = match answer.get("project_path").and_then(Value::as_str) {
        Some(path) => format!("the project {path}"),
        None => "a project that was never saved".to_string(),
    };
    let unsaved = if answer.get("unsaved").and_then(Value::as_bool) == Some(true) { ", with unsaved edits" } else { "" };
    format!("The song open in Lovelace: `{song}` in {project}{unsaved}. App profile: {}.", dir.display())
}

/// Reads the song open in the window.
pub fn read(app_profile: Option<&str>) -> Result<OpenSong, String> {
    let (answer, dir) = call(app_profile, json!({"call": "read"}))?;
    let raw = answer.get("song").cloned().ok_or("The window sent no song.")?;
    let session = serde_json::from_value(raw.clone()).map_err(|e| format!("The song in the window does not read as a song: {e}. Report it."))?;
    Ok(OpenSong {
        raw,
        session,
        base: answer.get("base").cloned().unwrap_or(Value::Null),
        name: answer.get("song_name").and_then(Value::as_str).unwrap_or("Open song").to_string(),
        about: describe(&answer, &dir),
    })
}

/// What the person is looking at in the window, and a sentence about which
/// app answered.
pub fn state(app_profile: Option<&str>) -> Result<(Value, String), String> {
    let (answer, dir) = call(app_profile, json!({"call": "state"}))?;
    let about = describe(&answer, &dir);
    Ok((answer, about))
}

/// Reads the open song's picture source and the snapshot to use for a write.
pub fn read_video(app_profile: Option<&str>) -> Result<(Value, String), String> {
    let (answer, dir) = call(app_profile, json!({"call": "read_video"}))?;
    let about = describe(&answer, &dir);
    Ok((answer, about))
}

/// Replaces the open song's picture source against the snapshot just read.
pub fn write_video(app_profile: Option<&str>, base: &str, source: &str) -> Result<Value, String> {
    call(app_profile, json!({"call": "write_video", "base": base, "source": source}))
        .map(|(answer, _)| answer)
}

/// Why an apply did not happen.
pub enum Refused {
    /// The song changed in the window after the read. Reading again and
    /// applying the same changes may work.
    Stale(String),
    /// The window refused, with a sentence for the agent.
    Other(String),
}

/// Hands `song` to the window as one undo step of `changes` changes.
pub fn apply(app_profile: Option<&str>, base: &Value, song: &Value, changes: usize) -> Result<Value, Refused> {
    let dir = profile(app_profile).map_err(Refused::Other)?;
    let request = json!({"call": "apply", "base": base, "song": song, "changes": changes});
    let answer = agent_link::ask(&dir, &request).map_err(Refused::Other)?;
    if let Some(ok) = answer.get("ok") {
        return Ok(ok.clone());
    }
    let sentence = answer.get("error").and_then(Value::as_str).unwrap_or("The window refused the change.").to_string();
    Err(if answer.get("stale").and_then(Value::as_bool) == Some(true) { Refused::Stale(sentence) } else { Refused::Other(sentence) })
}
