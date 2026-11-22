//! The tools: their descriptions, their input schemas and what each does.

use serde_json::{json, Map, Value};

use super::{digest, patch, song};
use crate::session::Session;

const SONG: &str = "The song: a path to a .lvld project, a .lace song text or a .json song, or the word demo for the demo song. Relative paths start from the server's working folder, so absolute paths are safer.";
const PROJECT_SONG: &str = "For a .lvld project with several songs: the song's name, or its number from 1. Without it, the first song.";
const SAVE_TO: &str = "Where to save. The extension picks the form: .lvld is a project a person can open in the app, .json is a song for the other tools, .lace is song text.";
const OVERWRITE: &str = "Replace the file at save_to if it exists. Default false, so nothing is overwritten by accident.";

fn song_args() -> Value {
    json!({
        "song": {"type": "string", "description": SONG},
        "project_song": {"type": ["string", "integer"], "description": PROJECT_SONG},
    })
}

fn schema(properties: Value, required: &[&str]) -> Value {
    json!({"type": "object", "properties": properties, "required": required, "additionalProperties": false})
}

fn with(mut base: Value, extra: Value) -> Value {
    let map = base.as_object_mut().unwrap();
    for (k, v) in extra.as_object().unwrap() {
        map.insert(k.clone(), v.clone());
    }
    base
}

const NAMES: &[&str] = &[
    "song_summary", "get_song", "get_song_text", "edit_song", "write_song_text", "analyze_song", "render_song", "list_effects", "list_profiles",
];

pub fn exists(name: &str) -> bool {
    NAMES.contains(&name)
}

