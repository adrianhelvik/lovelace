//! The agent link: how `lovelace-daw mcp` reaches the song open in the app.
//!
//! The running app listens on a Unix domain socket, `agent.sock` in its
//! profile folder. The socket file is readable and writable by its owner
//! only, so only the same user reaches it. `LOVELACE_PROFILE_DIR` moves the
//! profile folder, and with it the socket, so each copy of the app has its
//! own.
//!
//! A connection carries one request line and one answer line, both JSON.
//! The link accepts these calls:
//!
//! - `read`: the song showing in the window, as the page holds it now.
//! - `state`: what the person is looking at: the selected tracks, the
//!   playhead, the loop.
//! - `apply`: a changed song for the window. The page applies it as one
//!   undo step.
//! - `read_video`: the open song's video source and current snapshot.
//! - `write_video`: replaces that source against the matching snapshot,
//!   as one undo step.
//!
//! The backend does not hold the live song. The page does. So each call is
//! handed to the page as an `agent://request` event, and the page answers
//! with the `agent_reply` command. An answer is `{"ok": value}` or
//! `{"error": sentence}`. A write error with `"stale": true` means
//! the song changed in the window after the `read`, and the caller may read
//! again and retry.
//!
//! Nothing on the link runs code. A song handed to `apply` must read as a
//! song before the page sees it. The MCP process checks before that that it
//! compiles.

use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{json, Value};

/// The socket's file name inside the profile folder.
pub const SOCKET_NAME: &str = "agent.sock";
/// The calls the link accepts.
pub const CALLS: &[&str] = &["read", "state", "apply", "read_video", "write_video"];
/// The event the page receives each call as.
pub const REQUEST_EVENT: &str = "agent://request";
/// How long the backend waits for the page. The page itself waits up to 10
/// seconds for a drag to end, so this is longer.
pub const PAGE_ANSWER: Duration = Duration::from_secs(20);
/// How long the MCP process waits for the app's answer.
const CLIENT_ANSWER: Duration = Duration::from_secs(30);
/// The longest request line the link reads: a large song, with room.
const MAX_LINE: u64 = 64 * 1024 * 1024;
/// The app's identifier, which names its profile folder.
const IDENTIFIER: &str = "com.lovelace.daw";

/// The other side of the link, the page that holds the open song.
pub trait Page: Send + Sync + 'static {
    /// Hands `request` to the page and waits for its answer, an
    /// `{"ok": ...}` or `{"error": ...}` object. Fails when the page does
    /// not answer.
    fn ask(&self, request: Value) -> Result<Value, String>;
}

/// The profile folder of the app as it starts without arguments:
/// `LOVELACE_PROFILE_DIR` when it is set, else the platform's folder for
/// app settings. It is the folder `crate::profile_dir` gives inside the app.
pub fn default_profile_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("LOVELACE_PROFILE_DIR").filter(|d| !d.is_empty()) {
        return Some(PathBuf::from(dir));
    }
    let home = std::env::var_os("HOME").filter(|h| !h.is_empty()).map(PathBuf::from);
    if cfg!(target_os = "macos") {
        return home.map(|h| h.join("Library/Application Support").join(IDENTIFIER));
    }
    let config = std::env::var_os("XDG_CONFIG_HOME").filter(|d| !d.is_empty()).map(PathBuf::from).or_else(|| home.map(|h| h.join(".config")));
    config.map(|c| c.join(IDENTIFIER))
}

/// The longest socket path this module binds, in bytes. A Unix socket
/// address holds about 104 bytes on macOS and 108 on Linux.
const LONGEST_SOCKET_PATH: usize = 100;

/// The socket of the app whose profile folder is `profile`: `agent.sock` in
/// that folder. When that path is too long for a socket address, the socket
/// is a file named after the profile folder, in a private folder under
/// `/tmp`. The app and the MCP process both work the path out from the
/// profile folder, so they meet at the same file.
pub fn socket_in(profile: &Path) -> PathBuf {
    let direct = profile.join(SOCKET_NAME);
    if direct.as_os_str().len() <= LONGEST_SOCKET_PATH {
        return direct;
    }
    let profile = std::fs::canonicalize(profile).unwrap_or_else(|_| profile.to_path_buf());
    short_socket_folder().join(format!("{:016x}.sock", path_number(&profile)))
}

