//! Loading, checking and saving songs for the MCP tools.

use std::path::Path;

use serde_json::Value;

use crate::cli::LoadedSong;
use crate::project::ProjectFile;
use crate::session::Session;

/// The song a tool call points at, as stored.
pub fn load(song: &str, project_song: Option<&str>) -> Result<LoadedSong, String> {
    let known = song == "demo" || [".lvld", ".lace", ".json"].iter().any(|ext| song.ends_with(ext));
    if !known {
        return Err(format!("`{song}` is not a song. Give a path that ends in .lvld, .lace or .json, the word demo, or the word open for the song open in the app."));
    }
    if song != "demo" && !Path::new(song).exists() {
        return Err(format!("There is no file {song}. Relative paths start from {}. An absolute path is safer.", cwd()));
    }
    crate::cli::load_song(song, project_song)
}

fn cwd() -> String {
    std::env::current_dir().map(|p| p.display().to_string()).unwrap_or_else(|_| "the server's folder".into())
}

/// `session` with its plugin imports applied, as the app plays it.
pub fn playable(session: &Session) -> Session {
    let mut s = session.clone();
    crate::apply_plugin_imports(&mut s);
    s
}

/// Compiles the song the way the app plays it: the mix program and one
/// program per track. Nothing is rendered.
pub fn check(session: &Session) -> Result<(), String> {
    let s = playable(session);
    let base = crate::plugins::plugins_dir();
    let plan = crate::mixdown::MixPlan::of(&s)?;
    crate::mixdown::compile_mixer(&plan.mix, &base, &plan.inputs)?;
    for (id, lace) in &plan.stems {
        let name = s.tracks.iter().find(|t| t.id == *id).map_or(String::new(), |t| format!(" `{}`", t.name));
        crate::mixdown::compile_stem(lace, &base, plan.song_frames).map_err(|e| format!("track {id}{name}: {e}"))?;
    }
    Ok(())
}

/// What a song is saved as, from the extension of the path.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Format {
    Project,
    Json,
    Lace,
}

impl Format {
    pub fn of(path: &str) -> Result<Self, String> {
        if path.ends_with(".lvld") {
            Ok(Format::Project)
        } else if path.ends_with(".json") {
            Ok(Format::Json)
        } else if path.ends_with(".lace") {
            Ok(Format::Lace)
        } else {
            Err(format!("`{path}` needs to end in .lvld (a project the app opens), .json (a song) or .lace (song text)."))
        }
    }

    pub fn describe(self) -> &'static str {
        match self {
            Format::Project => "a project the app opens",
            Format::Json => "a song as JSON",
            Format::Lace => "song text",
        }
    }
}

/// Refuses to write over a file unless the call allows it, and checks the
/// folder exists. Run it before any work, so a refusal costs nothing.
pub fn writable(path: &str, overwrite: bool) -> Result<(), String> {
    let p = Path::new(path);
    if p.exists() && !overwrite {
        return Err(format!("{path} exists already. Pass overwrite: true to replace it, or give another path. Nothing was saved."));
    }
    let parent = p.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."));
    if !parent.is_dir() {
        return Err(format!("The folder {} does not exist. Nothing was saved.", parent.display()));
    }
    Ok(())
}

/// Saves `session`. A project file gets the project the song came from,
/// with this song replaced, or a new project with this one song. `text` is
/// written as it is for song text, when given.
pub fn save(session: &Session, origin: Option<&(crate::project_document::ProjectDocument, u32)>, path: &str, text: Option<&str>) -> Result<Format, String> {
    let format = Format::of(path)?;
    let fail = |e: String| format!("Could not save {path}: {e}. Nothing was saved.");
    match format {
        Format::Json => {
            let json = serde_json::to_string_pretty(session).map_err(|e| fail(e.to_string()))?;
            std::fs::write(path, json).map_err(|e| fail(e.to_string()))?;
        }
        Format::Lace => {
            let lace = match text {
                Some(t) => t.to_string(),
                None => playable(session).to_lace().map_err(|e| fail(e.to_string()))?,
            };
            std::fs::write(path, lace).map_err(|e| fail(e.to_string()))?;
        }
        Format::Project => {
            let document = match origin {
                Some((project, id)) => {
                    let mut project = project.clone();
                    project.replace_song(*id, session.clone()).map_err(fail)?;
                    project
                }
                None => session.clone().into(),
            };
            ProjectFile::new(document).save(path).map_err(|e| fail(e.to_string()))?;
        }
    }
    Ok(format)
}