pub fn definitions() -> Vec<Value> {
    vec![
        json!({
            "name": "song_summary",
            "title": "Song summary",
            "description": "Start here. Returns a short overview of a song: tempo, time signature, length, and each track with its id, its JSON path for edit_song, its sound, volume in dB and as a linear gain, pan, mute, effects with their settings, sends, then the buses, ducks and master. Leaves out the notes. Effect settings are listed in the order of the effect's params list.",
            "inputSchema": schema(song_args(), &["song"]),
            "annotations": {"readOnlyHint": true},
        }),
        json!({
            "name": "get_song",
            "title": "Get the song as JSON",
            "description": "Returns the song as JSON, the form edit_song patches. Use it to see field names before you write a patch. By default the notes are left out (each list of notes becomes a note_count). Pass notes: true to get them. Pass tracks with track ids to get only those tracks, each with its JSON path.",
            "inputSchema": schema(with(song_args(), json!({
                "tracks": {"type": "array", "items": {"type": "integer"}, "description": "Track ids to return. Without it, every track and the rest of the song."},
                "notes": {"type": "boolean", "description": "Include the notes. Default false."},
            })), &["song"]),
            "annotations": {"readOnlyHint": true},
        }),
        json!({
            "name": "get_song_text",
            "title": "Get the song as .lace text",
            "description": "Returns the song in the Lovelace song language, as the app plays it. Use it to read the music as code, or as a start for write_song_text.",
            "inputSchema": schema(song_args(), &["song"]),
            "annotations": {"readOnlyHint": true},
        }),
        json!({
            "name": "edit_song",
            "title": "Change a song",
            "description": "Applies a list of changes to a song and saves the result to save_to. The changes are JSON Patch operations (RFC 6902) against the song JSON of get_song, for example {\"op\": \"replace\", \"path\": \"/tracks/1/volume\", \"value\": 0.5}. Track volume is a linear gain: multiply by 10^(dB/20) to change it by dB. Paths come from song_summary. All changes apply, or none do. The changed song must still load and compile, or nothing is saved and the error says why. A changed bus, send or duck that came from .lace text is marked changed so the change is heard. The result lists warnings for effect settings outside the range of the app's controls. The input file is never overwritten unless save_to is that file and overwrite is true.",
            "inputSchema": schema(with(song_args(), json!({
                "changes": {"type": "array", "minItems": 1, "items": {"type": "object", "properties": {
                    "op": {"enum": ["add", "remove", "replace", "move", "copy", "test"]},
                    "path": {"type": "string"},
                    "from": {"type": "string"},
                    "value": {},
                }, "required": ["op", "path"]}, "description": "JSON Patch operations, applied in order."},
                "save_to": {"type": "string", "description": SAVE_TO},
                "overwrite": {"type": "boolean", "description": OVERWRITE},
            })), &["song", "changes", "save_to"]),
            "annotations": {"readOnlyHint": false, "destructiveHint": false},
        }),
        json!({
            "name": "write_song_text",
            "title": "Write a song in .lace text",
            "description": "Makes a song from text in the Lovelace song language and saves it to save_to. Use it to write new music or to rewrite a song from get_song_text. The text must parse, import and compile, or nothing is saved and the errors give line and column. A .lace save keeps the text as written. A .lvld save makes a new project with this one song.",
            "inputSchema": schema(json!({
                "text": {"type": "string", "description": "The song in the Lovelace song language."},
                "save_to": {"type": "string", "description": SAVE_TO},
                "overwrite": {"type": "boolean", "description": OVERWRITE},
            }), &["text", "save_to"]),
            "annotations": {"readOnlyHint": false, "destructiveHint": false},
        }),
        json!({
            "name": "analyze_song",
            "title": "Measure the mix",
            "description": "Renders the song the way the app plays it, without sound, and measures the mix: the findings with their advice, integrated loudness, true peak, loudness range, crest factor, stereo width, tone against the profile's target, the most gain reduction of each compressor, limiter and clipper, and each track's loudness. Use it before and after a change. Takes a few seconds. Pass full: true for the whole report (large, described in docs/analysis-report.md).",
            "inputSchema": schema(with(song_args(), json!({
                "profile": {"enum": ["streaming", "club", "mix"], "description": "What the mix is for. Default streaming. list_profiles describes each."},
                "reference": {"type": "string", "description": "A WAV or MP3 file to compare the tone and dynamics with."},
                "tracks": {"type": "boolean", "description": "Measure each track on its own too, for per-track findings. Default true. False is faster."},
                "full": {"type": "boolean", "description": "Return the whole report instead of the digest. Default false."},
            })), &["song"]),
            "annotations": {"readOnlyHint": true},
        }),
        json!({
            "name": "render_song",
            "title": "Render to an audio file",
            "description": "Renders the song the way the app plays it and writes a WAV or FLAC file. Returns the path, the length and the loudness of what was written. Use it when the song is ready to be heard.",
            "inputSchema": schema(with(song_args(), json!({
                "save_to": {"type": "string", "description": "The audio file to write, ending in .wav or .flac."},
                "format": {"enum": ["wav16", "wav24", "wav32f", "flac16", "flac24"], "description": "Default wav32f for .wav and flac24 for .flac."},
                "normalize_lufs": {"type": "number", "description": "Turn the file to this integrated loudness, held under a true peak of -1 dBTP. Without it, the level is as mixed."},
                "overwrite": {"type": "boolean", "description": OVERWRITE},
            })), &["song", "save_to"]),
            "annotations": {"readOnlyHint": false, "destructiveHint": false},
        }),
        json!({
            "name": "list_effects",
            "title": "List the effects",
            "description": "Returns the effects a track, bus or the master can hold: each kind with its label, what it does, and its settings with name, unit, range and default, in the order of the effect's params list. Use it before you add an effect with edit_song, as {\"kind\": \"lpf\", \"params\": [2000, 0.4]}.",
            "inputSchema": schema(json!({"kind": {"type": "string", "description": "One effect kind, such as lpf. Without it, every effect."}}), &[]),
            "annotations": {"readOnlyHint": true},
        }),
        json!({
            "name": "list_profiles",
            "title": "List the analysis profiles",
            "description": "Returns the profiles analyze_song can judge a mix against, and what each is for: streaming, club, or a mix that leaves headroom for mastering.",
            "inputSchema": schema(json!({}), &[]),
            "annotations": {"readOnlyHint": true},
        }),
    ]
}

/// The arguments of one call, with checks that say what is wrong.
struct Args<'a>(&'a Map<String, Value>);

impl<'a> Args<'a> {
    fn of(tool: &str, value: &'a Value) -> Result<Self, String> {
        let map = value.as_object().ok_or("The arguments must be an object.")?;
        let def = definitions().into_iter().find(|d| d["name"] == tool).expect("a known tool");
        let known = def["inputSchema"]["properties"].as_object().cloned().unwrap_or_default();
        if let Some(bad) = map.keys().find(|k| !known.contains_key(*k)) {
            let names: Vec<&String> = known.keys().collect();
            return Err(format!("{tool} has no argument `{bad}`. Its arguments: {}.", names.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(", ")));
        }
        Ok(Self(map))
    }

