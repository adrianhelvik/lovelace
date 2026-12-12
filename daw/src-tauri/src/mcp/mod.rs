//! `lovelace-daw mcp`: an MCP server (Model Context Protocol) over stdin and
//! stdout. An agent can edit a composition, hear the mix, inspect frames
//! and hand an editable project back to a person.
//! The agent link (`crate::agent_link`) reaches unsaved work in the app.
//! `docs/mcp.md` describes the tools.
//!
//! The protocol layer is written by hand over `serde_json`. The server needs
//! five methods and one transport, and the official SDK would add an async
//! runtime for that.
//!
//! ## Protocol revisions
//!
//! Two forms of the protocol are in use, and the server speaks both:
//!
//! - **2025-11-25 and earlier**: the client opens with `initialize`, which
//!   agrees on a version, then sends `notifications/initialized`.
//! - **2026-07-28**: there is no handshake. Every request carries the
//!   version and the client's capabilities in `params._meta`. A client may
//!   ask `server/discover` first. Results carry `resultType`, and
//!   `tools/list` results carry `ttlMs` and `cacheScope`.
//!
//! A request whose `_meta` holds `io.modelcontextprotocol/protocolVersion`
//! gets the 2026-07-28 form. Every other request gets the older form.
//!
//! ## stdout
//!
//! stdout carries protocol messages only, one JSON object per line. The song
//! language has a `print` function that writes to stdout, so on Unix the
//! server keeps its own copy of stdout for messages and points file
//! descriptor 1 at stderr before it compiles anything.

mod digest;
mod listen;
mod open;
mod patch;
mod song;
mod tools;

use std::io::{BufRead, Write};

use serde_json::{json, Map, Value};

/// The revisions that open with `initialize`, newest first.
const HANDSHAKE_VERSIONS: &[&str] = &["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];
/// The revisions without a handshake.
const PER_REQUEST_VERSIONS: &[&str] = &["2026-07-28"];
const META_VERSION: &str = "io.modelcontextprotocol/protocolVersion";
const META_CLIENT_CAPABILITIES: &str = "io.modelcontextprotocol/clientCapabilities";
const META_SERVER_INFO: &str = "io.modelcontextprotocol/serverInfo";
/// How long a client may keep the tool list: the list changes only with a
/// new build.
const TOOL_LIST_TTL_MS: u64 = 24 * 60 * 60 * 1000;

const INSTRUCTIONS: &str = "Compose music in Lovelace (.lace) and pictures in Strøk (.strok). \
    A .lvld project holds both for a person to reopen. Use composition_guide for working examples. \
    Inspect music with song_summary or get_song_text \
    (song: demo, open, .lvld, .lace or .json). Use write_song_text or edit_song, preview_song to \
    listen, and analyze_song to measure. Use preview_video with file, inline source or a project \
    song to see timed frames and optionally hear the same passage. Use preview_motion for a \
    short playable MP4 with synchronized sound. Read and revise with read_video \
    and write_video. render_video exports an MP4. With song: open, edit_song without save_to is \
    one undoable edit in the app. To change its picture, pass the base from read_open_video to \
    write_open_video. Preview drafts before applying them.";

/// Runs the server on stdin and stdout until stdin closes. Returns the exit code.
pub fn serve() -> i32 {
    let out = match protocol_output() {
        Ok(out) => out,
        Err(e) => {
            eprintln!("lovelace-daw mcp: could not set up stdout: {e}");
            return 1;
        }
    };
    eprintln!("lovelace-daw mcp: ready on stdin and stdout.");
    match run(std::io::stdin().lock(), out) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("lovelace-daw mcp: {e}");
            1
        }
    }
}

/// A writer for protocol messages that nothing else in the process writes to.
#[cfg(unix)]
fn protocol_output() -> std::io::Result<std::fs::File> {
    use std::os::fd::AsFd;
    let own = std::io::stdout().as_fd().try_clone_to_owned()?;
    // SAFETY: dup2 on two open descriptors. Descriptor 1 then refers to
    // stderr, so a stray print lands in the log, not in the protocol.
    if unsafe { libc::dup2(2, 1) } < 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(std::fs::File::from(own))
}

#[cfg(not(unix))]
fn protocol_output() -> std::io::Result<std::io::Stdout> {
    Ok(std::io::stdout())
}

/// Reads one message per line from `input` and writes each reply as one line
/// to `output`.
pub fn run(input: impl BufRead, output: impl Write) -> std::io::Result<()> {
    // Stream large base64 replies without allocating a second JSON string.
    let mut output = std::io::BufWriter::new(output);
    let mut tools = tools::Tools::default();
    for line in input.lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        if let Some(reply) = reply_to_line(&line, &mut tools) {
            serde_json::to_writer(&mut output, &reply)?;
            output.write_all(b"\n")?;
            output.flush()?;
        }
    }
    Ok(())
}

