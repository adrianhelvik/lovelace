//! Ducks that listen to one pad of a kit, such as the kick of a drum kit.
//!
//! The song text writes such a duck as `trigger: phrase_lane_3[C2]`, and the
//! engine taps the pad inside the kit. The app plays a song in two halves,
//! though: each track renders alone into a stem, and a mix program adds the
//! buses, sends and ducks. A pad is mixed inside its track's stem, so the mix
//! program cannot hear it on its own.
//!
//! [`with_pad_cues`] gives the mix a *cue* for each pad a duck listens to: a
//! hidden track that plays the trigger track's notes through a kit with only
//! that pad, after the pad's level and pan, and without the track's effects.
//! The cue feeds a bus of its own and the duck listens to that bus. The
//! mixer turns that bus all the way down at the master, so the cue is heard
//! only by the duck.

use std::collections::HashMap;

use crate::kit::{self, Pad};
use crate::session::{Bus, Duck, InstrumentDefinition, Pattern, Session, Track};

/// The start of the name of every cue bus.
pub const CUE_BUS_PREFIX: &str = "pad_cue_";

/// A sound with no pads. A cue for a sound that is not a kit plays it, so
/// the cue is silent.
const NO_PADS: &str = "kit {}";

/// One hidden track that plays one pad of a track, for a duck to hear.
#[derive(Debug, Clone, PartialEq)]
pub struct PadCue {
    /// The id of the hidden track.
    pub id: u32,
    /// The track whose pad the cue plays.
    pub track_id: u32,
    pub pitch: u8,
}

/// The tracks a duck end means: the track with that `t_<id>` or that name, or
/// the tracks that are inputs of the bus with that name.
fn tracks_of_end<'a>(session: &'a Session, name: &str) -> Vec<&'a Track> {
    if let Some(bus) = session.buses.iter().find(|b| b.name == name) {
        return session.tracks.iter().filter(|t| !t.is_group && bus.inputs.contains(&t.id)).collect();
    }
    let by_ident = session.tracks.iter().find(|t| !t.is_group && name == format!("t_{}", t.id));
    let by_name = || session.tracks.iter().find(|t| !t.is_group && t.name == name);
    by_ident.or_else(by_name).into_iter().collect()
}

/// The track a duck's trigger end means, when it is one track.
pub fn trigger_track<'a>(session: &'a Session, duck: &Duck) -> Option<&'a Track> {
    match tracks_of_end(session, &duck.trigger).as_slice() {
        [track] if session.buses.iter().all(|b| b.name != duck.trigger) => Some(track),
        _ => None,
    }
}

/// Every sound expression `track` plays: its own, and the sounds of the
/// phrases it places.
fn sounds_of<'a>(session: &'a Session, track: &'a Track) -> impl Iterator<Item = &'a str> {
    let placed = track.clips.iter().filter_map(move |clip| {
        let pattern = session.patterns.iter().find(|p| Some(p.id) == clip.pattern_id)?;
        let instrument = session.instruments.iter().find(|i| Some(i.id) == pattern.instrument_id)?;
        Some(instrument.expression.as_str())
    });
    std::iter::once(track.instrument.as_str()).chain(placed)
}

/// The pads of the first kit `track` plays, in pitch order.
pub fn track_pads(session: &Session, track: &Track) -> Option<Vec<Pad>> {
    sounds_of(session, track).find_map(kit::pads)
}

/// The words for a duck's trigger: "Drums · Kick" for a pad of a track,
/// "drum_bus · C2" for a pad of a bus, else the track or bus name.
pub fn trigger_label(session: &Session, duck: &Duck) -> String {
    let track = trigger_track(session, duck);
    let end = track.map_or_else(|| duck.trigger.clone(), |t| t.name.clone());
    let Some(pitch) = duck.trigger_pad else { return end };
    let pad = track
        .and_then(|t| track_pads(session, t))
        .and_then(|pads| pads.into_iter().find(|p| p.pitch == pitch))
        .map_or_else(|| lovelace::drums::pitch_name(pitch), |p| p.label());
    format!("{end} · {pad}")
}

