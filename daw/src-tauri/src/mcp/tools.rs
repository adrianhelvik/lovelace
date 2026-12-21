//! The tools: their descriptions, their input schemas and what each does.

mod picture;
mod review;

use std::sync::OnceLock;

use serde_json::{json, Map, Value};

use super::open::{self, OPEN};
use super::{digest, patch, song};
use crate::cli::LoadedSong;
use crate::session::Session;

const SONG: &str = "The song: a path to a .lvld project, a .lace song text or a .json song, the word demo for the demo song, or the word open for the song open in the Lovelace app's window, with its unsaved edits. Relative paths start from the server's working folder, so absolute paths are safer.";
const APP_PROFILE: &str = "With song: open, the profile folder of the app to reach, for a copy started with LOVELACE_PROFILE_DIR. Without it, the default profile.";
const OPEN_PROFILE: &str = "The profile folder of the app to reach, for a copy started with LOVELACE_PROFILE_DIR. Without it, the default profile.";
const PROJECT_SONG: &str = "For a .lvld project with several songs: the song's name, or its number from 1. Without it, the first song.";
const SAVE_TO: &str = "Where to save. The extension picks the form: .lvld is a project a person can open in the app, .json is a song for the other tools, .lace is song text.";
const PROJECT: &str = "A path to a .lvld project. Relative paths start from the server's working folder, so absolute paths are safer.";
const OVERWRITE: &str = "Replace the file at save_to if it exists. Default false, so nothing is overwritten by accident.";