fn reply_to_line(line: &str, tools: &mut tools::Tools) -> Option<Value> {
    let message: Value = match serde_json::from_str(line) {
        Ok(v) => v,
        Err(e) => return Some(error(Value::Null, -32700, &format!("The message is not JSON: {e}"), None)),
    };
    if message.is_array() {
        return Some(error(Value::Null, -32600, "Batches are not supported. Send one message per line.", None));
    }
    let Some(method) = message.get("method").and_then(Value::as_str) else {
        // A response to a request: the server sends none, so there is nothing to do.
        return None;
    };
    // A notification has no id and gets no reply: `notifications/initialized`,
    // `notifications/cancelled`. Requests run one at a time, so a
    // cancellation always arrives after the reply.
    let id = message.get("id")?.clone();
    let params = message.get("params").cloned().unwrap_or(Value::Object(Map::new()));
    Some(match handle(method, &params, tools) {
        Ok(result) => {
            let mut reply = json!({"jsonrpc": "2.0", "id": id});
            reply["result"] = result;
            reply
        }
        Err(Fault { code, message, data }) => error(id, code, &message, data),
    })
}

struct Fault {
    code: i64,
    message: String,
    data: Option<Value>,
}

impl Fault {
    fn new(code: i64, message: impl Into<String>) -> Self {
        Self { code, message: message.into(), data: None }
    }
}

fn error(id: Value, code: i64, message: &str, data: Option<Value>) -> Value {
    let mut error = json!({"code": code, "message": message});
    if let Some(data) = data {
        error["data"] = data;
    }
    json!({"jsonrpc": "2.0", "id": id, "error": error})
}

/// The protocol form a request asks for.
#[derive(Clone, Copy, PartialEq)]
enum Form {
    Handshake,
    PerRequest,
}

fn form_of(params: &Value) -> Result<Form, Fault> {
    let Some(meta) = params.get("_meta") else { return Ok(Form::Handshake) };
    let Some(version) = meta.get(META_VERSION) else { return Ok(Form::Handshake) };
    let version = version.as_str().unwrap_or_default();
    if !PER_REQUEST_VERSIONS.contains(&version) {
        return Err(Fault {
            code: -32022,
            message: format!("This server does not support protocol version {version}."),
            data: Some(json!({"supported": PER_REQUEST_VERSIONS, "requested": version})),
        });
    }
    if meta.get(META_CLIENT_CAPABILITIES).is_none() {
        return Err(Fault::new(-32602, format!("The request's _meta needs {META_CLIENT_CAPABILITIES}.")));
    }
    Ok(Form::PerRequest)
}

fn server_info() -> Value {
    json!({
        "name": "lovelace-daw",
        "title": "Lovelace",
        "version": env!("CARGO_PKG_VERSION"),
        "description": "Compose, preview and edit music and animated pictures in Lovelace."
    })
}

fn capabilities() -> Value {
    json!({"tools": {"listChanged": false}})
}