/// The folder for sockets whose profile folder has a long path. It belongs
/// to the user alone.
fn short_socket_folder() -> PathBuf {
    #[cfg(unix)]
    let user = unsafe { libc::getuid() };
    #[cfg(not(unix))]
    let user = 0;
    PathBuf::from(format!("/tmp/lovelace-agent-{user}"))
}

/// A number that stands for `path`, the same in every process (FNV-1a).
fn path_number(path: &Path) -> u64 {
    path.as_os_str().as_encoded_bytes().iter().fold(0xcbf2_9ce4_8422_2325, |hash, byte| (hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3))
}

/// Makes sure the socket's folder exists and, when it is the shared `/tmp`
/// one, that it belongs to this user and nobody else can enter it. Another
/// user could otherwise make the folder first and put their own socket in it.
#[cfg(unix)]
fn private_folder_for(socket: &Path) -> Result<(), String> {
    use std::os::unix::fs::{DirBuilderExt, MetadataExt};
    let Some(folder) = socket.parent() else { return Ok(()) };
    if folder != short_socket_folder() {
        return std::fs::create_dir_all(folder).map_err(|e| format!("Could not make the folder {}: {e}", folder.display()));
    }
    match std::fs::DirBuilder::new().mode(0o700).create(folder) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(format!("Could not make the folder {}: {e}", folder.display())),
    }
    let meta = std::fs::symlink_metadata(folder).map_err(|e| format!("Could not read the folder {}: {e}", folder.display()))?;
    if !meta.is_dir() || meta.uid() != unsafe { libc::getuid() } || meta.mode() & 0o077 != 0 {
        return Err(format!("The folder {} is not private to this user, so the agent link does not use it. Remove it and start the app again.", folder.display()));
    }
    Ok(())
}

/// The answer to one request line. Refuses calls the link does not know,
/// and an `apply` whose song does not read as a song. Passes only the
/// fields of the call on to the page.
pub fn respond(line: &str, page: &dyn Page) -> Value {
    let request: Value = match serde_json::from_str(line) {
        Ok(v) => v,
        Err(e) => return refusal(format!("The request is not JSON: {e}.")),
    };
    let call = request.get("call").and_then(Value::as_str).unwrap_or_default();
    if !CALLS.contains(&call) {
        return refusal(format!("The app does not take the call `{call}`. It takes {}.", CALLS.join(", ")));
    }
    let mut forwarded = json!({"call": call});
    if call == "apply" {
        let Some(base) = request.get("base").filter(|b| b.is_string()) else {
            return refusal("An apply needs the `base` that read gave.".into());
        };
        let Some(song) = request.get("song") else { return refusal("An apply needs a `song`.".into()) };
        if let Err(e) = serde_json::from_value::<crate::session::Session>(song.clone()) {
            return refusal(format!("The song does not read as a song: {e}."));
        }
        let changes = request.get("changes").and_then(Value::as_u64).unwrap_or(1);
        forwarded["base"] = base.clone();
        forwarded["song"] = song.clone();
        forwarded["changes"] = json!(changes);
    } else if call == "write_video" {
        let Some(base) = request.get("base").and_then(Value::as_str).filter(|s| !s.is_empty()) else {
            return refusal("A video write needs the `base` that read_open_video gave.".into());
        };
        let Some(source) = request.get("source").and_then(Value::as_str).filter(|s| !s.is_empty()) else {
            return refusal("A video write needs `source` with the Strøk document text.".into());
        };
        forwarded["base"] = json!(base);
        forwarded["source"] = json!(source);
    }
    match page.ask(forwarded) {
        Ok(answer) if answer.get("ok").is_some() || answer.get("error").and_then(Value::as_str).is_some() => answer,
        Ok(other) => refusal(format!("The window gave an answer the app does not understand: {other}.")),
        Err(e) => refusal(e),
    }
}

fn refusal(sentence: String) -> Value {
    json!({"error": sentence})
}