/// The words for the pad a cue plays: "Drums · Kick".
pub fn cue_label(session: &Session, cue: &PadCue) -> String {
    let Some(track) = session.tracks.iter().find(|t| t.id == cue.track_id) else {
        return lovelace::drums::pitch_name(cue.pitch);
    };
    let pad = track_pads(session, track)
        .and_then(|pads| pads.into_iter().find(|p| p.pitch == cue.pitch))
        .map_or_else(|| lovelace::drums::pitch_name(cue.pitch), |p| p.label());
    format!("{} · {pad}", track.name)
}

/// `session` with a cue for every pad a duck listens to, and those ducks
/// listening to their cue's bus. Returns the cues. A session with no pad
/// duck comes back unchanged.
pub fn with_pad_cues(session: &Session) -> (Session, Vec<PadCue>) {
    let mut out = session.clone();
    let mut cues: Vec<PadCue> = Vec::new();
    if session.ducks.iter().all(|d| d.trigger_pad.is_none()) {
        return (out, cues);
    }
    let mut next_track = session.tracks.iter().map(|t| t.id).max().unwrap_or(0);
    let mut next_bus = session.buses.iter().map(|b| b.id).max().unwrap_or(0);
    let mut next_pattern = session.patterns.iter().map(|p| p.id).max().unwrap_or(0);
    let mut next_instrument = session.instruments.iter().map(|i| i.id).max().unwrap_or(0);
    // One bus per trigger end and pad, shared by the ducks that listen to it.
    let mut buses: HashMap<(String, u8), String> = HashMap::new();

    for duck in &mut out.ducks {
        let Some(pitch) = duck.trigger_pad else { continue };
        let key = (duck.trigger.clone(), pitch);
        // The duck now listens to a bus of the cue, so it is written from its
        // fields, after the buses, and not from the text it was imported from.
        if let Some(source) = duck.source.take() {
            out.preserved.regions.retain(|r| !(r.kind == crate::session::PreservedKind::Duck && r.source == source));
        }
        duck.modified = true;
        if let Some(bus) = buses.get(&key) {
            duck.trigger = bus.clone();
            duck.trigger_pad = None;
            continue;
        }
        let mut name = format!("{CUE_BUS_PREFIX}{}", buses.len() + 1);
        while session.buses.iter().any(|b| b.name == name) {
            name.push('_');
        }
        let mut inputs = Vec::new();
        for track in tracks_of_end(session, &duck.trigger) {
            let id = match cues.iter().find(|c| c.track_id == track.id && c.pitch == pitch) {
                Some(cue) => cue.id,
                None => {
                    next_track += 1;
                    let mut cue = track.clone();
                    cue.id = next_track;
                    cue.name = format!("{name}_{}", track.id);
                    cue.instrument = kit::only_pad(&track.instrument, pitch).unwrap_or_else(|| NO_PADS.into());
                    cue.source_synth = None;
                    cue.effects.clear();
                    cue.effect_chain_id = None;
                    cue.fx_bypass = false;
                    cue.sends.clear();
                    cue.automation.clear();
                    cue.volume = 1.0;
                    cue.pan = 0.0;
                    cue.muted = false;
                    cue.solo = false;
                    cue.solo_defeat = false;
                    cue.group_id = None;
                    // A phrase's own sound becomes a copy with only the pad.
                    let mut copies: HashMap<u32, u32> = HashMap::new();
                    for clip in &mut cue.clips {
                        let Some(pattern) = session.patterns.iter().find(|p| Some(p.id) == clip.pattern_id) else { continue };
                        let Some(sound) = session.instruments.iter().find(|i| Some(i.id) == pattern.instrument_id) else { continue };
                        let copy = *copies.entry(pattern.id).or_insert_with(|| {
                            next_instrument += 1;
                            next_pattern += 1;
                            out.instruments.push(InstrumentDefinition {
                                id: next_instrument,
                                expression: kit::only_pad(&sound.expression, pitch).unwrap_or_else(|| NO_PADS.into()),
                                ..sound.clone()
                            });
                            out.patterns.push(Pattern { id: next_pattern, instrument_id: Some(next_instrument), ..pattern.clone() });
                            next_pattern
                        });
                        clip.pattern_id = Some(copy);
                    }
                    // A section that transposes the track transposes its cue,
                    // so the notes still pick the pad.
                    for section in &mut out.sections {
                        if let Some(o) = section.track_overrides.get(&track.id).cloned() {
                            section.track_overrides.insert(cue.id, crate::session::SectionTransforms { volume: None, pan: None, ..o });
                        }
                    }
                    out.tracks.push(cue);
                    cues.push(PadCue { id: next_track, track_id: track.id, pitch });
                    next_track
                }
            };
            inputs.push(id);
        }
        next_bus += 1;
        out.buses.push(Bus { id: next_bus, name: name.clone(), inputs, effects: Vec::new(), source: None, modified: true });
        buses.insert(key, name.clone());
        duck.trigger = name;
        duck.trigger_pad = None;
    }
    (out, cues)
}

