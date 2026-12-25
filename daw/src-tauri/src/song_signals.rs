//! What a picture can follow in the song it is shown with: how loud the mix is,
//! and how loud every track, group and bus is.
//!
//! The names are those of the song text, so `track lead_vocal "Lead Vocal"` is
//! `$stem_lead_vocal`. The sound is the one the app plays and exports.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::SystemTime;

use lovelace::audio::beat_map::BeatMap;
use lovelace::audio::mixer::strip_audible;
use lovelace::video::{analyze_mix, levels, Mix, VideoSection};
use lovelace::{Lexer, TokenKind};
use serde_json::Value;
use strok_motion::{Heard, HostAudio, Wanted};

use crate::audio::{CHANNELS, SAMPLE_RATE};
use crate::mixdown::{self, MixRender};
use crate::session::Session;
use crate::song_text::bus_ident;
use crate::tempo_map::TempoMap;

/// The last song that was listened to, and what was heard.
#[derive(Clone, Default)]
pub(crate) struct SongSignals(Arc<Mutex<Memory>>);

#[derive(Default)]
struct Memory {
    last: Option<(Heading, Heard)>,
    renders: usize,
}

/// Everything that decides what is heard.
#[derive(PartialEq)]
struct Heading {
    song: Value,
    files: Vec<(PathBuf, Option<(SystemTime, u64)>)>,
    wanted: Wanted,
}

/// Where a stem comes from.
enum Source {
    Tracks(Vec<u32>),
    Bus(String),
}

impl SongSignals {
    /// A way for a picture to listen to `session`. The mix is rendered when the
    /// picture asks, and once for as long as the song stays the same.
    pub fn of(&self, session: &Session) -> Option<HostAudio> {
        if session.tracks.is_empty() {
            return None;
        }
        let memory = Arc::clone(&self.0);
        let session = session.clone();
        Some(HostAudio::new(move |wanted| {
            // Two pictures of one song wait for the same render.
            let mut memory = memory.lock().unwrap_or_else(PoisonError::into_inner);
            memory.listen(&session, wanted)
        }))
    }

    #[cfg(test)]
    pub fn renders(&self) -> usize {
        self.0.lock().unwrap().renders
    }
}

impl Memory {
    fn listen(&mut self, session: &Session, wanted: &Wanted) -> Result<Heard, String> {
        let mut session = session.clone();
        crate::apply_plugin_imports(&mut session);
        let base = crate::plugins::plugins_dir();
        let stems = stems(&session);

        // While someone types `$stem_dru`, the song is not rendered again.
        let mut wanted = wanted.clone();
        wanted.stems.retain(|name| stems.contains_key(name));
        let song = sound_of(&session)?;
        let heading = Heading { files: files(&song, &base), song, wanted };
        if let Some((_, heard)) = self.last.as_ref().filter(|(last, _)| *last == heading) {
            return Ok(heard.clone());
        }
        // A long song takes a lot of memory, and the old one is of no more use.
        self.last = None;
        self.renders += 1;
        let render = mixdown::render_mix_keeping_tracks(&session, &base, None, !heading.wanted.stems.is_empty(), false)?;
        let map = beat_map(&session);
        let mix = Mix {
            samples: &render.mix,
            channels: CHANNELS as usize,
            sample_rate: SAMPLE_RATE,
            map: &map,
            beats_per_bar: f64::from(session.time_signature.0),
            sections: sections(&session),
            stems: stem_levels(&render, &base, &stems, &heading.wanted)?,
        };
        let signals = Arc::new(analyze_mix(mix, heading.wanted.fps));
        let heard = Heard { signals, stems: stems.into_keys().collect() };
        self.last = Some((heading, heard.clone()));
        Ok(heard)
    }
}

pub(crate) fn beat_map(session: &Session) -> BeatMap {
    let beats_per_bar = f64::from(session.time_signature.0);
    let changes: Vec<_> =
        session.tempo_changes.iter().map(|c| (c.bar.round().max(0.) * beats_per_bar, c.bpm)).collect();
    BeatMap::new(f64::from(SAMPLE_RATE), session.bpm, &changes)
}

/// The sections of the song in the order they play.
pub(crate) fn sections(session: &Session) -> Vec<VideoSection> {
    let tempo = TempoMap::of(session);
    let map = beat_map(session);
    let beats_per_bar = f64::from(session.time_signature.0);
    let mut sections: Vec<VideoSection> = session
        .sections
        .iter()
        .map(|section| {
            let start_beat = section.start_bar * beats_per_bar;
            let end_beat = (section.start_bar + section.length_bars) * beats_per_bar;
            let start_s = tempo.seconds_at(start_beat);
            VideoSection {
                name: section.name.clone(),
                start_s,
                end_s: tempo.seconds_at(end_beat),
                start_beat,
                end_beat,
                tempo: map.at_seconds(start_s).0,
            }
        })
        .collect();
    sections.sort_by(|a, b| a.start_s.total_cmp(&b.start_s));
    sections
}

