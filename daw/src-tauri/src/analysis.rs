//! The mix analysis of a session, rendered the way the app plays it.
//!
//! The mix is [`mixdown::render_mix`]: every track as a stem engine, then the
//! mixer with its faders, buses, sends, ducks and the master chain. The
//! analysis itself is `lovelace::analysis`.
//!
//! ## What a stem contains
//!
//! A stem is one track's sound as it arrives at the master chain: its
//! instrument, clips and insert effects, its fader, pan and automation, its
//! sends and the buses it feeds, the ducks that act on it, and the master
//! fader. The master effects and the final soft clip are left out. So with no
//! master effects and no shared bus processing, the stems add up to the mix.
//!
//! A duck needs its trigger to play. For a track that a duck turns down, the
//! stem is the pre-master render of the track together with the duck's
//! trigger tracks, less the pre-master render of the trigger tracks alone.
//! That leaves the track as it sounds in the mix, ducked, without the
//! trigger's sound. The subtraction is exact unless the trigger and the
//! track pass through the same non-linear stage (a compressor on a bus both
//! feed). The same track rendered without its triggers is the unducked
//! version, which the duck measurement compares against.
//!
//! A duck that listens to one pad of a kit is triggered by the pad's cue (see
//! [`crate::pad_duck`]). The cue is not a stem of the report. Its own render
//! is the trigger the duck measurement reads, named like "Drums · Kick".
//!
//! A track that feeds a bus with a compressor is heard through that
//! compressor as if it played alone on the bus.

use std::collections::{BTreeSet, HashMap};

use lovelace::analysis::{self, Audio, DuckInput, Input, Options, Profile, Report, SectionSpan, Stem, TimeGrid};

use crate::audio::{CHANNELS, SAMPLE_RATE};
use crate::mixdown;
use crate::session::Session;
use crate::tempo_map::TempoMap;

/// How to analyse a session.
#[derive(Clone, Debug, Default)]
pub struct Request {
    /// A profile id from `profiles.json`. Default `streaming`.
    pub profile: Option<String>,
    /// An audio file (WAV or MP3) to compare against. It is read at its own
    /// sample rate: the analysis compares spectra and loudness, which need
    /// no resampling.
    pub reference_path: Option<String>,
    pub stems: bool,
    pub low_end_crossover_hz: Option<f64>,
}

/// For every track a duck turns down, the tracks that trigger it. A duck on
/// one pad of a kit is triggered by that pad's cue in `cues`.
pub fn duck_triggers(session: &Session, cues: &[crate::pad_duck::PadCue]) -> HashMap<u32, Vec<u32>> {
    let audible: Vec<&crate::session::Track> = session.tracks.iter().filter(|t| !t.is_group).collect();
    let resolve = |name: &str| -> Vec<u32> {
        if let Some(bus) = session.buses.iter().find(|b| b.name == name) {
            return audible
                .iter()
                .filter(|t| bus.inputs.contains(&t.id) || t.group_id.is_some_and(|g| bus.inputs.contains(&g)))
                .map(|t| t.id)
                .collect();
        }
        audible
            .iter()
            .filter(|t| {
                let ident = format!("t_{}", t.id);
                name == ident || name.starts_with(&format!("{ident}_")) || t.name == name
            })
            .map(|t| t.id)
            .collect()
    };
    let mut out: HashMap<u32, Vec<u32>> = HashMap::new();
    for duck in &session.ducks {
        let mut triggers = resolve(&duck.trigger);
        if let Some(pitch) = duck.trigger_pad {
            triggers = cues.iter().filter(|c| c.pitch == pitch && triggers.contains(&c.track_id)).map(|c| c.id).collect();
        }
        for target in resolve(&duck.target) {
            let entry = out.entry(target).or_default();
            for &t in &triggers {
                if t != target && !entry.contains(&t) {
                    entry.push(t);
                }
            }
        }
    }
    // A follower on an effect hears the track or bus it follows, so every
    // track whose sound passes through that effect has it as a trigger.
    let followed = |effects: &[crate::session::EffectSpec]| -> Vec<u32> {
        effects
            .iter()
            .filter(|e| e.enabled)
            .flat_map(|e| &e.modulators)
            .flat_map(|m| match &m.source {
                crate::modulators::ModSource::Follow { track: Some(id), .. } => vec![*id],
                crate::modulators::ModSource::Follow { bus: Some(bus), .. } => resolve(bus),
                _ => Vec::new(),
            })
            .collect()
    };
    let mut add = |target: u32, triggers: &[u32]| {
        let entry = out.entry(target).or_default();
        for &t in triggers {
            if t != target && !entry.contains(&t) {
                entry.push(t);
            }
        }
    };
    let master = if session.master_fx_bypass { Vec::new() } else { followed(&session.master_effects) };
    for track in &audible {
        if !track.fx_bypass {
            add(track.id, &followed(session.track_effects(track)));
        }
        add(track.id, &master);
    }
    for bus in &session.buses {
        let triggers = followed(&bus.effects);
        for target in resolve(&bus.name) {
            add(target, &triggers);
        }
    }
    out.retain(|_, triggers| !triggers.is_empty());
    out
}