/// Saves a whole project to `path`.
pub fn save_project(project: &crate::project_document::ProjectDocument, path: &str) -> Result<Format, String> {
    ProjectFile::new(project.clone()).save(path).map_err(|e| format!("Could not save {path}: {e}. Nothing was saved."))?;
    Ok(Format::Project)
}

/// One bus, send, duck or graph synth that [`mark_changed_routing`] marked.
pub struct Mark {
    /// The JSON Pointer of the marked object in the song JSON.
    pub pointer: String,
    /// A sentence for the agent.
    pub note: String,
}

/// A bus, send, duck or graph synth that came from `.lace` text plays from
/// that text until it is marked as changed. When an edit changes one, it is
/// marked, as the app does, so the edit is heard. Returns one mark each.
pub fn mark_changed_routing(before: &Session, after: &mut Session) -> Vec<Mark> {
    fn differs<T: serde::Serialize>(a: &T, b: &T) -> bool {
        let strip = |v: &T| {
            let mut v = serde_json::to_value(v).unwrap_or(Value::Null);
            if let Some(map) = v.as_object_mut() {
                map.remove("source");
                map.remove("modified");
            }
            v
        };
        strip(a) != strip(b)
    }
    let mut marks = Vec::new();
    let mut mark = |pointer: String, what: String| {
        marks.push(Mark { pointer, note: format!("{what} changed, so it now plays from its settings instead of its original .lace text.") });
    };
    for (i, bus) in after.buses.iter_mut().enumerate().filter(|(_, b)| b.source.is_some() && !b.modified) {
        if before.buses.iter().find(|b| b.id == bus.id).is_some_and(|old| differs(old, bus)) {
            bus.modified = true;
            mark(format!("/buses/{i}"), format!("Bus `{}`", bus.name));
        }
    }
    for (t, track) in after.tracks.iter_mut().enumerate() {
        let Some(old) = before.tracks.iter().find(|o| o.id == track.id) else { continue };
        let name = track.name.clone();
        for (i, send) in track.sends.iter_mut().enumerate().filter(|(_, s)| s.source.is_some() && !s.modified) {
            if old.sends.get(i).is_some_and(|o| differs(o, send)) {
                send.modified = true;
                mark(format!("/tracks/{t}/sends/{i}"), format!("The send from `{name}` to `{}`", send.bus));
            }
        }
    }
    for (i, duck) in after.ducks.iter_mut().enumerate().filter(|(_, d)| d.source.is_some() && !d.modified) {
        if before.ducks.get(i).is_some_and(|o| differs(o, duck)) {
            duck.modified = true;
            mark(format!("/ducks/{i}"), format!("The duck of `{}` by `{}`", duck.target, duck.trigger));
        }
    }
    for (i, synth) in after.graph_synths.iter_mut().enumerate().filter(|(_, g)| g.source.is_some() && !g.modified) {
        if before.graph_synths.iter().find(|g| g.name == synth.name).is_some_and(|o| differs(o, synth)) {
            synth.modified = true;
            mark(format!("/graph_synths/{i}"), format!("Synth `{}`", synth.name));
        }
    }
    marks
}

/// Every effect chain of a song, with its JSON Pointer: tracks, shared
/// chains, buses and the master.
pub fn effect_chains(session: &Session) -> Vec<(String, &[crate::session::EffectSpec])> {
    let mut out: Vec<(String, &[crate::session::EffectSpec])> = Vec::new();
    for (i, t) in session.tracks.iter().enumerate() {
        out.push((format!("/tracks/{i}/effects"), &t.effects));
    }
    for (i, c) in session.effect_chains.iter().enumerate() {
        out.push((format!("/effect_chains/{i}/effects"), &c.effects));
    }
    for (i, b) in session.buses.iter().enumerate() {
        out.push((format!("/buses/{i}/effects"), &b.effects));
    }
    out.push(("/master_effects".into(), &session.master_effects));
    out
}