    fn text(&self, name: &str) -> Result<&'a str, String> {
        match self.0.get(name) {
            Some(Value::String(s)) if !s.is_empty() => Ok(s),
            Some(_) => Err(format!("`{name}` must be text.")),
            None => Err(format!("This tool needs `{name}`.")),
        }
    }

    fn maybe_text(&self, name: &str) -> Result<Option<&'a str>, String> {
        match self.0.get(name) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::String(s)) => Ok(Some(s)),
            Some(_) => Err(format!("`{name}` must be text.")),
        }
    }

    fn flag(&self, name: &str, default: bool) -> Result<bool, String> {
        match self.0.get(name) {
            None | Some(Value::Null) => Ok(default),
            Some(Value::Bool(b)) => Ok(*b),
            Some(_) => Err(format!("`{name}` must be true or false.")),
        }
    }

    /// `project_song` as the command line takes it: a name or a number.
    fn project_song(&self) -> Result<Option<String>, String> {
        match self.0.get("project_song") {
            None | Some(Value::Null) => Ok(None),
            Some(Value::String(s)) => Ok(Some(s.clone())),
            Some(Value::Number(n)) => Ok(Some(n.to_string())),
            Some(_) => Err("`project_song` must be a song name or a number.".into()),
        }
    }
}

fn compact(value: &Value) -> String {
    serde_json::to_string(value).expect("a value serialises")
}

pub fn call(name: &str, arguments: &Value) -> Result<String, String> {
    let args = Args::of(name, arguments)?;
    match name {
        "song_summary" => {
            let loaded = song::load(args.text("song")?, args.project_song()?.as_deref())?;
            Ok(compact(&digest::summary(&loaded.session, &loaded.title)))
        }
        "get_song" => get_song(&args),
        "get_song_text" => {
            let loaded = song::load(args.text("song")?, args.project_song()?.as_deref())?;
            song::playable(&loaded.session).to_lace().map_err(|e| format!("The song could not be written as .lace text: {e}"))
        }
        "edit_song" => edit_song(&args),
        "write_song_text" => write_song_text(&args),
        "analyze_song" => analyze_song(&args),
        "render_song" => render_song(&args),
        "list_effects" => Ok(compact(&digest::effect_list(args.maybe_text("kind")?)?)),
        "list_profiles" => Ok(compact(&digest::profiles())),
        _ => unreachable!("exists() is checked first"),
    }
}

fn get_song(args: &Args) -> Result<String, String> {
    let loaded = song::load(args.text("song")?, args.project_song()?.as_deref())?;
    let notes = args.flag("notes", false)?;
    let mut value = serde_json::to_value(&loaded.session).map_err(|e| e.to_string())?;
    let wanted: Option<Vec<u64>> = match args.0.get("tracks") {
        None | Some(Value::Null) => None,
        Some(Value::Array(ids)) => Some(ids.iter().map(|v| v.as_u64().ok_or("`tracks` must be a list of track ids.")).collect::<Result<_, _>>()?),
        Some(_) => return Err("`tracks` must be a list of track ids.".into()),
    };
    if let Some(ids) = wanted {
        let tracks = value["tracks"].as_array().cloned().unwrap_or_default();
        let mut chosen = Vec::new();
        for id in &ids {
            let Some(i) = tracks.iter().position(|t| t["id"].as_u64() == Some(*id)) else {
                let all: Vec<String> = loaded.session.tracks.iter().map(|t| format!("{} {}", t.id, t.name)).collect();
                return Err(format!("There is no track with id {id}. The tracks: {}.", all.join(", ")));
            };
            chosen.push(json!({"path": format!("/tracks/{i}"), "track": tracks[i]}));
        }
        value = json!({"tracks": chosen});
    }
    let left_out = if notes { 0 } else { digest::without_notes(&mut value) };
    if left_out > 0 {
        value["notes_left_out"] = json!(format!("{left_out} notes. Pass notes: true to get them."));
    }
    Ok(compact(&value))
}