/// One track's stem. See the module docs.
pub struct RenderedStem {
    pub track_id: u32,
    pub name: String,
    pub audio: Vec<f32>,
    /// The track without the ducks that act on it, when there are any.
    pub unducked: Option<Vec<f32>>,
    pub triggers: Vec<u32>,
}

/// The mix as the app plays it, and the stems when asked for.
pub struct Rendered {
    pub mix: Vec<f32>,
    pub stems: Vec<RenderedStem>,
    /// The pad cues that trigger ducks: the id of the track whose pad the cue
    /// plays, and the cue's own render. They are not stems of the report.
    pub cues: Vec<(u32, RenderedStem)>,
    /// Every compressor, limiter, multiband and clipper in the master chain,
    /// the buses and the tracks, as the report reads them.
    pub gain_reduction: Vec<lovelace::analysis::GainReductionSeries>,
}

/// The report's gain-reduction series from the meters of one render, with a
/// track's own effects labelled by the track's name. A track's effects sit
/// in its stem engine, or in its phrase-lane bus in the mix program.
fn gain_series(session: &Session, render: &mixdown::MixRender) -> Vec<lovelace::analysis::GainReductionSeries> {
    use lovelace::analysis::gain::{from_owned, Owner};
    use lovelace::analysis::GainStage;
    use lovelace::audio::meter::ChainPlace;
    use mixdown::ChainOwner;
    let map = mixdown::EffectMap::of(session);
    let owner = |owner: ChainOwner| match owner {
        ChainOwner::Master => Owner { stage: GainStage::Master, name: "Master".into(), track_id: None },
        ChainOwner::Bus { name, .. } => Owner { stage: GainStage::Bus, name, track_id: None },
        ChainOwner::Track(id) => Owner {
            stage: GainStage::Track,
            name: session.tracks.iter().find(|t| t.id == id).map_or(format!("Track {id}"), |t| t.name.clone()),
            track_id: Some(id as u64),
        },
    };
    let map = &map;
    from_owned(render.gain.iter().flat_map(|(source, series)| {
        series.iter().filter_map(move |s| {
            // A track's stem chain is chain 0, its phrase-lane bus chain 1.
            let chain = usize::from(matches!(s.place, ChainPlace::Bus(_)));
            map.owner(*source, &s.place).map(|o| (owner(o), chain, s))
        })
    }))
}