/// Reads one request line from `stream`, answers it, and writes the answer
/// as one line.
fn serve_connection(stream: impl Read + Write, page: &dyn Page) -> std::io::Result<()> {
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    (&mut reader).take(MAX_LINE).read_line(&mut line)?;
    if line.trim().is_empty() {
        return Ok(());
    }
    let mut answer = serde_json::to_string(&respond(&line, page)).expect("an answer serialises");
    answer.push('\n');
    let stream = reader.get_mut();
    stream.write_all(answer.as_bytes())?;
    stream.flush()
}

/// Binds the socket at `socket` and serves it on a thread, one connection
/// at a time, so two changes never interleave. Refuses when another app
/// answers on the socket already. A socket file that nothing answers on is
/// left from an app that stopped, and is replaced.
#[cfg(unix)]
pub fn listen(socket: &Path, page: std::sync::Arc<dyn Page>) -> Result<std::thread::JoinHandle<()>, String> {
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::net::{UnixListener, UnixStream};

    if socket.exists() {
        if UnixStream::connect(socket).is_ok() {
            return Err(format!("Another Lovelace app answers on {} already. Agents reach that one.", socket.display()));
        }
        std::fs::remove_file(socket).map_err(|e| format!("Could not remove the old socket {}: {e}", socket.display()))?;
    }
    private_folder_for(socket)?;
    let listener = UnixListener::bind(socket).map_err(|e| format!("Could not listen on {}: {e}", socket.display()))?;
    std::fs::set_permissions(socket, std::fs::Permissions::from_mode(0o600)).map_err(|e| format!("Could not make {} private: {e}", socket.display()))?;
    Ok(std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(stream) = stream else { continue };
            let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
            if let Err(e) = serve_connection(stream, &*page) {
                eprintln!("agent link: {e}");
            }
        }
    }))
}

/// Sends `request` to the app whose profile folder is `profile` and returns
/// its answer, an `{"ok": ...}` or `{"error": ...}` object.
#[cfg(unix)]
pub fn ask(profile: &Path, request: &Value) -> Result<Value, String> {
    use std::io::ErrorKind;
    use std::os::unix::net::UnixStream;

    let socket = &socket_in(profile);
    if socket.parent() == Some(short_socket_folder().as_path()) && socket.exists() {
        private_folder_for(socket)?;
    }
    let mut stream = UnixStream::connect(socket).map_err(|e| match e.kind() {
        ErrorKind::NotFound | ErrorKind::ConnectionRefused => format!(
            "The Lovelace app is not running with the profile {}. Ask the person to start it and open the song, or give a song file instead of open.",
            profile.display()
        ),
        _ => format!("Could not reach the Lovelace app at {}: {e}", socket.display()),
    })?;
    stream.set_read_timeout(Some(CLIENT_ANSWER)).map_err(|e| e.to_string())?;
    let mut line = serde_json::to_string(request).expect("a request serialises");
    line.push('\n');
    stream.write_all(line.as_bytes()).map_err(|e| format!("Could not send to the Lovelace app: {e}"))?;
    let mut answer = String::new();
    BufReader::new(stream).read_line(&mut answer).map_err(|e| match e.kind() {
        ErrorKind::WouldBlock | ErrorKind::TimedOut => format!("The Lovelace app did not answer within {} seconds.", CLIENT_ANSWER.as_secs()),
        _ => format!("Could not read the Lovelace app's answer: {e}"),
    })?;
    serde_json::from_str(&answer).map_err(|_| "The Lovelace app closed the connection without an answer. It may be an older build.".to_string())
}

#[cfg(not(unix))]
pub fn ask(_socket: &Path, _request: &Value) -> Result<Value, String> {
    Err("Reaching the song open in the app works on macOS and Linux only. Give a song file instead of open.".into())
}

/// The page in the app's window, reached through Tauri events.
pub struct WindowPage {
    app: tauri::AppHandle,
    waiting: std::sync::Mutex<std::collections::HashMap<u64, std::sync::mpsc::Sender<Value>>>,
    next_id: std::sync::atomic::AtomicU64,
}

impl WindowPage {
    pub fn new(app: tauri::AppHandle) -> Self {
        Self { app, waiting: Default::default(), next_id: Default::default() }
    }