fn song_args() -> Value {
    json!({
        "song": {"type": "string", "description": SONG},
        "project_song": {"type": ["string", "integer"], "description": PROJECT_SONG},
        "app_profile": {"type": "string", "description": APP_PROFILE},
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

pub fn exists(name: &str) -> bool {
    definitions().iter().any(|d| d["name"] == name)
}

pub fn definitions() -> &'static [Value] {
    static DEFINITIONS: OnceLock<Vec<Value>> = OnceLock::new();
    DEFINITIONS.get_or_init(|| {
        let mut all = song_tools();
        all.extend(picture::definitions());
        all.extend(review::definitions());
        all
    })
}

fn song_tools() -> Vec<Value> {
    vec![
        json!({
            "name": "song_summary",
            "title": "Song summary",
            "description": "Start here. Returns a short overview of a song: tempo, time signature, length, and each track with its id, its JSON path for edit_song, its sound, volume in dB and as a linear gain, pan, mute, effects with their settings, sends, then the buses, ducks and master. A track whose sound is a kit lists its pads: a note's pitch picks the pad, so write a beat by the pads' pitches. A duck that listens to one pad of a kit lists that pad. Leaves out the notes. Effect settings are listed in the order of the effect's params list.",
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
            "description": "Returns the song in the Lovelace song language. It plays the same as the app plays the song. Identifiers come from the names: a track called \"Lead Vocal\" is `track lead_vocal \"Lead Vocal\"`, and its synth is `lead_vocal_sound`. A chord track is one track. Its pattern writes notes that overlap without starting and ending together on lines joined with `+`. Use it to read the music as code, or as a start for write_song_text, which keeps the names.",
            "inputSchema": schema(song_args(), &["song"]),
            "annotations": {"readOnlyHint": true},
        }),
        json!({
            "name": "edit_song",
            "title": "Change a song",
            "description": "Applies a list of changes to a song. With song: open and no save_to, the changes apply in the app's window as one step the person can undo, and they see a notice. Otherwise the result is saved to save_to. The changes are JSON Patch operations (RFC 6902) against the song JSON of get_song, for example {\"op\": \"replace\", \"path\": \"/tracks/1/volume\", \"value\": 0.5}. Track volume is a linear gain: multiply by 10^(dB/20) to change it by dB. Paths come from song_summary. All changes apply, or none do. The changed song must still load and compile, or nothing is saved and the error says why. A changed bus, send or duck that came from .lace text is marked changed so the change is heard. The result lists warnings for effect settings outside the range of the app's controls. The input file is never overwritten unless save_to is that file and overwrite is true.",
            "inputSchema": schema(with(song_args(), json!({
                "changes": {"type": "array", "minItems": 1, "items": {"type": "object", "properties": {
                    "op": {"enum": ["add", "remove", "replace", "move", "copy", "test"]},
                    "path": {"type": "string"},
                    "from": {"type": "string"},
                    "value": {},
                }, "required": ["op", "path"]}, "description": "JSON Patch operations, applied in order."},
                "save_to": {"type": "string", "description": "Where to save. The extension picks the form: .lvld is a project a person can open in the app, .json is a song for the other tools, .lace is song text. Leave it out with song: open to change the song in the window."},
                "overwrite": {"type": "boolean", "description": OVERWRITE},
            })), &["song", "changes"]),
            "annotations": {"readOnlyHint": false, "destructiveHint": false},
        }),
        json!({
            "name": "write_song_text",
            "title": "Write a song in .lace text",
            "description": "Makes a song from text in the Lovelace song language and saves it to save_to. Use it to write new music or to rewrite a song from get_song_text. The text must parse, import and compile, or nothing is saved and the errors give line and column. A .lace save keeps the text as written. A .lvld save makes a new project with this one song. To add the song to a project that exists, use add_song.",
            "inputSchema": schema(json!({
                "text": {"type": "string", "description": "The song in the Lovelace song language."},
                "save_to": {"type": "string", "description": SAVE_TO},
                "overwrite": {"type": "boolean", "description": OVERWRITE},
            }), &["text", "save_to"]),
            "annotations": {"readOnlyHint": false, "destructiveHint": false},
        }),
        json!({
            "name": "list_songs",
            "title": "List a project's songs",
            "description": "Returns the songs of a .lvld project in order: each song's number from 1, its name, tempo, time signature, number of tracks and length. project_song in the other tools takes the number or the name.",
            "inputSchema": schema(json!({"project": {"type": "string", "description": PROJECT}}), &["project"]),
            "annotations": {"readOnlyHint": true},
        }),
        json!({
            "name": "add_song",
            "title": "Add a song to a project",
            "description": "Adds a new song to a .lvld project and saves the project to save_to. The song comes from text in the Lovelace song language, or is a copy of a song of the project. The other songs stay as they are. A copy shares its phrases with the song it copies. A song from text gets phrases and instruments of its own. The text must parse, import and compile, or nothing is saved and the errors give line and column. The input file is never overwritten unless save_to is that file and overwrite is true.",
            "inputSchema": schema(json!({
                "project": {"type": "string", "description": PROJECT},
                "name": {"type": "string", "description": "The new song's name. No other song of the project may have it."},
                "text": {"type": "string", "description": "The new song in the Lovelace song language. Give this or copy_of."},
                "copy_of": {"type": ["string", "integer"], "description": "The song to copy: its name, or its number from 1. Give this or text."},
                "save_to": {"type": "string", "description": "The .lvld file to save the project to."},
                "overwrite": {"type": "boolean", "description": OVERWRITE},
            }), &["project", "name", "save_to"]),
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
            "description": "Returns the effects a track, bus or the master can hold: each kind with its label, what it does, and its settings with name, unit, range and default, in the order of the effect's params list. Use it before you add an effect with edit_song, as {\"kind\": \"lpf\", \"params\": [2000, 0.4]}. The EQ (kind equalizer) also has a layout: which of its 28 numbers belong to which band, and what each is.",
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
        json!({
            "name": "open_song_state",
            "title": "What the person is looking at",
            "description": "Returns what the person sees in the Lovelace app's window, so you can act on \"this track\" or \"from here\": the project path and whether it has unsaved edits, the song, the selected tracks and the track or bus in the Track panel with their JSON paths, the playhead in bars, whether the song plays, and the loop. Bars count from 0 at the song start, as start_bars does in the song JSON. playhead_shown is the position as the window shows it: bar.beat.tick, counted from 1.",
            "inputSchema": schema(json!({"app_profile": {"type": "string", "description": APP_PROFILE}}), &[]),
            "annotations": {"readOnlyHint": true},
        }),
        json!({
            "name": "read_open_video",
            "title": "Read the open song's video source",
            "description": "Reads the complete Strøk picture source for the song open in the Lovelace window, including unsaved edits. source is null if the song has no video. path is the source's existing resource reference path, or null. Save the base token and pass it to write_open_video with your replacement.",
            "inputSchema": schema(json!({"app_profile": {"type": "string", "description": OPEN_PROFILE}}), &[]),
            "annotations": {"readOnlyHint": true},
        }),
        json!({
            "name": "write_open_video",
            "title": "Replace the open song's video source",
            "description": "Replaces the open song's Strøk picture source or adds a picture to a song without one. Pass the base from read_open_video. If the song or project changed, read again before retrying. The app preserves the existing path for relative resources and adds one undo step when the source changes. The result includes changed and the current base. Use the app to preview and save the project.",
            "inputSchema": schema(json!({
                "base": {"type": "string", "minLength": 1, "description": "Snapshot token from read_open_video for this app profile."},
                "source": {"type": "string", "minLength": 1, "description": "Complete replacement document in the Strøk picture language."},
                "app_profile": {"type": "string", "description": OPEN_PROFILE},
            }), &["base", "source"]),
            "annotations": {"readOnlyHint": false, "destructiveHint": false},
        }),
    ]
}

/// The arguments of one call, with checks that say what is wrong.
struct Args<'a>(&'a Map<String, Value>);

impl<'a> Args<'a> {
    fn of(tool: &str, value: &'a Value) -> Result<Self, String> {
        let map = value.as_object().ok_or("The arguments must be an object.")?;
        let def = definitions().iter().find(|d| d["name"] == tool).expect("a known tool");
        let known = def["inputSchema"]["properties"].as_object().expect("a tool schema has properties");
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

/// What a tool returns: its text, and for the song open in the app, a
/// sentence about which app, project and song it was.
#[derive(Debug, Default)]
pub struct Output {
    pub text: String,
    pub about: Option<String>,
    pub media: Vec<Value>,
}

impl From<String> for Output {
    fn from(text: String) -> Self {
        Self { text, ..Self::default() }
    }
}

/// A client can revise a drawing many times without resynthesizing the score.
/// The cache is dropped when the connection closes.
#[derive(Default)]
pub(super) struct Tools {
    audio: strok_motion::AudioCache,
}

impl Tools {
    pub(super) fn call(&mut self, name: &str, arguments: &Value) -> Result<Output, String> {
        let args = Args::of(name, arguments)?;
        match name {
            "composition_guide" => Ok(review::guide()),
            "preview_song" => review::preview_song(&args),
            "read_video" => picture::read(&args),
            "write_video" => picture::write(&args),
            "preview_video" => review::preview_video(&args, &mut self.audio),
            "preview_motion" => review::preview_motion(&args, &mut self.audio),
            "render_video" => review::render_video(&args, &mut self.audio),
            _ => song_call(name, args),
        }
    }
}

fn song_call(name: &str, args: Args) -> Result<Output, String> {
    match name {
        "song_summary" => {
            let (loaded, open) = load(&args)?;
            let mut summary = digest::summary(&loaded.session, &loaded.title);
            if loaded.project.is_some() {
                summary["has_video"] = json!(picture::from_song(&loaded).is_some());
            }
            Ok(about(compact(&summary), &open))
        }
        "get_song" => get_song(&args),
        "get_song_text" => {
            let (loaded, open) = load(&args)?;
            let text = song::playable(&loaded.session).to_song_text().map_err(|e| format!("The song could not be written as .lace text: {e}"))?;
            Ok(about(text, &open))
        }
        "edit_song" => edit_song(&args),
        "write_song_text" => write_song_text(&args).map(Output::from),
        "list_songs" => list_songs(&args).map(Output::from),
        "add_song" => add_song(&args).map(Output::from),
        "analyze_song" => analyze_song(&args),
        "render_song" => render_song(&args),
        "list_effects" => Ok(compact(&digest::effect_list(args.maybe_text("kind")?)?).into()),
        "list_profiles" => Ok(compact(&digest::profiles()).into()),
        "open_song_state" => {
            let (state, sentence) = open::state(args.maybe_text("app_profile")?)?;
            Ok(Output { text: compact(&state), about: Some(sentence), ..Output::default() })
        }
        "read_open_video" => {
            let (video, sentence) = open::read_video(args.maybe_text("app_profile")?)?;
            Ok(Output { text: compact(&video), about: Some(sentence), ..Output::default() })
        }
        "write_open_video" => {
            let answer = open::write_video(
                args.maybe_text("app_profile")?, args.text("base")?, args.text("source")?,
            )?;
            Ok(compact(&answer).into())
        }
        _ => unreachable!("exists() is checked first"),
    }
}

fn about(text: String, open: &Option<open::OpenSong>) -> Output {
    Output { text, about: open.as_ref().map(|o| o.about.clone()), ..Output::default() }
}

/// The song a call points at. For `open`, also the song as the window holds
/// it.
fn load(args: &Args) -> Result<(LoadedSong, Option<open::OpenSong>), String> {
    let song = args.text("song")?;
    let profile = args.maybe_text("app_profile")?;
    if song != OPEN {
        if profile.is_some() {
            return Err("`app_profile` picks the app for song: open. A song file needs no app.".into());
        }
        return Ok((song::load(song, args.project_song()?.as_deref())?, None));
    }
    if args.project_song()?.is_some() {
        return Err("With song: open, the tools use the song showing in the window. `project_song` does not apply. Ask the person to open the other song, or give the project file.".into());
    }
    let open = open::read(profile)?;
    let loaded = LoadedSong { session: open.session.clone(), title: open.name.clone(), project: None };
    Ok((loaded, Some(open)))
}

fn get_song(args: &Args) -> Result<Output, String> {
    let (loaded, open) = load(args)?;
    let notes = args.flag("notes", false)?;
    // The window's song as the page sent it, so the paths match what
    // edit_song patches.
    let mut value = match &open {
        Some(o) => o.raw.clone(),
        None => serde_json::to_value(&loaded.session).map_err(|e| e.to_string())?,
    };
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
    Ok(about(compact(&value), &open))
}

fn edit_song(args: &Args) -> Result<Output, String> {
    let song = args.text("song")?;
    let save_to = args.maybe_text("save_to")?.filter(|s| !s.is_empty());
    match save_to {
        Some(path) => {
            song::Format::of(path)?;
            song::writable(path, args.flag("overwrite", false)?)?;
        }
        None if song == OPEN => {}
        None => return Err("edit_song needs `save_to`, the file to save the changed song to. Only song: open without save_to changes the song in the app's window.".into()),
    }
    let changes = match args.0.get("changes") {
        Some(Value::Array(c)) if !c.is_empty() => c,
        _ => return Err("`changes` must be a list of JSON Patch operations, such as [{\"op\": \"replace\", \"path\": \"/tracks/0/volume\", \"value\": 0.5}].".into()),
    };
    let Some(save_to) = save_to else { return edit_open(args, changes) };
    let (loaded, open) = load(args)?;
    let before = match &open {
        Some(o) => o.raw.clone(),
        None => serde_json::to_value(&loaded.session).map_err(|e| e.to_string())?,
    };
    let edited = changed_song(&before, &loaded.session, changes, "Nothing was saved.")?;
    let format = song::save(&edited.session, loaded.project.as_ref(), save_to, None)?;
    let mut out = json!({"saved": save_to, "as": format.describe(), "changes": changes.len()});
    edited.describe(&mut out);
    Ok(about(compact(&out), &open))
}

/// How often edit_song reads the open song again when the person changed
/// it while the changes were checked.
const OPEN_EDIT_ATTEMPTS: usize = 3;

/// Applies `changes` to the song open in the window, as one undo step.
fn edit_open(args: &Args, changes: &[Value]) -> Result<Output, String> {
    if args.project_song()?.is_some() {
        return Err("With song: open, the tools use the song showing in the window. `project_song` does not apply. Ask the person to open the other song, or give the project file.".into());
    }
    let profile = args.maybe_text("app_profile")?;
    let mut attempt = 0;
    loop {
        attempt += 1;
        let current = open::read(profile)?;
        let edited = changed_song(&current.raw, &current.session, changes, "Nothing changed in the window.")?;
        match open::apply(profile, &current.base, &edited.value, changes.len()) {
            Ok(shown) => {
                let mut out = json!({
                    "applied": "in the window",
                    "changes": changes.len(),
                    "undo": "The person can undo it as one step, with Undo in the notice or the app's Undo.",
                });
                if let Some(notice) = shown.get("notice") {
                    out["notice"] = notice.clone();
                }
                edited.describe(&mut out);
                return Ok(Output { text: compact(&out), about: Some(current.about), ..Output::default() });
            }
            Err(open::Refused::Stale(_)) if attempt < OPEN_EDIT_ATTEMPTS => continue,
            Err(open::Refused::Stale(sentence) | open::Refused::Other(sentence)) => return Err(sentence),
        }
    }
}

/// A song after a list of changes, checked.
struct Edited {
    /// The song JSON after the changes, with changed routing marked.
    value: Value,
    session: Session,
    notes: Vec<String>,
    warnings: Vec<String>,
}

impl Edited {
    fn describe(&self, out: &mut Value) {
        if !self.notes.is_empty() {
            out["notes"] = json!(self.notes);
        }
        if !self.warnings.is_empty() {
            out["warnings"] = json!(self.warnings);
        }
    }
}

/// Applies `changes` to `before`, the JSON of `old`, and checks that the
/// result reads as a song and compiles the way the app plays it. All
/// changes apply, or the error says which one broke the song. `nothing`
/// ends each error, and says what did not happen.
fn changed_song(before: &Value, old: &Session, changes: &[Value], nothing: &str) -> Result<Edited, String> {
    let mut after = patch::apply(before, changes).map_err(|e| format!("{e} {nothing}"))?;
    let mut edited: Session = match serde_json::from_value(after.clone()) {
        Ok(s) => s,
        Err(whole) => {
            // Find the first change after which the song no longer reads.
            let first = (1..=changes.len())
                .find(|&n| patch::apply_prefix(before, changes, n).ok().is_some_and(|v| serde_json::from_value::<Session>(v).is_err()))
                .unwrap_or(changes.len());
            let e = patch::apply_prefix(before, changes, first).ok().and_then(|v| serde_json::from_value::<Session>(v).err()).unwrap_or(whole);
            let op = &changes[first - 1];
            return Err(format!(
                "Change {first} ({} {}) makes the song unreadable: {}. get_song shows the field names and their kinds. {nothing}",
                op["op"].as_str().unwrap_or("?"),
                op["path"].as_str().unwrap_or("?"),
                strip_position(&e.to_string())
            ));
        }
    };
    let marks = song::mark_changed_routing(old, &mut edited);
    for mark in &marks {
        if let Some(object) = after.pointer_mut(&mark.pointer).and_then(Value::as_object_mut) {
            object.insert("modified".into(), json!(true));
        }
    }
    song::check(&edited).map_err(|e| format!("The changed song does not compile: {e}. {nothing}"))?;
    let old_warnings = song::effect_warnings(old);
    let warnings = song::effect_warnings(&edited).into_iter().filter(|w| !old_warnings.contains(w)).collect();
    Ok(Edited { value: after, session: edited, notes: marks.into_iter().map(|m| m.note).collect(), warnings })
}

/// A serde error without "at line 1 column 3456", which points into JSON
/// the agent never saw.
fn strip_position(message: &str) -> String {
    match message.rfind(" at line ") {
        Some(i) => message[..i].to_string(),
        None => message.to_string(),
    }
}

/// The song `text` makes, checked the way write_song_text checks it.
/// Relative `file("…")` paths start from the folder of `save_to`.
fn song_from_text(text: &str, save_to: &str) -> Result<Session, String> {
    let parsed = lovelace::Parser::parse(text);
    if !parsed.errors.is_empty() {
        let lines: Vec<String> = parsed.errors.iter().take(10).map(|e| format!("line {}, column {}: {}", e.span.start.line, e.span.start.column, e.message)).collect();
        return Err(format!("The text does not parse. Nothing was saved.\n{}", lines.join("\n")));
    }
    let folder = std::path::Path::new(save_to).parent().filter(|p| !p.as_os_str().is_empty()).map(std::path::Path::to_path_buf).unwrap_or_else(|| ".".into());
    let config = lovelace::RenderConfig { sample_rate: crate::audio::SAMPLE_RATE as f64, duration_seconds: 0.0, channels: crate::audio::CHANNELS as usize, rng_seed: None };
    let program = parsed.ast.ok_or_else(|| "The text does not parse. Nothing was saved.".to_string())?;
    let sample_durations = lovelace::sample_durations_with_base(&program, &folder, &config)
        .map_err(|e| format!("The text does not compile: {e}. Nothing was saved."))?;
    let session = crate::lace_import::import_lace_program(text, Some(&folder), &program, sample_durations)
        .map_err(|e| format!("The text compiles, but the DAW cannot read it as a song: {e}. Nothing was saved."))?;
    song::check(&session).map_err(|e| format!("The song does not compile the way the app plays it: {e}. Nothing was saved."))?;
    Ok(session)
}

fn write_song_text(args: &Args) -> Result<String, String> {
    let text = args.text("text")?;
    let save_to = args.text("save_to")?;
    song::Format::of(save_to)?;
    song::writable(save_to, args.flag("overwrite", false)?)?;
    let session = song_from_text(text, save_to)?;
    let format = song::save(&session, None, save_to, Some(text))?;
    let (bars, seconds) = digest::length(&session);
    let tracks: Vec<String> = session.tracks.iter().map(|t| format!("{} {}", t.id, t.name)).collect();
    Ok(compact(&json!({"saved": save_to, "as": format.describe(), "tracks": tracks, "length_bars": bars, "length_s": seconds})))
}

/// The project at the `project` argument.
fn load_project(args: &Args) -> Result<(String, crate::project_document::ProjectDocument), String> {
    let path = args.text("project")?;
    if !path.ends_with(".lvld") {
        return Err(format!("`{path}` is not a project. Give a path that ends in .lvld."));
    }
    if !std::path::Path::new(path).exists() {
        return Err(format!("There is no file {path}. An absolute path is safer."));
    }
    let project = crate::project::ProjectFile::load(path).map_err(|e| format!("Could not open {path}: {e}"))?.project;
    Ok((path.to_string(), project))
}

/// Each song of `project`, in order, as list_songs shows it.
fn song_list(project: &crate::project_document::ProjectDocument) -> Result<Vec<Value>, String> {
    project.songs.iter().enumerate().map(|(i, s)| {
        let session = project.project_song_session(s.id)?;
        let (bars, seconds) = digest::length(&session);
        Ok(json!({
            "number": i + 1,
            "name": s.name,
            "tempo_bpm": s.bpm,
            "time_signature": format!("{}/{}", s.time_signature.0, s.time_signature.1),
            "tracks": s.tracks.len(),
            "length_bars": bars,
            "length_s": seconds,
        }))
    }).collect()
}

fn list_songs(args: &Args) -> Result<String, String> {
    let (_, project) = load_project(args)?;
    Ok(compact(&json!({"songs": song_list(&project)?})))
}

fn add_song(args: &Args) -> Result<String, String> {
    let save_to = args.text("save_to")?;
    if song::Format::of(save_to)? != song::Format::Project {
        return Err(format!("`{save_to}` needs to end in .lvld. A song added to a project is saved as a project."));
    }
    let name = args.text("name")?;
    let text = args.maybe_text("text")?.filter(|t| !t.is_empty());
    let copy_of = match args.0.get("copy_of") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => Some(s.clone()),
        Some(Value::Number(n)) => Some(n.to_string()),
        Some(_) => return Err("`copy_of` must be a song name or a number.".into()),
    };
    if text.is_some() == copy_of.is_some() {
        return Err("Give either `text`, the new song in the Lovelace song language, or `copy_of`, the song to copy. Nothing was saved.".into());
    }
    song::writable(save_to, args.flag("overwrite", false)?)?;
    let (path, mut project) = load_project(args)?;
    let session = match (text, copy_of) {
        (Some(text), _) => song_from_text(text, save_to)?,
        (_, Some(wanted)) => crate::cli::load_song(&path, Some(&wanted))?.session,
        _ => unreachable!("one of the two is given"),
    };
    project.add_song(name, session).map_err(|e| format!("{e} Nothing was saved."))?;
    let format = song::save_project(&project, save_to)?;
    let songs = song_list(&project)?;
    Ok(compact(&json!({"saved": save_to, "as": format.describe(), "added": songs.last(), "songs": songs.len()})))
}

fn analyze_song(args: &Args) -> Result<Output, String> {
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
    let (loaded, open) = load(args)?;
    let report = crate::analysis::analyze(&song::playable(&loaded.session), &crate::plugins::plugins_dir(), &request)?;
    let value = serde_json::to_value(&report).map_err(|e| e.to_string())?;
    Ok(about(compact(&if args.flag("full", false)? { value } else { digest::analysis(&value) }), &open))
}

fn render_song(args: &Args) -> Result<Output, String> {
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
    let (loaded, open) = load(args)?;
    let samples = crate::mixdown::render_mix(&song::playable(&loaded.session), &crate::plugins::plugins_dir(), None)?;
    let report = crate::export::write_audio(std::path::Path::new(save_to), &samples, crate::audio::SAMPLE_RATE, crate::audio::CHANNELS, &ExportOptions { format, normalize, sample_rate: None })?;
    Ok(about(compact(&json!({
        "saved": report.path,
        "format": report.format,
        "duration_s": (report.duration_seconds * 10.0).round() / 10.0,
        "integrated_lufs": report.integrated_lufs,
        "true_peak_dbtp": report.true_peak_dbtp,
        "gain_db": report.gain_db,
    })), &open))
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
        Tools::default().call("edit_song", &json!({"song": "demo", "save_to": out, "changes": [{"op": "replace", "path": "/tracks/1/volume", "value": 0.25}]})).unwrap();
        let project = crate::open_project(out.clone()).expect("the app opens the project");
        let session = project.project_song_session(project.songs[0].id).unwrap();
        assert_eq!(session.tracks[1].volume, 0.25);
        let demo = crate::project::default_session();
        assert_eq!(session.tracks.len(), demo.tracks.len());
        assert_eq!(serde_json::to_value(&session.tracks[0]).unwrap(), serde_json::to_value(&demo.tracks[0]).unwrap());
    }

    #[test]
    fn a_saved_voice_song_uses_rendered_clip_lengths() {
        let source = r#"
ctx tempo = 120
tempo 60 at bar(1)
phrase mixed {
  /ɑ[300ms]/
  /mi/ E3:0.5beats
}
sample question = speak(mixed)
sample answer = sing([{ ipa: "mɑ", pitch: A3, length: 3.0 + 2.0 }])
song tune { section verse {
  question at beat(3.75)
  answer at beat(3.75)
} }
play(tune)
"#;
        let static_session = crate::lace_import::import_lace_source(source, None).unwrap();
        for track in &static_session.tracks {
            assert_eq!(track.clips[0].length_bars, 1.0);
        }

        let out = temp("voice-lengths.lvld");
        let mut tools = Tools::default();
        tools
            .call("write_song_text", &json!({ "text": source, "save_to": out }))
            .expect("save voice project");
        let project = crate::open_project(out.clone()).expect("open voice project");
        let session = project.project_song_session(project.songs[0].id).unwrap();
        let tempo = crate::tempo_map::TempoMap::of(&session);
        assert_eq!(session.tracks.len(), 2);
        assert_eq!(session.sections[0].length_bars, 3.0);
        for (name, seconds) in [("question", 0.55), ("answer", 5.0)] {
            let track = session.tracks.iter().find(|track| track.name == name).unwrap();
            let clip = &track.clips[0];
            let start = clip.start_bars * 4.0;
            let end = start + clip.length_bars * 4.0;
            assert_eq!(start, 3.75);
            let elapsed = tempo.seconds_at(end) - tempo.seconds_at(start);
            assert!((elapsed - seconds).abs() < 1.0 / 24_000.0, "{name}: {elapsed}s");
        }

        let listing = tools.call("list_songs", &json!({ "project": out })).unwrap();
        let listing: Value = serde_json::from_str(&listing.text).unwrap();
        assert_eq!(listing["songs"][0]["length_bars"], json!(3.0));
        assert_eq!(listing["songs"][0]["length_s"], json!(10.0));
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
        Tools::default().call("edit_song", &json!({"song": input, "project_song": "Second", "save_to": out, "changes": [{"op": "replace", "path": "/bpm", "value": 90}]})).unwrap();
        let project = crate::open_project(out).unwrap();
        assert_eq!(project.songs.len(), 2);
        assert_eq!(project.songs[0].bpm, 124.0);
        assert_eq!(project.songs[1].bpm, 90.0);
        assert_eq!(project.songs[1].name, "Second");
    }

    #[test]
    fn a_changed_bus_from_lace_text_is_marked_in_the_song_json_the_window_receives() {
        let mut old = crate::project::default_session();
        old.buses.push(crate::session::Bus { id: 7, name: "verb".into(), source: Some("bus verb { inputs: [] }".into()), ..Default::default() });
        let before = serde_json::to_value(&old).unwrap();
        let changes = [json!({"op": "add", "path": "/buses/0/effects/-", "value": {"kind": "gain", "params": [-3]}})];
        let edited = changed_song(&before, &old, &changes, "Nothing changed.").unwrap();
        assert_eq!(edited.value["buses"][0]["modified"], true);
        assert_eq!(edited.notes.len(), 1);
    }

    #[test]
    fn an_unknown_argument_is_named_with_the_arguments_the_tool_takes() {
        let error = Tools::default().call("song_summary", &json!({"song": "demo", "file": "x"})).unwrap_err();
        assert!(error.contains("`file`") && error.contains("project_song"), "{error}");
    }
}