/// Display names, made unique by adding the track id to a repeated name.
fn stem_names(session: &Session, ids: &[u32]) -> HashMap<u32, String> {
    let name_of = |id: u32| session.tracks.iter().find(|t| t.id == id).map_or(format!("Track {id}"), |t| t.name.clone());
    let mut count: HashMap<String, usize> = HashMap::new();
    for &id in ids {
        *count.entry(name_of(id)).or_default() += 1;
    }
    ids.iter()
        .map(|&id| {
            let name = name_of(id);
            let name = if count[&name] > 1 { format!("{name} ({id})") } else { name };
            (id, name)
        })
        .collect()
}

pub fn render(session: &Session, base: &std::path::Path, stems: bool) -> Result<Rendered, String> {
    let render = mixdown::render_mix_keeping_tracks(session, base, None, stems, true)?;
    let gain_reduction = gain_series(session, &render);
    if !stems {
        return Ok(Rendered { mix: render.mix, stems: Vec::new(), cues: Vec::new(), gain_reduction });
    }
    let cues = render.plan.cues.clone();
    let all: Vec<u32> = render.plan.inputs.iter().map(|(id, _)| *id).collect();
    let ids: Vec<u32> = all.iter().copied().filter(|id| cues.iter().all(|c| c.id != *id)).collect();
    let triggers = duck_triggers(session, &cues);
    // Every set of audible strips that a stem needs, rendered once each.
    let mut sets: BTreeSet<Vec<u32>> = BTreeSet::new();
    for &id in &ids {
        sets.insert(vec![id]);
        if let Some(t) = triggers.get(&id) {
            let mut with: Vec<u32> = t.iter().copied().filter(|x| all.contains(x)).collect();
            if with.is_empty() {
                continue;
            }
            with.sort();
            sets.insert(with.clone());
            with.push(id);
            with.sort();
            sets.insert(with);
        }
    }
    let sets: Vec<Vec<u32>> = sets.into_iter().collect();
    let passes: Vec<Result<Vec<f32>, String>> = std::thread::scope(|scope| {
        let handles: Vec<_> = sets.iter().map(|set| scope.spawn(|| mixdown::premaster_pass(&render, base, set))).collect();
        handles.into_iter().map(|h| h.join().unwrap_or_else(|_| Err("a stem render panicked".into()))).collect()
    });
    let mut by_set: HashMap<Vec<u32>, Vec<f32>> = HashMap::new();
    for (set, pass) in sets.into_iter().zip(passes) {
        by_set.insert(set, pass?);
    }
    let names = stem_names(session, &ids);
    let mut out = Vec::new();
    for &id in &ids {
        let alone = by_set[&vec![id]].clone();
        let trig: Vec<u32> = triggers.get(&id).map(|t| t.iter().copied().filter(|x| all.contains(x)).collect()).unwrap_or_default();
        let stem = if trig.is_empty() {
            RenderedStem { track_id: id, name: names[&id].clone(), audio: alone, unducked: None, triggers: trig }
        } else {
            let mut t_sorted = trig.clone();
            t_sorted.sort();
            let mut with = t_sorted.clone();
            with.push(id);
            with.sort();
            let audio: Vec<f32> = by_set[&with].iter().zip(&by_set[&t_sorted]).map(|(a, b)| a - b).collect();
            RenderedStem { track_id: id, name: names[&id].clone(), audio, unducked: Some(alone), triggers: trig }
        };
        out.push(stem);
    }
    // A cue is heard only by its duck, so its render is the stem it sends
    // into the mixer.
    let cues = cues
        .iter()
        .filter_map(|cue| {
            let index = all.iter().position(|id| *id == cue.id)?;
            let stem = RenderedStem {
                track_id: cue.id,
                name: crate::pad_duck::cue_label(session, cue),
                audio: render.tracks.get(index)?.clone(),
                unducked: None,
                triggers: Vec::new(),
            };
            Some((cue.track_id, stem))
        })
        .collect();
    Ok(Rendered { mix: render.mix, stems: out, cues, gain_reduction })
}