/// The cue buses of a session that [`with_pad_cues`] returned: the buses it
/// has and `session` has not.
pub fn cue_buses(session: &Session, with_cues: &Session) -> Vec<String> {
    with_cues.buses.iter().filter(|b| session.buses.iter().all(|o| o.name != b.name)).map(|b| b.name.clone()).collect()
}

/// The mixer settings of a cue's strip: unity, centred, and heard while the
/// track it listens to is heard, so a muted kit ducks nothing, as in the
/// song text, where a muted track does not play.
pub fn cue_strip(track: &lovelace::audio::mixer::StripParams) -> lovelace::audio::mixer::StripParams {
    lovelace::audio::mixer::StripParams {
        mute: track.mute,
        solo: track.solo,
        solo_defeat: track.solo_defeat,
        ..Default::default()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::mixdown::tests::{session, track};

    /// The kit of the tests: a kick on C2, and a hat on F#2 loud enough to
    /// cross the duck's threshold.
    pub(crate) const KIT: &str = "kit {\n  C2: pad(\"Kick\", kick(0.72)),\n  F#2: pad(\"Closed hat\", hat(0.05), level: 6db),\n}";

    /// 120 BPM: a kick on every beat and a hat between, on track 1 "Drums".
    /// A held tone on track 2 "Tone", ducked by track 1, by its kick pad when
    /// `pad` is given.
    pub(crate) fn kit_duck_song(pad: Option<u8>) -> Session {
        let hits: Vec<serde_json::Value> = (0..4)
            .flat_map(|beat| {
                let beat = beat as f64;
                [
                    serde_json::json!({ "pitch": 36, "start_beats": beat, "length_beats": 0.25, "velocity": 0.9 }),
                    serde_json::json!({ "pitch": 42, "start_beats": beat + 0.5, "length_beats": 0.25, "velocity": 0.9 }),
                ]
            })
            .collect();
        let mut drums = track(1, KIT, serde_json::Value::Array(hits));
        drums.name = "Drums".into();
        let mut tone = track(2, "sine(@pitch) -> adsr(0.005, 0.1, 1, 0.1)", serde_json::json!([{ "pitch": 57, "start_beats": 0.0, "length_beats": 4.0, "velocity": 0.8 }]));
        tone.name = "Tone".into();
        let mut s = session(vec![drums, tone]);
        s.bpm = 120.0;
        s.ducks = vec![Duck {
            trigger: "t_1".into(),
            trigger_pad: pad,
            target: "t_2".into(),
            amount_db: -12.0,
            attack_ms: Some(1.0),
            release_ms: Some(40.0),
            source: None,
            modified: true,
        }];
        s
    }

    const SR: f64 = crate::audio::SAMPLE_RATE as f64;
    const BEAT: f64 = 0.5;

    /// Interleaved stereo to mono.
    fn mono(samples: &[f32]) -> Vec<f32> {
        samples.chunks(2).map(|f| 0.5 * (f[0] + f[1])).collect()
    }

    /// The tone as the bounce plays it: the bounce less the bounce with the
    /// tone's fader at zero.
    fn tone_alone(s: &Session) -> Vec<f32> {
        let render = |s: &Session| crate::mixdown::render_mix(s, &std::env::temp_dir(), None).expect("bounce");
        let mut silent = s.clone();
        silent.tracks[1].volume = 0.0;
        mono(&render(s)).iter().zip(mono(&render(&silent))).map(|(a, b)| a - b).collect()
    }

    fn rms(samples: &[f32]) -> f64 {
        (samples.iter().map(|s| (*s as f64).powi(2)).sum::<f64>() / samples.len().max(1) as f64).sqrt()
    }

    /// How deep `ducked` dips below `dry` in the 60 ms after `at` seconds, in
    /// dB, measured against the 10 ms before.
    fn dip_after(dry: &[f32], ducked: &[f32], at: f64) -> f64 {
        let gain = |r: std::ops::Range<usize>| rms(&ducked[r.clone()]) / rms(&dry[r]);
        let window = (0.003 * SR) as usize;
        let start = (at * SR) as usize;
        let before = gain(start - (0.01 * SR) as usize..start);
        let deepest = (0..20).map(|w| gain(start + w * window..start + (w + 1) * window)).fold(f64::INFINITY, f64::min);
        20.0 * (before / deepest).log10()
    }

    /// The dips after the kicks and after the hats, from the second beat on.
    pub(crate) fn kick_and_hat_dips(dry: &[f32], ducked: &[f32]) -> (Vec<f64>, Vec<f64>) {
        let kicks = (1..4).map(|b| dip_after(dry, ducked, b as f64 * BEAT)).collect();
        let hats = (1..4).map(|b| dip_after(dry, ducked, b as f64 * BEAT + BEAT / 2.0)).collect();
        (kicks, hats)
    }

    fn least(v: &[f64]) -> f64 {
        v.iter().copied().fold(f64::INFINITY, f64::min)
    }

    fn most(v: &[f64]) -> f64 {
        v.iter().copied().fold(f64::NEG_INFINITY, f64::max)
    }

    fn no_duck() -> Session {
        let mut s = kit_duck_song(None);
        s.ducks.clear();
        s
    }

    #[test]
    fn the_bounce_dips_the_tone_on_the_kick_pad_and_not_on_the_hat() {
        let (kicks, hats) = kick_and_hat_dips(&tone_alone(&no_duck()), &tone_alone(&kit_duck_song(Some(36))));
        assert!(least(&kicks) > 6.0, "the tone dips by {kicks:.1?} dB after the kicks, want more than 6 dB");
        assert!(most(&hats) < 0.5, "the tone dips by {hats:.2?} dB after the hats, want less than 0.5 dB");
    }

    #[test]
    fn the_bounce_dips_on_the_hats_too_when_the_whole_kit_track_ducks() {
        let (kicks, hats) = kick_and_hat_dips(&tone_alone(&no_duck()), &tone_alone(&kit_duck_song(None)));
        assert!(least(&kicks) > 6.0, "the tone dips by {kicks:.1?} dB after the kicks, want more than 6 dB");
        assert!(least(&hats) > 1.2, "the tone dips by {hats:.1?} dB after the hats, want more than 1.2 dB");
    }

    #[test]
    fn the_cue_is_heard_only_by_the_duck() {
        // The pad duck at 0 dB changes nothing, so its bounce is the bounce
        // with no duck, sample for sample, when the cue does not reach the
        // master.
        let mut flat = kit_duck_song(Some(36));
        flat.ducks[0].amount_db = 0.0;
        let render = |s: &Session| crate::mixdown::render_mix(s, &std::env::temp_dir(), None).expect("bounce");
        let (with_cue, without) = (render(&flat), render(&no_duck()));
        let worst = with_cue.iter().zip(&without).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
        assert!(worst < 1e-6, "the cue adds {worst} to the mix");
    }

    #[test]
    fn a_muted_kit_track_ducks_nothing() {
        let mut muted = kit_duck_song(Some(36));
        muted.tracks[0].muted = true;
        let (kicks, _) = kick_and_hat_dips(&tone_alone(&no_duck()), &tone_alone(&muted));
        assert!(most(&kicks) < 0.5, "a muted kit dips the tone by {kicks:.2?} dB");
    }

    #[test]
    fn the_song_text_dips_like_the_bounce() {
        // The exported `.lace`, rendered by the engine, with the kit's lane
        // bus turned down at the master so only the tone is heard. The song
        // to compare with keeps the duck at 0 dB, so it has the same buses.
        let tone_only = |s: &Session| {
            let lace = s.to_lace().expect("emit");
            let lace = lace.replace("play(daw_session)", "master { mix [phrase_lane_1: -120db, phrase_lane_2: 0db] }\nplay(daw_session)");
            let config = lovelace::RenderConfig { sample_rate: SR, duration_seconds: 2.2, channels: 2, rng_seed: Some(1) };
            mono(&lovelace::render_to_samples_capped(&lace, &config).unwrap_or_else(|e| panic!("{e}\n{lace}")))
        };
        let mut flat = kit_duck_song(Some(36));
        flat.ducks[0].amount_db = 0.0;
        let (kicks, hats) = kick_and_hat_dips(&tone_only(&flat), &tone_only(&kit_duck_song(Some(36))));
        assert!(least(&kicks) > 6.0 && most(&hats) < 0.5, "kicks {kicks:.1?} dB, hats {hats:.2?} dB");
    }

    /// The kit song with the kick pad mixed at `kick_db` inside the kit.
    fn kick_at(kick_db: f64, pad: Option<u8>) -> Session {
        let mut s = kit_duck_song(pad);
        let kit = KIT.replace("kick(0.72))", &format!("kick(0.72), level: {kick_db}db)"));
        assert_ne!(kit, KIT, "the kick pad takes a level");
        s.tracks[0].instrument = kit;
        s
    }

    /// The deepest and the shallowest kick dip across `songs`, which differ
    /// only in how loud the trigger is.
    fn kick_dips_across(songs: &[(String, Session)]) -> Vec<(String, f64)> {
        let dry = tone_alone(&no_duck());
        songs
            .iter()
            .map(|(label, s)| {
                let (kicks, _) = kick_and_hat_dips(&dry, &tone_alone(s));
                (label.clone(), least(&kicks))
            })
            .collect()
    }

    /// The −12 dB duck dips the tone by about as much whatever the level of
    /// the kick pad it listens to.
    #[test]
    fn the_pad_duck_dips_as_deep_at_any_pad_level() {
        let levels = [6.0, 0.0, -6.0, -12.0, -18.0, -24.0, -30.0];
        let songs: Vec<_> = levels.iter().map(|&db| (format!("kick pad at {db} dB"), kick_at(db, Some(36)))).collect();
        let dips = kick_dips_across(&songs);
        let reference = dips[1].1;
        assert!(reference > 8.0, "at 0 dB the tone dips by {reference:.1} dB, want more than 8 dB");
        for (label, dip) in &dips {
            assert!((dip - reference).abs() < 1.5, "{label}: the tone dips by {dip:.1} dB, at 0 dB by {reference:.1} dB\n{dips:.1?}");
        }
    }

    /// A trigger that plays nothing ducks nothing, however loud its pad.
    #[test]
    fn a_silent_trigger_ducks_nothing_at_any_level() {
        for db in [6.0, -24.0] {
            let mut muted = kick_at(db, Some(36));
            muted.tracks[0].muted = true;
            let mut empty = kick_at(db, Some(36));
            for clip in &mut empty.tracks[0].clips {
                clip.notes.clear();
            }
            for (label, s) in [("muted", muted), ("no notes", empty)] {
                let (kicks, _) = kick_and_hat_dips(&tone_alone(&no_duck()), &tone_alone(&s));
                assert!(most(&kicks) < 0.5, "{label} at {db} dB: the tone dips by {kicks:.2?} dB");
            }
        }
    }

    /// A duck on the whole kit track dips as deep whether the track's fader
    /// is up or down.
    #[test]
    fn the_track_duck_dips_as_deep_at_any_track_volume() {
        let mut songs = Vec::new();
        for db in [6.0, 0.0, -12.0, -24.0, -30.0] {
            let mut s = kit_duck_song(None);
            s.tracks[0].volume = 10f64.powf(db / 20.0) as _;
            songs.push((format!("track at {db} dB"), s));
        }
        let dips = kick_dips_across(&songs);
        let reference = dips[1].1;
        assert!(reference > 8.0, "at 0 dB the tone dips by {reference:.1} dB, want more than 8 dB");
        for (label, dip) in &dips {
            assert!((dip - reference).abs() < 1.5, "{label}: the tone dips by {dip:.1} dB, at 0 dB by {reference:.1} dB\n{dips:.1?}");
        }
    }

    #[test]
    fn the_song_text_dips_as_deep_with_a_quiet_kick_pad() {
        let tone_only = |s: &Session| {
            let lace = s.to_lace().expect("emit");
            let lace = lace.replace("play(daw_session)", "master { mix [phrase_lane_1: -120db, phrase_lane_2: 0db] }\nplay(daw_session)");
            let config = lovelace::RenderConfig { sample_rate: SR, duration_seconds: 2.2, channels: 2, rng_seed: Some(1) };
            mono(&lovelace::render_to_samples_capped(&lace, &config).unwrap_or_else(|e| panic!("{e}\n{lace}")))
        };
        let dips = |db: f64| {
            let mut flat = kick_at(db, Some(36));
            flat.ducks[0].amount_db = 0.0;
            least(&kick_and_hat_dips(&tone_only(&flat), &tone_only(&kick_at(db, Some(36)))).0)
        };
        let (loud, quiet) = (dips(0.0), dips(-24.0));
        assert!(loud > 8.0 && (loud - quiet).abs() < 1.5, "the tone dips by {loud:.1} dB at 0 dB and {quiet:.1} dB at -24 dB");
    }

    #[test]
    fn the_song_text_keeps_the_pad_through_an_import() {
        let lace = kit_duck_song(Some(36)).to_lace().expect("emit");
        assert!(lace.contains("trigger: phrase_lane_1[C2]"), "the duck writes its pad:\n{lace}");
        let dir = std::env::temp_dir().join(format!("lovelace_pad_duck_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("song.lace");
        std::fs::write(&path, &lace).unwrap();
        let imported = crate::lace_import::import_lace_file(&path).expect("import");
        let _ = std::fs::remove_dir_all(&dir);
        let duck = &imported.ducks[0];
        assert_eq!(duck.trigger_pad, Some(36), "the pad is read back");
        let drums = imported.tracks.iter().find(|t| t.instrument == KIT).expect("the kit track");
        assert_eq!(tracks_of_end(&imported, &duck.trigger).iter().map(|t| t.id).collect::<Vec<_>>(), vec![drums.id], "the trigger still reaches the kit track");
        // The first import writes the song in the importer's own form. From
        // then on an import and an export give the same text.
        let again = imported.to_lace().expect("emit again");
        assert!(again.contains("trigger: phrase_lane_1[C2]"), "the duck keeps its pad:\n{again}");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&path, &again).unwrap();
        let twice = crate::lace_import::import_lace_file(&path).expect("import again");
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(twice.to_lace().expect("emit a third time"), again, "import and export settle on one text");
        // The imported song still ducks on the kick only.
        let (kicks, hats) = kick_and_hat_dips(&tone_alone(&{
            let mut s = imported.clone();
            s.ducks.clear();
            s
        }), &tone_alone(&imported));
        assert!(least(&kicks) > 6.0 && most(&hats) < 0.5, "after the import: kicks {kicks:.1?} dB, hats {hats:.2?} dB");
    }

    #[test]
    fn a_saved_project_keeps_the_pad() {
        let s = kit_duck_song(Some(36));
        let json = serde_json::to_string(&s).expect("save");
        let back: Session = serde_json::from_str(&json).expect("load");
        assert_eq!(back.ducks[0].trigger_pad, Some(36));
        // A duck without a pad is written without the field.
        let plain = serde_json::to_value(&kit_duck_song(None).ducks[0]).unwrap();
        assert!(plain.get("trigger_pad").is_none(), "{plain}");
    }

    #[test]
    fn the_trigger_reads_as_the_track_and_the_pad() {
        let s = kit_duck_song(Some(36));
        assert_eq!(trigger_label(&s, &s.ducks[0]), "Drums · Kick");
        let mut by_pitch = s.clone();
        by_pitch.ducks[0].trigger_pad = Some(42);
        assert_eq!(trigger_label(&by_pitch, &by_pitch.ducks[0]), "Drums · Closed hat");
        assert_eq!(trigger_label(&kit_duck_song(None), &kit_duck_song(None).ducks[0]), "Drums");
    }
}
