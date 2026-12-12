//! `lovelace-daw mcp` driven through its real stdin and stdout, as an MCP
//! client drives it.

use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use serde_json::{json, Value};

struct Server {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    next_id: u64,
}

impl Server {
    fn start() -> Self {
        Self::start_with_profile(&std::env::temp_dir().join(format!("lovelace-mcp-{}-no-app", std::process::id())))
    }

    /// A server whose default app profile is `profile`. Every server gets
    /// one, so no test reaches an app a person runs on this computer.
    fn start_with_profile(profile: &std::path::Path) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_lovelace-daw"))
            .arg("mcp")
            .env("LOVELACE_PROFILE_DIR", profile)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("start lovelace-daw mcp");
        let stdin = child.stdin.take().unwrap();
        let stdout = BufReader::new(child.stdout.take().unwrap());
        let mut server = Self { child, stdin, stdout, next_id: 0 };
        let init = server.request("initialize", json!({"protocolVersion": "2025-11-25", "capabilities": {}, "clientInfo": {"name": "test", "version": "1"}}));
        assert_eq!(init["result"]["protocolVersion"], "2025-11-25");
        server.send(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
        server
    }

    fn send(&mut self, message: Value) {
        writeln!(self.stdin, "{message}").unwrap();
        self.stdin.flush().unwrap();
    }