/// The start of every bar from the session's tempo map, up to `duration_s`.
pub fn bar_grid(session: &Session, duration_s: f64) -> TimeGrid {
    let tempo = TempoMap::of(session);
    let beats_per_bar = session.time_signature.0.max(1) as f64;
    let mut starts = Vec::new();
    let mut bar = 0.0;
    loop {
        let s = tempo.seconds_at(bar * beats_per_bar);
        if s >= duration_s || starts.len() > 100_000 {
            break;
        }
        starts.push(s);
        bar += 1.0;
    }
    TimeGrid::Bars { bar_starts_s: starts }
}

/// The session's sections, in seconds.
pub fn sections(session: &Session) -> Vec<SectionSpan> {
    let tempo = TempoMap::of(session);
    let beats_per_bar = session.time_signature.0.max(1) as f64;
    session
        .sections
        .iter()
        .map(|s| SectionSpan {
            name: s.name.clone(),
            start_s: tempo.seconds_at(s.start_bar * beats_per_bar),
            end_s: tempo.seconds_at((s.start_bar + s.length_bars) * beats_per_bar),
        })
        .collect()
}

pub fn profile(id: Option<&str>) -> Result<Profile, String> {
    let id = id.unwrap_or("streaming");
    analysis::profiles::by_id(id).ok_or_else(|| {
        let ids: Vec<String> = analysis::profiles::all().into_iter().map(|p| p.id).collect();
        format!("There is no profile `{id}`. Use one of: {}.", ids.join(", "))
    })
}