fn edit_song(args: &Args) -> Result<String, String> {
    let save_to = args.text("save_to")?;
    song::Format::of(save_to)?;
    song::writable(save_to, args.flag("overwrite", false)?)?;
    let changes = match args.0.get("changes") {
        Some(Value::Array(c)) if !c.is_empty() => c,
        _ => return Err("`changes` must be a list of JSON Patch operations, such as [{\"op\": \"replace\", \"path\": \"/tracks/0/volume\", \"value\": 0.5}].".into()),
    };
    let loaded = song::load(args.text("song")?, args.project_song()?.as_deref())?;
    let before = serde_json::to_value(&loaded.session).map_err(|e| e.to_string())?;
    let after = patch::apply(&before, changes).map_err(|e| format!("{e} Nothing was saved."))?;
    let mut edited: Session = match serde_json::from_value(after) {
        Ok(s) => s,
        Err(whole) => {
            // Find the first change after which the song no longer reads.
            let first = (1..=changes.len())
                .find(|&n| patch::apply_prefix(&before, changes, n).ok().is_some_and(|v| serde_json::from_value::<Session>(v).is_err()))
                .unwrap_or(changes.len());
            let e = patch::apply_prefix(&before, changes, first).ok().and_then(|v| serde_json::from_value::<Session>(v).err()).unwrap_or(whole);
            let op = &changes[first - 1];
            return Err(format!(
                "Change {first} ({} {}) makes the song unreadable: {}. get_song shows the field names and their kinds. Nothing was saved.",
                op["op"].as_str().unwrap_or("?"),
                op["path"].as_str().unwrap_or("?"),
                strip_position(&e.to_string())
            ));
        }
    };
    let notes = song::mark_changed_routing(&loaded.session, &mut edited);
    song::check(&edited).map_err(|e| format!("The changed song does not compile: {e}. Nothing was saved."))?;
    let old_warnings = song::effect_warnings(&loaded.session);
    let warnings: Vec<String> = song::effect_warnings(&edited).into_iter().filter(|w| !old_warnings.contains(w)).collect();
    let format = song::save(&edited, loaded.project.as_ref(), save_to, None)?;
    let mut out = json!({"saved": save_to, "as": format.describe(), "changes": changes.len()});
    if !notes.is_empty() {
        out["notes"] = json!(notes);
    }
    if !warnings.is_empty() {
        out["warnings"] = json!(warnings);
    }
    Ok(compact(&out))
}

/// A serde error without "at line 1 column 3456", which points into JSON
/// the agent never saw.
fn strip_position(message: &str) -> String {
    match message.rfind(" at line ") {
        Some(i) => message[..i].to_string(),
        None => message.to_string(),
    }
}

fn write_song_text(args: &Args) -> Result<String, String> {
    let text = args.text("text")?;
    let save_to = args.text("save_to")?;
    song::Format::of(save_to)?;
    song::writable(save_to, args.flag("overwrite", false)?)?;
    let parsed = lovelace::Parser::parse(text);
    if !parsed.errors.is_empty() {
        let lines: Vec<String> = parsed.errors.iter().take(10).map(|e| format!("line {}, column {}: {}", e.span.start.line, e.span.start.column, e.message)).collect();
        return Err(format!("The text does not parse. Nothing was saved.\n{}", lines.join("\n")));
    }
    let folder = std::path::Path::new(save_to).parent().filter(|p| !p.as_os_str().is_empty()).map(std::path::Path::to_path_buf).unwrap_or_else(|| ".".into());
    let config = lovelace::RenderConfig { sample_rate: crate::audio::SAMPLE_RATE as f64, duration_seconds: 0.0, channels: crate::audio::CHANNELS as usize, rng_seed: None };
    lovelace::prepare_audio_engine_with_base(text, folder.clone(), &config).map_err(|e| format!("The text does not compile: {e}. Nothing was saved."))?;
    let session = crate::lace_import::import_lace_source(text, Some(&folder)).map_err(|e| format!("The text compiles, but the DAW cannot read it as a song: {e}. Nothing was saved."))?;
    song::check(&session).map_err(|e| format!("The song does not compile the way the app plays it: {e}. Nothing was saved."))?;
    let format = song::save(&session, None, save_to, Some(text))?;
    let (bars, seconds) = digest::length(&session);
    let tracks: Vec<String> = session.tracks.iter().map(|t| format!("{} {}", t.id, t.name)).collect();
    Ok(compact(&json!({"saved": save_to, "as": format.describe(), "tracks": tracks, "length_bars": bars, "length_s": seconds})))
}

fn analyze_song(args: &Args) -> Result<String, String> {
    let loaded = song::load(args.text("song")?, args.project_song()?.as_deref())?;
    let reference = args.maybe_text("reference")?;
    if let Some(r) = reference {
        if !std::path::Path::new(r).exists() {
            return Err(format!("There is no reference file {r}."));
        }
    }
    let request = crate::analysis::Request {
        profile: args.maybe_text("profile")?.map(str::to_string),
        reference_path: reference.map(str::to_string),
        stems: args.flag("tracks", true)?,
        low_end_crossover_hz: None,
    };
    let report = crate::analysis::analyze(&song::playable(&loaded.session), &crate::plugins::plugins_dir(), &request)?;
    let value = serde_json::to_value(&report).map_err(|e| e.to_string())?;
    Ok(compact(&if args.flag("full", false)? { value } else { digest::analysis(&value) }))
}