fn handle(method: &str, params: &Value, tools: &mut tools::Tools) -> Result<Value, Fault> {
    let form = form_of(params)?;
    let mut result = match method {
        "initialize" => {
            let asked = params.get("protocolVersion").and_then(Value::as_str).unwrap_or_default();
            let version = if HANDSHAKE_VERSIONS.contains(&asked) { asked } else { HANDSHAKE_VERSIONS[0] };
            return Ok(json!({
                "protocolVersion": version,
                "capabilities": capabilities(),
                "serverInfo": server_info(),
                "instructions": INSTRUCTIONS,
            }));
        }
        "server/discover" => json!({
            "supportedVersions": PER_REQUEST_VERSIONS,
            "capabilities": capabilities(),
            "instructions": INSTRUCTIONS,
            "ttlMs": TOOL_LIST_TTL_MS,
            "cacheScope": "public",
        }),
        "ping" => json!({}),
        "tools/list" => {
            let mut list = json!({"tools": tools::definitions()});
            if form == Form::PerRequest {
                list["ttlMs"] = json!(TOOL_LIST_TTL_MS);
                list["cacheScope"] = json!("public");
            }
            list
        }
        "tools/call" => {
            let name = params.get("name").and_then(Value::as_str).ok_or_else(|| Fault::new(-32602, "tools/call needs a tool name."))?;
            if !tools::exists(name) {
                return Err(Fault::new(-32602, format!("There is no tool `{name}`. tools/list shows the tools.")));
            }
            let arguments = params.get("arguments").cloned().unwrap_or(Value::Object(Map::new()));
            let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| tools.call(name, &arguments)))
                .unwrap_or_else(|_| Err("The tool stopped on an internal error. The log on stderr has the details. Try again with a simpler change, or report it.".into()));
            match outcome {
                Ok(tools::Output { text, about, media }) => {
                    let mut content = vec![json!({"type": "text", "text": text})];
                    if let Some(about) = about {
                        content.push(json!({"type": "text", "text": about}));
                    }
                    content.extend(media);
                    let mut reply = json!({"isError": false});
                    reply["content"] = Value::Array(content);
                    reply
                }
                Err(message) => json!({"content": [{"type": "text", "text": message}], "isError": true}),
            }
        }
        other => return Err(Fault::new(-32601, format!("There is no method `{other}`."))),
    };
    if form == Form::PerRequest {
        result["resultType"] = json!("complete");
        result["_meta"] = json!({META_SERVER_INFO: server_info()});
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn exchange(lines: &[Value]) -> Vec<Value> {
        let input: String = lines.iter().map(|l| format!("{l}\n")).collect();
        let mut out = Vec::new();
        run(input.as_bytes(), &mut out).unwrap();
        String::from_utf8(out).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect()
    }

    #[test]
    fn initialize_agrees_on_the_version_the_client_asks_for() {
        let replies = exchange(&[json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "t", "version": "1"}}})]);
        assert_eq!(replies[0]["result"]["protocolVersion"], "2025-06-18");
        assert_eq!(replies[0]["result"]["capabilities"]["tools"]["listChanged"], false);
    }

    #[test]
    fn initialize_offers_the_newest_handshake_version_for_an_unknown_one() {
        let replies = exchange(&[json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "1999-01-01"}})]);
        assert_eq!(replies[0]["result"]["protocolVersion"], HANDSHAKE_VERSIONS[0]);
    }

    #[test]
    fn notifications_get_no_reply_and_ping_gets_an_empty_result() {
        let replies = exchange(&[
            json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
            json!({"jsonrpc": "2.0", "id": "p", "method": "ping"}),
        ]);
        assert_eq!(replies, vec![json!({"jsonrpc": "2.0", "id": "p", "result": {}})]);
    }

    #[test]
    fn a_request_in_the_2026_form_gets_a_result_type_and_cache_fields() {
        let meta = json!({META_VERSION: "2026-07-28", META_CLIENT_CAPABILITIES: {}});
        let replies = exchange(&[
            json!({"jsonrpc": "2.0", "id": 1, "method": "server/discover", "params": {"_meta": meta}}),
            json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {"_meta": meta}}),
        ]);
        assert_eq!(replies[0]["result"]["supportedVersions"], json!(["2026-07-28"]));
        assert_eq!(replies[0]["result"]["resultType"], "complete");
        assert_eq!(replies[1]["result"]["cacheScope"], "public");
        assert!(replies[1]["result"]["ttlMs"].is_u64());
    }

    #[test]
    fn an_unsupported_2026_form_version_is_refused_with_the_supported_list() {
        let replies = exchange(&[json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list", "params": {"_meta": {META_VERSION: "2099-01-01", META_CLIENT_CAPABILITIES: {}}}})]);
        assert_eq!(replies[0]["error"]["code"], -32022);
        assert_eq!(replies[0]["error"]["data"]["requested"], "2099-01-01");
    }

    #[test]
    fn bad_input_gets_json_rpc_errors() {
        let mut out = Vec::new();
        run("not json\n[1]\n{\"jsonrpc\":\"2.0\",\"id\":3,\"method\":\"nope\"}\n{\"jsonrpc\":\"2.0\",\"id\":4,\"method\":\"tools/call\",\"params\":{\"name\":\"nope\"}}\n".as_bytes(), &mut out).unwrap();
        let codes: Vec<i64> = String::from_utf8(out).unwrap().lines().map(|l| serde_json::from_str::<Value>(l).unwrap()["error"]["code"].as_i64().unwrap()).collect();
        assert_eq!(codes, vec![-32700, -32600, -32601, -32602]);
    }

    #[test]
    fn video_tools_require_a_snapshot_and_full_source_to_write() {
        let replies = exchange(&[
            json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}),
            json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {
                "name": "write_open_video", "arguments": {"source": "documentsize 1280x720"}
            }}),
        ]);
        let tools = replies[0]["result"]["tools"].as_array().unwrap();
        let read = tools.iter().find(|tool| tool["name"] == "read_open_video").unwrap();
        let write = tools.iter().find(|tool| tool["name"] == "write_open_video").unwrap();
        assert_eq!(read["annotations"]["readOnlyHint"], true);
        assert_eq!(write["inputSchema"]["required"], json!(["base", "source"]));
        assert_eq!(write["inputSchema"]["additionalProperties"], false);
        assert_eq!(replies[1]["result"]["isError"], true);
        assert!(replies[1]["result"]["content"][0]["text"].as_str().unwrap().contains("`base`"));
    }
}