/// The song without what nobody can hear, so that a new title or color does
/// not lead to a new render.
fn sound_of(session: &Session) -> Result<Value, String> {
    let mut song = session.clone();
    (song.title, song.author, song.notes) = (None, None, None);
    song.markers.clear();
    song.loop_region = None;
    song.metronome_volume = 0.0;
    for track in &mut song.tracks {
        (track.notes, track.icon, track.automation_view) = (None, None, None);
        (track.color, track.height) = (None, None);
        (track.collapsed, track.locked) = (false, false);
    }
    serde_json::to_value(song).map_err(|e| e.to_string())
}

/// The files that the sounds of a song are read from. They can change while the
/// song stays the same.
fn files(song: &Value, base: &Path) -> Vec<(PathBuf, Option<(SystemTime, u64)>)> {
    fn texts<'v>(value: &'v Value, found: &mut Vec<&'v str>) {
        match value {
            Value::String(text) if text.contains("file") || text.contains("from") => found.push(text),
            Value::Array(items) => items.iter().for_each(|item| texts(item, found)),
            Value::Object(fields) => fields.values().for_each(|field| texts(field, found)),
            _ => {}
        }
    }
    let mut code = Vec::new();
    texts(song, &mut code);
    let mut paths = Vec::new();
    for text in code {
        let tokens = Lexer::new(text).tokenize();
        for (i, token) in tokens.iter().enumerate() {
            let TokenKind::String(path) = &token.kind else { continue };
            let before = |n: usize| i.checked_sub(n).map(|i| &tokens[i].kind);
            let read = matches!(before(2), Some(TokenKind::Ident(name)) if name == "file");
            if read || matches!(before(1), Some(TokenKind::From)) {
                paths.push(base.join(path));
            }
        }
    }
    paths.sort();
    paths.dedup();
    let stamp = |path: &Path| {
        let about = std::fs::metadata(path).ok()?;
        Some((about.modified().ok()?, about.len()))
    };
    paths.into_iter().map(|path| (path.clone(), stamp(&path))).collect()
}

/// Every stem of a song, by the name it has in the song text. A bus or a group
/// that shares its name with a track gives way to it.
fn stems(session: &Session) -> BTreeMap<String, Source> {
    let mut found = BTreeMap::new();
    for bus in &session.buses {
        found.insert(bus_ident(&bus.name), Source::Bus(bus.name.clone()));
    }
    let idents = session.song_text_idents();
    let named = |group: bool| {
        let tracks = session.tracks.iter().zip(&idents);
        tracks.filter(move |(track, _)| track.is_group == group).map(|(track, (_, ident))| (track.id, ident.clone()))
    };
    for (id, ident) in named(true) {
        let members = session.tracks.iter().filter(|t| !t.is_group && t.group_id == Some(id));
        found.insert(ident, Source::Tracks(members.map(|t| t.id).collect()));
    }
    found.extend(named(false).map(|(id, ident)| (ident, Source::Tracks(vec![id]))));
    found
}