    /// Hands the page's answer to the request with `id`. Answers that
    /// arrive after the wait ended are dropped.
    fn answer(&self, id: u64, reply: Value) {
        if let Some(sender) = self.waiting.lock().unwrap().remove(&id) {
            let _ = sender.send(reply);
        }
    }
}

impl Page for WindowPage {
    fn ask(&self, mut request: Value) -> Result<Value, String> {
        use tauri::Emitter;
        let id = self.next_id.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
        let (sender, receiver) = std::sync::mpsc::channel();
        self.waiting.lock().unwrap().insert(id, sender);
        request["id"] = json!(id);
        if let Err(e) = self.app.emit(REQUEST_EVENT, request) {
            self.waiting.lock().unwrap().remove(&id);
            return Err(format!("Could not reach the window: {e}"));
        }
        let answer = receiver.recv_timeout(PAGE_ANSWER);
        self.waiting.lock().unwrap().remove(&id);
        answer.map_err(|_| format!("The window did not answer within {} seconds. Nothing changed.", PAGE_ANSWER.as_secs()))
    }
}

/// Receives the page's answer to an `agent://request`.
#[tauri::command]
pub fn agent_reply(id: u64, reply: Value, page: tauri::State<std::sync::Arc<WindowPage>>) {
    page.answer(id, reply);
}