/// Settings outside the range the app's controls allow, effects with the
/// wrong number of settings, and kinds the catalogue does not hold.
pub fn effect_warnings(session: &Session) -> Vec<String> {
    let catalogue = super::digest::catalogue();
    let mut out = Vec::new();
    for (path, chain) in effect_chains(session) {
        for (i, fx) in chain.iter().enumerate() {
            let at = format!("{path}/{i}");
            let Some(def) = catalogue.iter().find(|d| d["kind"] == fx.kind.as_str()) else {
                out.push(format!("{at}: `{}` is not in the effect catalogue (list_effects). It works only if a plugin provides it.", fx.kind));
                continue;
            };
            let params = def["params"].as_array().cloned().unwrap_or_default();
            let fewest = def["minParams"].as_u64().map_or(params.len(), |n| n as usize);
            if fx.params.len() < fewest || fx.params.len() > params.len() {
                let wanted = if fewest == params.len() { params.len().to_string() } else { format!("{fewest} to {}", params.len()) };
                out.push(format!("{at}: `{}` has {} settings. It takes {wanted}.", fx.kind, fx.params.len()));
            }
            for (j, (value, spec)) in fx.params.iter().zip(&params).enumerate() {
                let (min, max) = (spec["min"].as_f64().unwrap_or(f64::MIN), spec["max"].as_f64().unwrap_or(f64::MAX));
                if *value < min || *value > max {
                    let unit = spec["unit"].as_str().map_or(String::new(), |u| format!(" {u}"));
                    out.push(format!("{at}/params/{j}: {} {value}{unit} is outside {min} to {max}{unit}, the range of the app's control.", spec["name"].as_str().unwrap_or("setting")));
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_edited_bus_from_lace_text_is_marked_changed_so_the_edit_is_heard() {
        let mut before = crate::project::default_session();
        before.buses.push(crate::session::Bus { id: 7, name: "drums".into(), source: Some("bus drums { inputs: [] }".into()), ..Default::default() });
        let mut after = before.clone();
        after.buses[0].effects.push(crate::session::EffectSpec { kind: "gain".into(), params: vec![-3.0], ..Default::default() });
        let marks = mark_changed_routing(&before, &mut after);
        assert!(after.buses[0].modified);
        assert_eq!(marks.len(), 1);
        assert_eq!(marks[0].pointer, "/buses/0");
    }

    #[test]
    fn an_untouched_bus_keeps_playing_from_its_text() {
        let mut before = crate::project::default_session();
        before.buses.push(crate::session::Bus { id: 7, name: "drums".into(), source: Some("bus drums { inputs: [] }".into()), ..Default::default() });
        let mut after = before.clone();
        after.tracks[0].volume = 0.5;
        assert!(mark_changed_routing(&before, &mut after).is_empty());
        assert!(!after.buses[0].modified);
    }

    #[test]
    fn a_setting_outside_its_range_is_warned_about() {
        let mut s = crate::project::default_session();
        s.master_effects = vec![crate::session::EffectSpec { kind: "lpf".into(), params: vec![50_000.0, 0.4], ..Default::default() }];
        let warnings = effect_warnings(&s);
        assert!(warnings.iter().any(|w| w.starts_with("/master_effects/0/params/0")), "{warnings:?}");
    }

    #[test]
    fn the_demo_song_gets_no_warning() {
        assert_eq!(effect_warnings(&crate::project::default_session()), Vec::<String>::new());
    }

    #[test]
    fn every_effect_at_its_defaults_gets_no_warning() {
        let mut s = crate::project::blank_session();
        s.master_effects = super::super::digest::catalogue()
            .iter()
            .map(|d| crate::session::EffectSpec {
                kind: d["kind"].as_str().unwrap().into(),
                params: d["params"].as_array().unwrap().iter().map(|p| p["default"].as_f64().unwrap()).collect(),
                ..Default::default()
            })
            .collect();
        assert_eq!(effect_warnings(&s), Vec::<String>::new());
    }
}