/// How loud the wanted stems are, after their effects and faders. A track that
/// is muted is silent here too.
fn stem_levels(
    render: &MixRender,
    base: &Path,
    stems: &BTreeMap<String, Source>,
    wanted: &Wanted,
) -> Result<BTreeMap<String, Vec<f32>>, String> {
    let wanted: Vec<(&String, &Source)> = stems.iter().filter(|(name, _)| wanted.stems.contains(*name)).collect();
    let strips = render.plan.strip_params(&render.plan.view);
    let any_solo = strips.iter().any(|strip| strip.solo);
    let audible = |id: &u32| {
        let mut strips = render.plan.inputs.iter().zip(&strips);
        strips.any(|((input, _), strip)| input == id && strip_audible(strip, any_solo))
    };
    let level = |source: &Source| -> Result<Vec<f32>, String> {
        let audio = match source {
            Source::Tracks(ids) => {
                // The pass plays every track it is asked for, muted or not.
                let ids: Vec<u32> = ids.iter().copied().filter(audible).collect();
                mixdown::premaster_pass(render, base, &ids)?
            }
            Source::Bus(name) => mixdown::bus_pass(render, base, name)?.unwrap_or_default(),
        };
        Ok(levels(&audio, CHANNELS as usize))
    };
    // Every pass holds a whole song in memory, so not all of them run at once.
    let mut found = BTreeMap::new();
    for some in wanted.chunks(4) {
        let passes: Vec<_> = std::thread::scope(|scope| {
            let runs: Vec<_> = some.iter().map(|(_, source)| scope.spawn(|| level(source))).collect();
            runs.into_iter().map(|run| run.join().unwrap_or_else(|_| Err("a stem render panicked".into()))).collect()
        });
        for ((name, _), levels) in some.iter().zip(passes) {
            found.insert((*name).clone(), levels.map_err(|e| format!("$stem_{name}: {e}"))?);
        }
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lace_import::import_lace_source;
    use std::collections::BTreeSet;

    /// Bars with a bass and bars with bells take turns, and a bus has the bells.
    const SONG: &str = r#"
ctx tempo = 120
ctx time = 4/4
synth tone = sine(@pitch) -> adsr(0.01, 0.1, 0.8, 0.05)
pattern low = { A2:1 >> r:1 }
pattern high = { r:1 >> C5:1 }
track bass { tone plays low }
track church_bells "Church Bells" { tone plays high }
bus hall { inputs: [church_bells] }
section calm { bass:1bars church_bells:1bars }
section drop { bass:1bars church_bells:1bars }
song tide { calm >> drop }
play(tide)
"#;

    fn song() -> Session {
        import_lace_source(SONG, None).unwrap()
    }

    fn wanted(stems: &[&str]) -> Wanted {
        Wanted { fps: 20.0, stems: stems.iter().map(|s| s.to_string()).collect::<BTreeSet<_>>() }
    }

    #[test]
    fn stems_have_the_names_of_the_song_text_and_play_on_their_own() {
        let mut memory = Memory::default();
        let heard = memory.listen(&song(), &wanted(&["bass", "church_bells", "hall"])).unwrap();
        assert_eq!(heard.stems, ["bass", "church_bells", "hall"]);
        let at = |t| heard.signals.sample_at(t).unwrap();
        let (first, second) = (at(1.0), at(3.0));
        assert!(first.rms > 0.3 && second.rms > 0.3, "{first:?}\n{second:?}");
        assert!(first.stems["bass"] > 0.8 && second.stems["bass"] < 0.05);
        for name in ["church_bells", "hall"] {
            assert!(first.stems[name] < 0.05 && second.stems[name] > 0.8, "{name}");
        }
        let names: Vec<_> = sections(&song()).into_iter().map(|s| (s.name, s.start_s, s.end_s)).collect();
        assert_eq!(names, [("calm".to_string(), 0.0, 4.0), ("drop".to_string(), 4.0, 8.0)]);
    }

    #[test]
    fn a_muted_track_is_silent_and_a_group_plays_its_tracks() {
        let mut song = song();
        song.tracks[0].muted = true;
        let group = crate::session::Track { id: 90, name: "All of it".into(), is_group: true, ..song.tracks[0].clone() };
        let group = crate::session::Track { muted: false, clips: Vec::new(), ..group };
        song.tracks.iter_mut().for_each(|t| t.group_id = Some(90));
        song.tracks.push(group);
        let heard = Memory::default().listen(&song, &wanted(&["bass", "all_of_it"])).unwrap();
        let at = |t| heard.signals.sample_at(t).unwrap().stems;
        assert_eq!(at(1.0)["bass"], 0.0);
        assert!(at(1.0)["all_of_it"] < 0.05 && at(3.0)["all_of_it"] > 0.8);
    }

    #[test]
    fn a_song_is_rendered_again_only_when_it_sounds_different() {
        let signals = SongSignals::default();
        let mut memory = signals.0.lock().unwrap();
        let mut song = song();
        let first = memory.listen(&song, &wanted(&["bass"])).unwrap();
        song.title = Some("Another title".into());
        song.tracks[0].notes = Some("Too loud?".into());
        // Neither of these can be heard, and the third one does not exist.
        let again = memory.listen(&song, &wanted(&["bass", "ba"])).unwrap();
        assert!(Arc::ptr_eq(&first.signals, &again.signals));
        assert_eq!(memory.renders, 1);

        let looks: [(&str, fn(&mut crate::session::Track)); 4] = [
            ("color", |track| track.color = Some("#ff8800".into())),
            ("height", |track| track.height = Some(120.0)),
            ("collapsed", |track| track.collapsed = true),
            ("locked", |track| track.locked = true),
        ];
        for (name, change) in looks {
            change(&mut song.tracks[0]);
            let again = memory.listen(&song, &wanted(&["bass"])).unwrap();
            assert!(Arc::ptr_eq(&first.signals, &again.signals), "{name}");
            assert_eq!(memory.renders, 1, "{name}");
        }

        song.tracks[0].muted = true;
        let muted = memory.listen(&song, &wanted(&["bass"])).unwrap();
        assert_eq!(memory.renders, 2);
        assert_ne!(first.signals.frames, muted.signals.frames);
        memory.listen(&song, &wanted(&[])).unwrap();
        assert_eq!(memory.renders, 3);
    }

    #[test]
    fn a_recording_that_changes_on_disk_is_heard_again() {
        let dir = tempfile::tempdir().unwrap();
        let wav = dir.path().join("take.wav");
        let save = |frames: usize| lovelace::write_wav(&wav, &vec![0.4; frames], 44_100, 1).unwrap();
        save(22_050);
        let mut song = song();
        song.tracks[0].clips[0].pattern_id = None;
        song.tracks[0].clips[0].audio = Some(format!("file(\"{}\")", wav.display()));
        let found = files(&sound_of(&song).unwrap(), dir.path());
        assert!(found.iter().any(|(path, stamp)| *path == wav && stamp.is_some()), "{found:?}");
        let mut memory = Memory::default();
        memory.listen(&song, &wanted(&[])).unwrap();
        save(44_100);
        memory.listen(&song, &wanted(&[])).unwrap();
        assert_eq!(memory.renders, 2);
    }

    #[test]
    fn an_empty_song_has_nothing_to_listen_to() {
        let mut song = song();
        song.tracks.clear();
        assert!(SongSignals::default().of(&song).is_none());
    }
}