/// Starts the link for the app: the socket in the app's profile folder,
/// served by the page. A failure is logged, and the app runs without it.
pub fn start(app: &tauri::AppHandle) {
    use tauri::Manager;
    let page = std::sync::Arc::new(WindowPage::new(app.clone()));
    app.manage(page.clone());
    let profile = match crate::profile_dir(app) {
        Ok(dir) => dir,
        Err(e) => return eprintln!("agent link: no profile folder: {e}"),
    };
    #[cfg(unix)]
    if let Err(e) = listen(&socket_in(&profile), page) {
        eprintln!("agent link: {e}");
    }
    #[cfg(not(unix))]
    let _ = (profile, page);
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    /// A page that records what it receives and answers with `answer`.
    struct FakePage {
        seen: Mutex<Vec<Value>>,
        answer: Value,
    }

    impl Page for FakePage {
        fn ask(&self, request: Value) -> Result<Value, String> {
            self.seen.lock().unwrap().push(request);
            Ok(self.answer.clone())
        }
    }

    fn page(answer: Value) -> Arc<FakePage> {
        Arc::new(FakePage { seen: Mutex::new(Vec::new()), answer })
    }

    fn socket(tag: &str) -> PathBuf {
        let dir = PathBuf::from(format!("/tmp/lovelace-link-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        socket_in(&dir)
    }

    #[test]
    fn a_profile_folder_with_a_long_path_still_gets_a_socket_the_agent_reaches() {
        let profile = PathBuf::from(format!("/tmp/lovelace-link-long-{}/{}", std::process::id(), "a-folder-name-that-is-long/".repeat(6)));
        std::fs::create_dir_all(&profile).unwrap();
        let socket = socket_in(&profile);
        assert!(socket.as_os_str().len() <= LONGEST_SOCKET_PATH, "{}", socket.display());
        let _server = listen(&socket, page(json!({"ok": "reached"}))).unwrap();
        assert_eq!(ask(&profile, &json!({"call": "state"})).unwrap()["ok"], "reached");
        let _ = std::fs::remove_file(&socket);
    }

    #[test]
    fn a_call_the_link_does_not_know_never_reaches_the_page() {
        let fake = page(json!({"ok": {}}));
        let answer = respond(r#"{"call": "eval", "code": "1"}"#, &*fake);
        assert!(answer["error"].as_str().unwrap().contains("does not take the call `eval`"), "{answer}");
        assert!(fake.seen.lock().unwrap().is_empty());
    }

    #[test]
    fn an_apply_with_a_song_that_does_not_read_never_reaches_the_page() {
        let fake = page(json!({"ok": {}}));
        let answer = respond(r#"{"call": "apply", "base": "1", "song": {"tracks": 3}}"#, &*fake);
        assert!(answer["error"].as_str().unwrap().starts_with("The song does not read as a song"), "{answer}");
        assert!(fake.seen.lock().unwrap().is_empty());
    }

    #[test]
    fn only_the_fields_of_the_call_reach_the_page() {
        let fake = page(json!({"ok": {}}));
        let song = serde_json::to_value(crate::project::default_session()).unwrap();
        let line = json!({"call": "apply", "base": "7:1", "song": song, "changes": 2, "script": "alert(1)"}).to_string();
        assert_eq!(respond(&line, &*fake), json!({"ok": {}}));
        let seen = fake.seen.lock().unwrap();
        let keys: Vec<&String> = seen[0].as_object().unwrap().keys().collect();
        assert_eq!(keys, vec!["base", "call", "changes", "song"]);
    }

    #[test]
    fn video_calls_forward_only_source_and_snapshot_and_keep_stale_errors() {
        let stale = json!({"error": "Read the picture again.", "stale": true});
        let fake = page(stale.clone());
        let read = json!({"call": "read_video", "path": "unrelated.strok"});
        respond(&read.to_string(), &*fake);

        let write = json!({
            "call": "write_video",
            "base": "video-snapshot",
            "source": "documentsize 1280x720",
            "path": "unrelated.strok",
        });
        assert_eq!(respond(&write.to_string(), &*fake), stale);
        let seen = fake.seen.lock().unwrap();
        assert_eq!(seen[0], json!({"call": "read_video"}));
        assert_eq!(seen[1], json!({
            "call": "write_video",
            "base": "video-snapshot",
            "source": "documentsize 1280x720",
        }));
    }

    #[test]
    fn video_write_requires_source_and_snapshot_before_reaching_the_page() {
        let fake = page(json!({"ok": {}}));
        let missing_base = r#"{"call":"write_video","source":"documentsize 1280x720"}"#;
        let invalid_source = r#"{"call":"write_video","base":"snapshot","source":123}"#;
        assert!(respond(missing_base, &*fake)["error"].as_str().unwrap().contains("`base`"));
        assert!(respond(invalid_source, &*fake)["error"].as_str().unwrap().contains("`source`"));
        assert!(fake.seen.lock().unwrap().is_empty());
    }

    #[test]
    fn a_client_reaches_a_listening_app_and_its_page() {
        let path = socket("reach");
        let fake = page(json!({"ok": {"playing": false}}));
        listen(&path, fake.clone()).unwrap();
        let answer = ask(path.parent().unwrap(), &json!({"call": "state"})).unwrap();
        assert_eq!(answer, json!({"ok": {"playing": false}}));
        assert_eq!(fake.seen.lock().unwrap()[0], json!({"call": "state"}));
    }

    #[test]
    fn the_socket_is_private_to_its_owner() {
        use std::os::unix::fs::PermissionsExt;
        let path = socket("private");
        listen(&path, page(json!({"ok": {}}))).unwrap();
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
    }

    #[test]
    fn a_second_app_does_not_take_the_socket_of_a_running_one() {
        let path = socket("second");
        listen(&path, page(json!({"ok": "first"}))).unwrap();
        let error = listen(&path, page(json!({"ok": "second"}))).unwrap_err();
        assert!(error.contains("answers on"), "{error}");
        assert_eq!(ask(path.parent().unwrap(), &json!({"call": "state"})).unwrap()["ok"], "first");
    }

    #[test]
    fn a_socket_left_by_a_stopped_app_is_replaced() {
        let path = socket("stale");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        drop(std::os::unix::net::UnixListener::bind(&path).unwrap());
        assert!(path.exists());
        listen(&path, page(json!({"ok": "new"}))).unwrap();
        assert_eq!(ask(path.parent().unwrap(), &json!({"call": "state"})).unwrap()["ok"], "new");
    }

    #[test]
    fn without_a_running_app_the_client_says_so_and_what_to_do() {
        let path = socket("none");
        let error = ask(path.parent().unwrap(), &json!({"call": "read"})).unwrap_err();
        assert!(error.starts_with("The Lovelace app is not running with the profile"), "{error}");
        assert!(error.contains("start it"), "{error}");
    }
}