/// Renders and analyses `session`. The session's plugin imports must be
/// applied already.
pub fn analyze(session: &Session, base: &std::path::Path, request: &Request) -> Result<Report, String> {
    let profile = profile(request.profile.as_deref())?;
    let reference = match &request.reference_path {
        Some(path) => Some(
            lovelace::audio::sample::load_audio_cached(std::path::Path::new(path))
                .map_err(|e| format!("Could not read the reference {path}: {e}"))?,
        ),
        None => None,
    };
    let rendered = render(session, base, request.stems)?;
    let mix = Audio::new(&rendered.mix, CHANNELS as usize, SAMPLE_RATE);
    let mut input = Input::mix(mix);
    input.stems = rendered
        .stems
        .iter()
        .map(|s| Stem { name: &s.name, track_id: Some(s.track_id as u64), audio: Audio::new(&s.audio, 2, SAMPLE_RATE) })
        .collect();
    for stem in &rendered.stems {
        for trigger in &stem.triggers {
            let unducked = stem.unducked.as_deref().map(|u| Audio::new(u, 2, SAMPLE_RATE));
            if let Some(t) = rendered.stems.iter().find(|s| s.track_id == *trigger) {
                input.ducks.push(DuckInput { target: &stem.name, trigger: &t.name, unducked, trigger_audio: None, trigger_track_id: None });
            } else if let Some((track_id, cue)) = rendered.cues.iter().find(|(_, c)| c.track_id == *trigger) {
                input.ducks.push(DuckInput {
                    target: &stem.name,
                    trigger: &cue.name,
                    unducked,
                    trigger_audio: Some(Audio::new(&cue.audio, 2, SAMPLE_RATE)),
                    trigger_track_id: Some(*track_id as u64),
                });
            }
        }
    }
    input.gain_reduction = rendered.gain_reduction.clone();
    input.reference = reference.as_ref().map(|r| Audio::new(&r.buffer, r.channels.max(1) as usize, r.sample_rate));
    let options = Options {
        profile,
        low_end_crossover_hz: request.low_end_crossover_hz.unwrap_or(analysis::DEFAULT_LOW_END_CROSSOVER_HZ),
        grid: bar_grid(session, mix.duration_s()),
        sections: sections(session),
        ..Options::default()
    };
    Ok(analysis::analyze(&input, &options))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mixdown::tests::{session, track};

    /// A kick on every beat that ducks a held pad, with no master effects.
    fn ducked_song() -> Session {
        let kicks: Vec<serde_json::Value> = (0..8)
            .map(|b| serde_json::json!({ "pitch": 36, "start_beats": b as f64, "length_beats": 0.25, "velocity": 0.9 }))
            .collect();
        let mut s = session(vec![
            track(1, "sine(@pitch) -> adsr(0.001, 0.08, 0.0, 0.02)", serde_json::Value::Array(kicks)),
            track(2, "saw(@pitch) -> lpf(1500, 0.2)", serde_json::json!([{ "pitch": 57, "start_beats": 0.0, "length_beats": 8.0, "velocity": 0.7 }])),
        ]);
        s.tracks[0].name = "Kick".into();
        s.tracks[1].name = "Pad".into();
        for t in &mut s.tracks {
            t.clips[0].length_bars = 2.0;
        }
        s.ducks = vec![serde_json::from_value(serde_json::json!({
            "trigger": "t_1", "target": "t_2", "amount_db": -6.0, "attack_ms": 2.0, "release_ms": 120.0
        }))
        .unwrap()];
        s
    }

    fn peak(v: &[f32]) -> f32 {
        v.iter().fold(0.0f32, |m, x| m.max(x.abs()))
    }

    #[test]
    fn the_mix_of_the_analysis_is_the_mix_the_app_plays() {
        let s = ducked_song();
        let base = crate::plugins::plugins_dir();
        let played = mixdown::render_mix(&s, &base, None).unwrap();
        let analysed = render(&s, &base, true).unwrap();
        assert_eq!(played, analysed.mix);
    }

    #[test]
    fn stems_add_up_to_the_mix_when_there_is_no_master_chain() {
        let s = ducked_song();
        assert!(s.master_effects.is_empty());
        let rendered = render(&s, &crate::plugins::plugins_dir(), true).unwrap();
        assert_eq!(rendered.stems.len(), 2);
        let mut sum = vec![0.0f32; rendered.mix.len()];
        for stem in &rendered.stems {
            for (a, b) in sum.iter_mut().zip(&stem.audio) {
                *a += b;
            }
        }
        let scale = peak(&rendered.mix);
        let err = sum.iter().zip(&rendered.mix).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
        assert!(scale > 0.05, "the song is audible");
        assert!(err < scale * 1e-3, "stems sum to the mix: error {err} of {scale}");
    }

    #[test]
    fn a_ducked_stem_keeps_its_duck_and_drops_its_trigger() {
        let s = ducked_song();
        let rendered = render(&s, &crate::plugins::plugins_dir(), true).unwrap();
        let pad = rendered.stems.iter().find(|x| x.name == "Pad").unwrap();
        assert_eq!(pad.triggers, vec![1]);
        let unducked = pad.unducked.as_ref().expect("the pad has an unducked render");
        let samples = |v: &[f32]| v.to_vec();
        let pad_audio = samples(&pad.audio);
        let report = lovelace::analysis::stems::measure_duck(
            "Pad",
            "Kick",
            &Audio::new(&pad_audio, 2, SAMPLE_RATE),
            &Audio::new(&rendered.stems[0].audio, 2, SAMPLE_RATE),
            Some(&Audio::new(unducked, 2, SAMPLE_RATE)),
        );
        // The ducker's depth follows the trigger's level, so the dip is
        // smaller than the 6 dB the rule allows, but it is there.
        let depth = report.depth_db_median.expect("the duck is measured");
        assert!(depth > 1.0, "the pad dips under each kick: {report:?}");
        // The kick (a 65 Hz sine) is not in the pad's stem: under 100 Hz the
        // pad stem holds far less than the kick's stem.
        let low = |v: &[f32]| lovelace::analysis::spectrum::Spectrum::of(&Audio::new(v, 2, SAMPLE_RATE)).band(40.0, 100.0).channel_mean();
        let (kick, pad) = (low(&rendered.stems[0].audio), low(&pad_audio));
        assert!(pad < kick * 1e-2, "kick energy left in the pad stem: {pad} against {kick}");
    }

    #[test]
    fn the_session_report_names_stems_by_track_and_measures_the_duck() {
        let mut s = ducked_song();
        crate::apply_plugin_imports(&mut s);
        let report = analyze(&s, &crate::plugins::plugins_dir(), &Request { stems: true, ..Request::default() }).unwrap();
        let stems = report.stems.as_ref().unwrap();
        let names: Vec<(&str, Option<u64>)> = stems.stems.iter().map(|x| (x.name.as_str(), x.track_id)).collect();
        assert_eq!(names, [("Kick", Some(1)), ("Pad", Some(2))]);
        assert_eq!(stems.ducking.len(), 1);
        assert_eq!(report.over_time.grid, "bars");
        assert!(report.over_time.windows.len() >= 2, "{} bars", report.over_time.windows.len());
    }

    #[test]
    fn a_duck_on_one_pad_of_a_kit_is_measured_and_named_by_the_track_and_the_pad() {
        let mut s = crate::pad_duck::tests::kit_duck_song(Some(36));
        crate::apply_plugin_imports(&mut s);
        let report = analyze(&s, &crate::plugins::plugins_dir(), &Request { stems: true, ..Request::default() }).unwrap();
        let stems = report.stems.as_ref().unwrap();
        let names: Vec<&str> = stems.stems.iter().map(|x| x.name.as_str()).collect();
        assert_eq!(names, ["Drums", "Tone"], "the cue is not a stem of the report");
        assert_eq!(stems.ducking.len(), 1);
        let duck = &stems.ducking[0];
        assert_eq!((duck.target.as_str(), duck.trigger.as_str(), duck.trigger_track_id), ("Tone", "Drums · Kick", Some(1)));
        // Four kicks and four hats. The hit at the very start of the song may
        // not count as an onset.
        assert!((3..=4).contains(&duck.onsets), "the kicks are the hits, not the hats: {duck:?}");
        let depth = duck.depth_db_median.expect("the duck is measured");
        assert!(depth > 6.0, "the tone dips by {depth:.1} dB on each kick");
        let finding = report.findings.iter().find(|f| f.id == "duck-depth").expect("a finding on the duck");
        assert!(finding.finding.contains("Tone dips") && finding.finding.contains("Drums · Kick"), "{}", finding.finding);
        assert_eq!(finding.stems.iter().map(|x| x.track_id).collect::<Vec<_>>(), [Some(2), Some(1)], "the finding points at both tracks");
    }

    #[test]
    fn a_hard_working_master_limiter_reads_the_reduction_it_applies() {
        // A held sine through a master limiter with its ceiling 12 dB under
        // the song's peak. What the limiter did is read from the audio: the
        // RMS level of the held tone with and without it.
        let mut s = session(vec![track(1, "sine(@pitch)", serde_json::json!([{ "pitch": 57, "start_beats": 0.0, "length_beats": 8.0, "velocity": 0.8 }]))]);
        s.tracks[0].name = "Tone".into();
        s.tracks[0].clips[0].length_bars = 2.0;
        let base = crate::plugins::plugins_dir();
        let open = mixdown::render_mix(&s, &base, None).unwrap();
        let ceiling = 20.0 * (peak(&open) as f64).log10() - 12.0;
        s.master_effects = vec![serde_json::from_value(serde_json::json!({ "kind": "limit", "params": [ceiling, 0.05] })).unwrap()];
        crate::apply_plugin_imports(&mut s);
        let limited = mixdown::render_mix(&s, &base, None).unwrap();
        let held_rms = |v: &[f32]| {
            let held = &v[v.len() / 4..v.len() / 2];
            (held.iter().map(|x| (*x as f64).powi(2)).sum::<f64>() / held.len() as f64).sqrt()
        };
        let drop_db = 20.0 * (held_rms(&open) / held_rms(&limited)).log10();
        assert!(drop_db > 6.0, "the limiter works hard: {drop_db:.1} dB");

        let report = analyze(&s, &base, &Request::default()).unwrap();
        let limiter = report.gain_reduction.iter().find(|g| g.name == "Master limiter").expect("the limiter is read");
        let read = limiter.median_active_db.expect("the limiter works");
        assert!((read - drop_db).abs() < 0.5, "the report reads {read:.2} dB, the level dropped {drop_db:.2} dB: {limiter:?}");
        assert!(report.findings.iter().any(|f| f.id == "limiter-gain-reduction"), "{:?}", report.findings);
    }

    #[test]
    fn a_clipper_on_a_kick_reports_the_largest_cut_its_output_shows_and_the_mean() {
        // A clipper acts on a few samples of each hit. The largest reduction
        // is read from the audio: each output sample of the kick against
        // the same sample without the clipper.
        let hits: Vec<serde_json::Value> = (0..8)
            .map(|b| serde_json::json!({ "pitch": 36, "start_beats": b as f64, "length_beats": 0.5, "velocity": 0.95 }))
            .collect();
        let mut s = session(vec![track(1, "kick(0.5)", serde_json::Value::Array(hits))]);
        s.tracks[0].name = "Kick".into();
        s.tracks[0].clips[0].length_bars = 2.0;
        let base = crate::plugins::plugins_dir();
        let dry = mixdown::render_mix_keeping_tracks(&s, &base, None, true, false).unwrap().tracks.remove(0);
        let ceiling = 20.0 * (peak(&dry) as f64).log10() - 4.0;
        s.tracks[0].effects = vec![serde_json::from_value(serde_json::json!({ "kind": "clip", "params": [ceiling, 0.3] })).unwrap()];
        crate::apply_plugin_imports(&mut s);
        // The clipper runs in the mixer, after the track's stem, so its cut
        // shows in the mix. One centred track at unity mixes as its stem.
        let clipped = mixdown::render_mix(&s, &base, None).unwrap();
        let knee = 10f64.powf(ceiling / 20.0) * 0.7;
        let latency = 2 * lovelace::stdlib::SoftClipper::LATENCY;
        let largest = dry
            .iter()
            .zip(&clipped[latency..])
            .filter(|(d, _)| (**d as f64).abs() > knee)
            .map(|(d, c)| 20.0 * ((*d as f64).abs() / (*c as f64).abs().max(1e-9)).log10())
            .fold(0.0f64, f64::max);
        assert!(largest > 2.5, "the clipper cuts the hits: {largest:.2} dB");

        let report = analyze(&s, &base, &Request::default()).unwrap();
        let clipper = report.gain_reduction.iter().find(|g| g.name == "Kick: clipper").expect("the clipper is read");
        assert!((clipper.max_db - largest).abs() < 0.3, "the report reads up to {:.2} dB, the output came down by up to {largest:.2} dB", clipper.max_db);
        assert!(clipper.mean_db > 0.0 && clipper.mean_db < clipper.max_db / 4.0, "the mean is small next to the largest cut: {clipper:?}");
    }

    #[test]
    fn a_tracks_own_compressor_is_read_and_labelled_by_the_track() {
        let mut s = session(vec![track(1, "saw(@pitch)", serde_json::json!([{ "pitch": 57, "start_beats": 0.0, "length_beats": 4.0, "velocity": 0.8 }]))]);
        s.tracks[0].name = "Lead".into();
        s.tracks[0].effects = vec![serde_json::from_value(serde_json::json!({ "kind": "compress", "params": [-40.0, 4.0, 0.01, 0.1] })).unwrap()];
        crate::apply_plugin_imports(&mut s);
        let report = analyze(&s, &crate::plugins::plugins_dir(), &Request::default()).unwrap();
        let comp = report.gain_reduction.iter().find(|g| g.name == "Lead: compressor").expect("the track compressor is read");
        assert_eq!(comp.track_id, Some(1));
        assert!(comp.max_db > 3.0, "{comp:?}");
    }
}