fn render_song(args: &Args) -> Result<String, String> {
    use crate::export::{ExportFormat, ExportOptions, Normalize};
    let save_to = args.text("save_to")?;
    let lower = save_to.to_lowercase();
    if !lower.ends_with(".wav") && !lower.ends_with(".flac") {
        return Err(format!("`{save_to}` needs to end in .wav or .flac."));
    }
    song::writable(save_to, args.flag("overwrite", false)?)?;
    let format = match args.maybe_text("format")? {
        Some(f) => serde_json::from_value::<ExportFormat>(json!(f)).map_err(|_| format!("There is no format `{f}`. Use wav16, wav24, wav32f, flac16 or flac24."))?,
        None if lower.ends_with(".flac") => ExportFormat::Flac24,
        None => ExportFormat::Wav32Float,
    };
    let normalize = match args.0.get("normalize_lufs") {
        None | Some(Value::Null) => None,
        Some(v) => Some(Normalize { target_lufs: v.as_f64().ok_or("`normalize_lufs` must be a number, such as -14.")?, ceiling_dbtp: crate::export::DEFAULT_CEILING_DBTP }),
    };
    let loaded = song::load(args.text("song")?, args.project_song()?.as_deref())?;
    let samples = crate::mixdown::render_mix(&song::playable(&loaded.session), &crate::plugins::plugins_dir(), None)?;
    let report = crate::export::write_audio(std::path::Path::new(save_to), &samples, crate::audio::SAMPLE_RATE, crate::audio::CHANNELS, &ExportOptions { format, normalize })?;
    Ok(compact(&json!({
        "saved": report.path,
        "format": report.format,
        "duration_s": (report.duration_seconds * 10.0).round() / 10.0,
        "integrated_lufs": report.integrated_lufs,
        "true_peak_dbtp": report.true_peak_dbtp,
        "gain_db": report.gain_db,
    })))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> String {
        let dir = std::env::temp_dir().join(format!("lovelace-mcp-tools-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(name);
        let _ = std::fs::remove_file(&path);
        path.to_string_lossy().into_owned()
    }

    #[test]
    fn a_saved_project_opens_the_way_the_app_opens_a_project() {
        let out = temp("opens.lvld");
        call("edit_song", &json!({"song": "demo", "save_to": out, "changes": [{"op": "replace", "path": "/tracks/1/volume", "value": 0.25}]})).unwrap();
        let project = crate::open_project(out.clone()).expect("the app opens the project");
        let session = project.project_song_session(project.songs[0].id).unwrap();
        assert_eq!(session.tracks[1].volume, 0.25);
        let demo = crate::project::default_session();
        assert_eq!(session.tracks.len(), demo.tracks.len());
        assert_eq!(serde_json::to_value(&session.tracks[0]).unwrap(), serde_json::to_value(&demo.tracks[0]).unwrap());
    }

    #[test]
    fn editing_one_song_of_a_project_keeps_the_other_songs() {
        let mut document = crate::project_document::ProjectDocument::from(crate::project::default_session());
        let mut second = document.songs[0].clone();
        second.id = 2;
        second.name = "Second".into();
        document.songs.push(second);
        document.next_song_id = 3;
        let input = temp("two-songs.lvld");
        crate::project::ProjectFile::new(document).save(&input).unwrap();
        let out = temp("two-songs-edited.lvld");
        call("edit_song", &json!({"song": input, "project_song": "Second", "save_to": out, "changes": [{"op": "replace", "path": "/bpm", "value": 90}]})).unwrap();
        let project = crate::open_project(out).unwrap();
        assert_eq!(project.songs.len(), 2);
        assert_eq!(project.songs[0].bpm, 124.0);
        assert_eq!(project.songs[1].bpm, 90.0);
        assert_eq!(project.songs[1].name, "Second");
    }

    #[test]
    fn an_unknown_argument_is_named_with_the_arguments_the_tool_takes() {
        let error = call("song_summary", &json!({"song": "demo", "file": "x"})).unwrap_err();
        assert!(error.contains("`file`") && error.contains("project_song"), "{error}");
    }
}