    fn request(&mut self, method: &str, params: Value) -> Value {
        self.next_id += 1;
        let id = self.next_id;
        self.send(json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
        let mut line = String::new();
        self.stdout.read_line(&mut line).unwrap();
        let reply: Value = serde_json::from_str(&line).unwrap_or_else(|e| panic!("stdout held a line that is not JSON ({e}): {line}"));
        assert_eq!(reply["id"], id);
        reply
    }

    /// The second text of a tool's result: for the song open in the app,
    /// which app, project and song it was.
    fn about(&mut self, tool: &str, arguments: Value) -> String {
        let reply = self.request("tools/call", json!({"name": tool, "arguments": arguments}));
        assert_eq!(reply["result"]["isError"], false, "{tool} failed: {reply}");
        reply["result"]["content"][1]["text"].as_str().unwrap_or_else(|| panic!("{tool} gave no second text: {reply}")).to_string()
    }

    /// The text of a tool's result, and whether it is an error.
    fn call(&mut self, tool: &str, arguments: Value) -> (String, bool) {
        let reply = self.request("tools/call", json!({"name": tool, "arguments": arguments}));
        let result = &reply["result"];
        assert!(result.is_object(), "{tool} gave no result: {reply}");
        (result["content"][0]["text"].as_str().unwrap().to_string(), result["isError"] == true)
    }

    fn ok(&mut self, tool: &str, arguments: Value) -> String {
        let (text, is_error) = self.call(tool, arguments);
        assert!(!is_error, "{tool} failed: {text}");
        text
    }

    fn ok_json(&mut self, tool: &str, arguments: Value) -> Value {
        serde_json::from_str(&self.ok(tool, arguments)).unwrap()
    }

    fn error(&mut self, tool: &str, arguments: Value) -> String {
        let (text, is_error) = self.call(tool, arguments);
        assert!(is_error, "{tool} should have failed, and returned: {text}");
        text
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// An empty folder for one test's files.
fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("lovelace-mcp-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn path(dir: &std::path::Path, file: &str) -> String {
    dir.join(file).to_string_lossy().into_owned()
}

#[test]
fn the_tool_list_describes_every_tool_with_an_object_schema() {
    let mut server = Server::start();
    let list = server.request("tools/list", json!({}));
    let tools = list["result"]["tools"].as_array().unwrap();
    let names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert_eq!(
        names,
        ["song_summary", "get_song", "get_song_text", "edit_song", "write_song_text", "list_songs", "add_song", "analyze_song", "render_song", "list_effects", "list_profiles", "open_song_state", "read_open_video", "write_open_video",
         "read_video", "write_video", "composition_guide", "preview_song", "preview_video", "preview_motion", "render_video"]
    );
    for tool in tools {
        assert!(tool["description"].as_str().unwrap().len() > 40, "{tool}");
        assert_eq!(tool["inputSchema"]["type"], "object", "{tool}");
    }
    assert_eq!(server.request("ping", json!({}))["result"], json!({}));
}

#[test]
fn the_read_tools_describe_the_demo_song() {
    let mut server = Server::start();
    let summary = server.ok_json("song_summary", json!({"song": "demo"}));
    assert_eq!(summary["tempo_bpm"], 124.0);
    let bass = summary["tracks"].as_array().unwrap().iter().find(|t| t["name"] == "Bass").unwrap();
    assert_eq!(bass["path"], "/tracks/1");
    assert!(bass["effects"][0]["settings"].as_str().unwrap().starts_with("cutoff"));

    let song = server.ok_json("get_song", json!({"song": "demo"}));
    assert!(song["tracks"][0]["clips"][0]["notes"].is_null());
    assert!(song["tracks"][0]["clips"][0]["note_count"].as_u64().unwrap() > 0);
    let with_notes = server.ok_json("get_song", json!({"song": "demo", "notes": true}));
    assert!(with_notes["tracks"][0]["clips"][0]["notes"].is_array());
    let one = server.ok_json("get_song", json!({"song": "demo", "tracks": [2]}));
    assert_eq!(one["tracks"][0]["path"], "/tracks/1");
    assert_eq!(one["tracks"][0]["track"]["name"], "Bass");

    let text = server.ok("get_song_text", json!({"song": "demo"}));
    assert!(text.contains("song "), "{text}");

    let effects: Value = serde_json::from_str(&server.ok("list_effects", json!({}))).unwrap();
    let lpf = effects.as_array().unwrap().iter().find(|e| e["kind"] == "lpf").unwrap();
    assert_eq!(lpf["settings"][0]["name"], "cutoff");
    assert_eq!(lpf["settings"][0]["unit"], "Hz");
    assert!(server.error("list_effects", json!({"kind": "nope"})).contains("lpf"));

    let profiles: Value = serde_json::from_str(&server.ok("list_profiles", json!({}))).unwrap();
    let ids: Vec<&str> = profiles.as_array().unwrap().iter().map(|p| p["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["streaming", "club", "mix"]);
}

#[test]
fn analyze_and_render_measure_the_demo_song() {
    let dir = folder("render");
    let mut server = Server::start();
    let digest = server.ok_json("analyze_song", json!({"song": "demo", "tracks": false}));
    assert!(digest["level"]["integrated_lufs"].as_f64().unwrap() < 0.0);
    assert!(digest["findings"].as_array().unwrap().iter().all(|f| f["advice"].is_string()));
    assert!(digest["tone"]["ranges_against_target"].is_array());

    let wav = path(&dir, "demo.wav");
    let rendered = server.ok_json("render_song", json!({"song": "demo", "save_to": wav, "format": "wav16", "normalize_lufs": -14}));
    assert!((rendered["integrated_lufs"].as_f64().unwrap() + 14.0).abs() < 0.5, "{rendered}");
    assert!(std::fs::metadata(&wav).unwrap().len() > 100_000);
    assert!(server.error("render_song", json!({"song": "demo", "save_to": wav})).contains("overwrite"));
}

#[test]
fn a_bad_change_saves_nothing_and_says_which_change() {
    let dir = folder("bad-patch");
    let mut server = Server::start();
    let out = path(&dir, "out.lvld");
    let missing = server.error("edit_song", json!({"song": "demo", "save_to": out, "changes": [
        {"op": "replace", "path": "/tracks/1/volume", "value": 0.5},
        {"op": "replace", "path": "/tracks/1/loudness", "value": 0.5},
    ]}));
    assert!(missing.starts_with("Change 2"), "{missing}");
    let unreadable = server.error("edit_song", json!({"song": "demo", "save_to": out, "changes": [
        {"op": "replace", "path": "/tracks/1/volume", "value": 0.5},
        {"op": "replace", "path": "/bpm", "value": "fast"},
    ]}));
    assert!(unreadable.starts_with("Change 2 (replace /bpm)"), "{unreadable}");
    let no_compile = server.error("edit_song", json!({"song": "demo", "save_to": out, "changes": [
        {"op": "replace", "path": "/tracks/1/instrument", "value": "saw(@pitch -> "},
    ]}));
    assert!(no_compile.contains("does not compile"), "{no_compile}");
    assert!(!std::path::Path::new(&out).exists());
}

#[test]
fn the_input_file_is_kept_unless_the_call_says_to_overwrite_it() {
    let dir = folder("overwrite");
    let mut server = Server::start();
    let song = path(&dir, "song.json");
    server.ok("edit_song", json!({"song": "demo", "save_to": song, "changes": [{"op": "replace", "path": "/bpm", "value": 120}]}));
    let refused = server.error("edit_song", json!({"song": song, "save_to": song, "changes": [{"op": "replace", "path": "/bpm", "value": 130}]}));
    assert!(refused.contains("overwrite: true"), "{refused}");
    assert_eq!(server.ok_json("song_summary", json!({"song": song}))["tempo_bpm"], 120.0);
    server.ok("edit_song", json!({"song": song, "save_to": song, "overwrite": true, "changes": [{"op": "replace", "path": "/bpm", "value": 130}]}));
    assert_eq!(server.ok_json("song_summary", json!({"song": song}))["tempo_bpm"], 130.0);
}

#[test]
fn song_text_with_an_error_gives_its_line_and_column_and_saves_nothing() {
    let dir = folder("bad-text");
    let mut server = Server::start();
    let out = path(&dir, "bad.lace");
    // The brace that opens on line 3 is still open where the text ends.
    let text = "synth s = sine(440hz)\npattern p { A4:1 }\ntrack t { s plays p \n";
    let error = server.error("write_song_text", json!({"text": text, "save_to": out}));
    assert!(error.contains("line 4, column 1: expected '}'"), "{error}");
    let unknown = "synth s = sinx(440hz)\npattern p { A4:1 }\ntrack t { s plays p }\nsection m { t }\nsong x { section m { t } }\nplay(x)\n";
    let error = server.error("write_song_text", json!({"text": unknown, "save_to": out}));
    assert!(error.contains("line") && error.contains("sinx"), "{error}");
    assert!(!std::path::Path::new(&out).exists());
}

#[test]
fn song_text_from_get_song_text_writes_a_song_the_tools_read_back() {
    let dir = folder("text");
    let mut server = Server::start();
    let text = server.ok("get_song_text", json!({"song": "demo"}));
    for file in ["demo.lace", "demo.lvld", "demo.json"] {
        let out = path(&dir, file);
        let written = server.ok_json("write_song_text", json!({"text": text, "save_to": out}));
        assert_eq!(written["tracks"].as_array().unwrap().len(), 7, "{written}");
        let summary = server.ok_json("song_summary", json!({"song": out}));
        assert_eq!(summary["tempo_bpm"], 124.0, "{file}");
    }
    assert_eq!(std::fs::read_to_string(path(&dir, "demo.lace")).unwrap(), text);
}

#[test]
fn song_text_written_back_keeps_the_track_names() {
    let dir = folder("text-names");
    let mut server = Server::start();
    let text = server.ok("get_song_text", json!({"song": "demo"}));
    assert!(text.contains("track kick \"Kick\" {"), "{text}");
    let out = path(&dir, "demo.lvld");
    server.ok("write_song_text", json!({"text": text, "save_to": out}));
    let song = server.ok_json("get_song", json!({"song": out}));
    let mut names: Vec<&str> = song["tracks"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
    names.sort();
    assert_eq!(names, ["Arp", "Bass", "Hats", "Kick", "Lead", "Pad", "Sub"], "{song}");
}

const SKETCH: &str = "synth s = sine(440hz)\npattern p { A4:1 C5:1 }\ntrack t { s plays p }\nsection m { t }\nsong x { section m { t } }\nplay(x)\n";

#[test]
fn a_song_from_text_is_added_to_a_project_and_the_other_songs_stay() {
    let dir = folder("add-text");
    let mut server = Server::start();
    let project = path(&dir, "album.lvld");
    server.ok("edit_song", json!({"song": "demo", "save_to": project, "changes": [{"op": "replace", "path": "/bpm", "value": 124}]}));
    let out = path(&dir, "album-2.lvld");
    let added = server.ok_json("add_song", json!({"project": project, "name": "Sketch", "text": SKETCH, "save_to": out}));
    assert_eq!(added["added"]["number"], 2, "{added}");

    let songs = server.ok_json("list_songs", json!({"project": out}));
    let names: Vec<&str> = songs["songs"].as_array().unwrap().iter().map(|s| s["name"].as_str().unwrap()).collect();
    assert_eq!(names.len(), 2, "{songs}");
    assert_eq!(names[1], "Sketch");
    assert_eq!(songs["songs"][0]["tracks"], 7, "{songs}");
    assert_eq!(songs["songs"][1]["tracks"], 1, "{songs}");

    // The first song plays as it did, and the new one plays its own phrase.
    let first = server.ok_json("song_summary", json!({"song": out, "project_song": 1}));
    assert_eq!(first["tempo_bpm"], 124.0);
    assert_eq!(first["tracks"].as_array().unwrap().len(), 7);
    let text = server.ok("get_song_text", json!({"song": out, "project_song": "Sketch"}));
    assert!(text.contains("A4") && text.contains("C5"), "{text}");
    server.ok("analyze_song", json!({"song": out, "project_song": "Sketch", "tracks": false}));
    // The input project is left as it was.
    assert_eq!(server.ok_json("list_songs", json!({"project": project}))["songs"].as_array().unwrap().len(), 1);
}

#[test]
fn a_copy_of_a_song_is_added_under_a_new_name() {
    let dir = folder("add-copy");
    let mut server = Server::start();
    let project = path(&dir, "album.lvld");
    server.ok("write_song_text", json!({"text": SKETCH, "save_to": project}));
    server.ok("add_song", json!({"project": project, "name": "Sketch 2", "copy_of": 1, "save_to": project, "overwrite": true}));
    let songs = server.ok_json("list_songs", json!({"project": project}));
    assert_eq!(songs["songs"][1]["name"], "Sketch 2", "{songs}");
    let original = server.ok("get_song_text", json!({"song": project, "project_song": 1}));
    let copy = server.ok("get_song_text", json!({"song": project, "project_song": "Sketch 2"}));
    assert_eq!(original, copy);
}

#[test]
fn adding_a_song_says_what_is_wrong_and_saves_nothing() {
    let dir = folder("add-refused");
    let mut server = Server::start();
    let project = path(&dir, "album.lvld");
    server.ok("write_song_text", json!({"text": SKETCH, "save_to": project}));
    let out = path(&dir, "out.lvld");
    let taken = server.error("add_song", json!({"project": project, "name": "x", "copy_of": 1, "save_to": out}));
    assert!(taken.contains("already has a song called `x`"), "{taken}");
    let both = server.error("add_song", json!({"project": project, "name": "B", "copy_of": 1, "text": SKETCH, "save_to": out}));
    assert!(both.contains("Give either `text`") && both.contains("or `copy_of`"), "{both}");
    let bad = server.error("add_song", json!({"project": project, "name": "B", "text": "track t { s plays p \n", "save_to": out}));
    assert!(bad.contains("line"), "{bad}");
    let kept = server.error("add_song", json!({"project": project, "name": "B", "copy_of": 1, "save_to": project}));
    assert!(kept.contains("overwrite: true"), "{kept}");
    assert!(!std::path::Path::new(&out).exists());
}

#[test]
fn lowering_a_track_by_3_db_shows_in_the_analysis_of_the_saved_project() {
    let dir = folder("journey");
    let mut server = Server::start();
    let summary = server.ok_json("song_summary", json!({"song": "demo"}));
    let lead_before = summary["tracks"].as_array().unwrap().iter().find(|t| t["name"] == "Lead").unwrap().clone();
    let volume = lead_before["volume"].as_f64().unwrap() * 10f64.powf(-3.0 / 20.0);
    let saved = path(&dir, "quieter.lvld");
    server.ok("edit_song", json!({"song": "demo", "save_to": saved, "changes": [
        {"op": "test", "path": format!("{}/name", lead_before["path"].as_str().unwrap()), "value": "Lead"},
        {"op": "replace", "path": format!("{}/volume", lead_before["path"].as_str().unwrap()), "value": volume},
    ]}));
    let loudness = |digest: &Value| {
        digest["tracks"].as_array().unwrap().iter().find(|t| t["name"] == "Lead").unwrap()["integrated_lufs"].as_f64().unwrap()
    };
    let before = loudness(&server.ok_json("analyze_song", json!({"song": "demo"})));
    let after = loudness(&server.ok_json("analyze_song", json!({"song": saved})));
    assert!((before - after - 3.0).abs() < 0.3, "Lead went from {before} to {after} LUFS");
    let reread = server.ok_json("song_summary", json!({"song": saved}));
    let lead = reread["tracks"].as_array().unwrap().iter().find(|t| t["name"] == "Lead").unwrap();
    assert!((lead["volume_db"].as_f64().unwrap() - lead_before["volume_db"].as_f64().unwrap() + 3.0).abs() < 0.11);
}

#[test]
fn stdout_holds_only_protocol_messages_when_song_text_prints() {
    let dir = folder("print");
    let mut server = Server::start();
    let text = "print(\"hello\")\nsynth s = sine(440hz)\npattern p { A4:1 }\ntrack t { s plays p }\nsection m { t }\nsong x { section m { t } }\nplay(x)\n";
    // A print in the text must not reach stdout. Server::request fails on
    // any line that is not a reply.
    let _ = server.call("write_song_text", json!({"text": text, "save_to": path(&dir, "p.lace")}));
    assert_eq!(server.request("ping", json!({}))["result"], json!({}));
}

// The song open in the app. The test plays the app: it listens on the agent
// link's socket with a fake page that holds a song.

use lovelace_daw_lib::agent_link;
use std::sync::{Arc, Mutex};

/// A page that holds `song` as the app's page does. Each change it takes
/// counts up `revision`, and an apply must carry the revision its read gave.
struct FakeWindow {
    song: Mutex<Value>,
    video_source: Mutex<Option<String>>,
    revision: Mutex<u64>,
    /// How many reads are followed by an edit of the person's.
    edits_after_read: Mutex<u32>,
    applies: Mutex<Vec<Value>>,
}

impl agent_link::Page for FakeWindow {
    fn ask(&self, request: Value) -> Result<Value, String> {
        let mut revision = self.revision.lock().unwrap();
        match request["call"].as_str().unwrap() {
            "read" => {
                let answer = json!({"ok": {"song": *self.song.lock().unwrap(), "base": revision.to_string(), "song_name": "Night", "project_path": "/songs/night.lvld", "unsaved": true}});
                let mut edits = self.edits_after_read.lock().unwrap();
                if *edits > 0 {
                    *edits -= 1;
                    *revision += 1;
                }
                Ok(answer)
            }
            "state" => Ok(json!({"ok": {"project_path": "/songs/night.lvld", "unsaved": true, "song_name": "Night", "playing": false, "playhead_bars": 4.0}})),
            "apply" => {
                if request["base"] != revision.to_string() {
                    return Ok(json!({"error": "The song changed in the window since it was read. Read it again.", "stale": true}));
                }
                *revision += 1;
                *self.song.lock().unwrap() = request["song"].clone();
                self.applies.lock().unwrap().push(request.clone());
                Ok(json!({"ok": {"notice": format!("Agent: {} changes", request["changes"])}}))
            }
            "read_video" => Ok(json!({"ok": {
                "source": *self.video_source.lock().unwrap(),
                "path": null,
                "song_base": revision.to_string(),
                "base": revision.to_string(),
                "song_name": "Night",
                "project_path": "/songs/night.lvld",
                "unsaved": true,
            }})),
            "write_video" => {
                if request["base"] != revision.to_string() {
                    return Ok(json!({"error": "The song changed in the window. Run read_open_video again.", "stale": true}));
                }
                *self.video_source.lock().unwrap() = request["source"].as_str().map(str::to_owned);
                *revision += 1;
                Ok(json!({"ok": {"changed": true, "base": revision.to_string()}}))
            }
            other => panic!("the link passed on the call {other}"),
        }
    }
}

/// The demo song as the page holds it, with a field the backend does not
/// know.
fn window_song() -> Value {
    let mut song = Server::start().ok_json("get_song", json!({"song": "demo", "notes": true}));
    song["page_only"] = json!({"kept": true});
    song
}

/// An app with a fake page, listening in a new profile folder.
fn open_app(tag: &str, edits_after_read: u32) -> (Arc<FakeWindow>, PathBuf) {
    // A short folder, since a socket path holds about 100 bytes at most.
    let profile = PathBuf::from(format!("/tmp/lovelace-app-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&profile);
    let window = Arc::new(FakeWindow {
        song: Mutex::new(window_song()),
        video_source: Mutex::new(None),
        revision: Mutex::new(1),
        edits_after_read: Mutex::new(edits_after_read),
        applies: Mutex::new(Vec::new()),
    });
    agent_link::listen(&agent_link::socket_in(&profile), window.clone()).unwrap();
    (window, profile)
}

#[test]
fn the_read_tools_read_the_song_open_in_the_app() {
    let (_window, profile) = open_app("read", 0);
    let mut server = Server::start_with_profile(&profile);
    let summary = server.ok_json("song_summary", json!({"song": "open"}));
    assert!(summary["tracks"].as_array().unwrap().iter().any(|t| t["name"] == "Bass"), "{summary}");
    let song = server.ok_json("get_song", json!({"song": "open"}));
    assert_eq!(song["page_only"], json!({"kept": true}), "get_song shows the song as the page holds it");
    let about = server.about("get_song_text", json!({"song": "open"}));
    assert!(about.contains("`Night`") && about.contains("/songs/night.lvld") && about.contains("unsaved edits"), "{about}");
    assert!(about.contains(&profile.display().to_string()), "{about}");
}

#[test]
fn a_change_to_the_open_song_reaches_the_window_and_keeps_what_the_backend_does_not_know() {
    let (window, profile) = open_app("edit", 0);
    let mut server = Server::start_with_profile(&profile);
    let result = server.ok_json("edit_song", json!({"song": "open", "changes": [
        {"op": "test", "path": "/tracks/1/name", "value": "Bass"},
        {"op": "replace", "path": "/tracks/1/volume", "value": 0.5},
    ]}));
    assert_eq!(result["applied"], "in the window");
    assert_eq!(result["notice"], "Agent: 2 changes");
    let applies = window.applies.lock().unwrap();
    assert_eq!(applies.len(), 1);
    assert_eq!(applies[0]["changes"], 2);
    let song = window.song.lock().unwrap();
    assert_eq!(song["tracks"][1]["volume"], 0.5);
    assert_eq!(song["page_only"], json!({"kept": true}));
}

#[test]
fn a_bad_change_to_the_open_song_never_reaches_the_window() {
    let (window, profile) = open_app("bad", 0);
    let mut server = Server::start_with_profile(&profile);
    let error = server.error("edit_song", json!({"song": "open", "changes": [
        {"op": "replace", "path": "/tracks/1/volume", "value": 0.5},
        {"op": "replace", "path": "/tracks/1/volume", "value": "loud"},
    ]}));
    assert!(error.starts_with("Change 2 (replace /tracks/1/volume) makes the song unreadable"), "{error}");
    assert!(error.ends_with("Nothing changed in the window."), "{error}");
    let error = server.error("edit_song", json!({"song": "open", "changes": [{"op": "replace", "path": "/tracks/1/instrument", "value": "nosuchsynth(@pitch)"}]}));
    assert!(error.starts_with("The changed song does not compile"), "{error}");
    assert!(window.applies.lock().unwrap().is_empty());
}

#[test]
fn a_change_made_while_the_person_edits_is_checked_again_on_their_newest_song() {
    let (window, profile) = open_app("busy", 1);
    let mut server = Server::start_with_profile(&profile);
    server.ok_json("edit_song", json!({"song": "open", "changes": [{"op": "replace", "path": "/bpm", "value": 100}]}));
    assert_eq!(window.applies.lock().unwrap().len(), 1);
    assert_eq!(window.song.lock().unwrap()["bpm"], 100.0);
}

#[test]
fn a_song_that_keeps_changing_in_the_window_is_left_alone_with_a_sentence() {
    let (window, profile) = open_app("restless", 99);
    let mut server = Server::start_with_profile(&profile);
    let error = server.error("edit_song", json!({"song": "open", "changes": [{"op": "replace", "path": "/bpm", "value": 100}]}));
    assert!(error.starts_with("The song changed in the window"), "{error}");
    assert!(window.applies.lock().unwrap().is_empty());
}

#[test]
fn the_open_song_saves_to_a_file_when_the_call_gives_save_to() {
    let (window, profile) = open_app("save", 0);
    let dir = folder("open-save");
    let out = path(&dir, "night.json");
    let mut server = Server::start_with_profile(&profile);
    server.ok_json("edit_song", json!({"song": "open", "save_to": out, "changes": [{"op": "replace", "path": "/bpm", "value": 90}]}));
    assert!(window.applies.lock().unwrap().is_empty(), "a save leaves the window alone");
    assert_eq!(server.ok_json("song_summary", json!({"song": out}))["tempo_bpm"], 90.0);
}

#[test]
fn without_a_running_app_a_call_for_the_open_song_says_what_to_do() {
    let profile = PathBuf::from(format!("/tmp/lovelace-app-{}-none", std::process::id()));
    let mut server = Server::start_with_profile(&profile);
    let error = server.error("song_summary", json!({"song": "open"}));
    assert!(error.starts_with("The Lovelace app is not running"), "{error}");
    assert!(server.error("edit_song", json!({"song": "demo", "changes": [{"op": "replace", "path": "/bpm", "value": 90}]})).contains("save_to"));
}

#[test]
fn app_profile_picks_another_copy_of_the_app() {
    let (_default, default_profile) = open_app("default", 0);
    let (other, other_profile) = open_app("other", 0);
    let mut server = Server::start_with_profile(&default_profile);
    server.ok_json("edit_song", json!({"song": "open", "app_profile": other_profile, "changes": [{"op": "replace", "path": "/bpm", "value": 80}]}));
    assert_eq!(other.song.lock().unwrap()["bpm"], 80.0);
    let about = server.about("song_summary", json!({"song": "open"}));
    assert!(about.contains(&default_profile.display().to_string()), "{about}");
}

#[test]
fn open_song_state_says_what_the_person_is_looking_at() {
    let (_window, profile) = open_app("state", 0);
    let mut server = Server::start_with_profile(&profile);
    let state = server.ok_json("open_song_state", json!({}));
    assert_eq!(state["playhead_bars"], 4.0);
    assert_eq!(state["playing"], false);
}

#[test]
fn open_video_tools_read_write_and_refuse_a_stale_snapshot() {
    let (_window, profile) = open_app("video", 0);
    let mut server = Server::start_with_profile(&profile);
    let before = server.ok_json("read_open_video", json!({}));
    assert_eq!(before["source"], Value::Null);
    assert_eq!(before["path"], Value::Null);
    let source = "documentsize 1280x720\nshape title template=text\n  content \"Night\"";
    let written = server.ok_json("write_open_video", json!({
        "base": before["base"],
        "source": source,
    }));
    assert_eq!(written["changed"], true);
    let after = server.ok_json("read_open_video", json!({}));
    assert_eq!(after["source"], source);
    assert_eq!(after["base"], written["base"]);
    let error = server.error("write_open_video", json!({
        "base": before["base"],
        "source": "documentsize 640x480",
    }));
    assert!(error.contains("Run read_open_video again"), "{error}");
    assert_eq!(server.ok_json("read_open_video", json!({})), after);
}

#[test]
fn list_effects_says_how_the_eq_numbers_are_laid_out() {
    let mut server = Server::start();
    let eq = server.ok_json("list_effects", json!({"kind": "equalizer"}));
    let layout: Vec<&str> = eq[0]["layout"].as_array().unwrap().iter().map(|l| l.as_str().unwrap()).collect();
    println!("{}", layout.join("\n"));
    assert!(layout.iter().any(|l| l.contains("bell 2: params 12 to 15")), "{layout:?}");
}

#[path = "mcp_stdio/review.rs"]
mod review;
