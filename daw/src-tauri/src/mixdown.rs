//! Offline mixdown through the live mixer.
//!
//! A session is mixed in two halves. Each DAW track renders alone into a
//! *stem*: its instrument and clips, with the fader at unity. The *mix
//! program* holds everything after that: the tracks' insert effects, buses,
//! sends, ducks, the master mix and master FX, with one silent input track
//! per DAW track. A [`Mixer`] takes over the mix program and applies each
//! strip's fader, pan, mute and solo. Bounce and stem export run here; live
//! playback runs the same two halves in `audio::LivePlayer`.
//!
//! A track's insert effects run in the mix program, so a change to one is
//! heard at once while the song plays. Some tracks keep their effects in
//! their stem instead, see [`effects_in_mix`].

use std::collections::HashMap;
use std::ops::Range;

use lovelace::audio::mixer::{Automation, MasterParams, Mixer, StripParams};
use lovelace::stdlib::env::EnvCurve;
use serde::{Deserialize, Serialize};

use crate::audio::{CHANNELS, SAMPLE_RATE};
use crate::pad_duck::PadCue;
use crate::session::{AutoPoint, CurveKind, PreservedKind, Section, Session, TempoChange, Track};

/// The tracks whose insert effects run in the mix program, after the
/// track's input. A track with no effect switched on has nothing to run and
/// keeps its stem as it is.
pub fn effects_in_mix(session: &Session) -> std::collections::HashSet<u32> {
    session
        .tracks
        .iter()
        .filter(|t| !t.is_group && !t.fx_bypass)
        .filter(|t| session.track_effects(t).iter().any(|e| e.enabled))
        .map(|t| t.id)
        .collect()
}

/// The `.lace` program for one track on its own, fader at unity. With
/// `without_effects`, the track's insert effects are left out, because the
/// mix program runs them.
pub fn stem_session(session: &Session, track_id: u32, without_effects: bool) -> Session {
    let mut stem = session.clone();
    stem.tracks.retain(|t| t.id == track_id && !t.is_group);
    for t in &mut stem.tracks {
        if without_effects {
            t.effects.clear();
            t.effect_chain_id = None;
        }
        t.muted = false;
        t.solo = false;
        t.solo_defeat = false;
        t.volume = 1.0;
        t.pan = 0.0;
        t.group_id = None;
        t.sends.clear();
        t.automation.remove("volume");
        t.automation.remove("pan");
    }
    for section in &mut stem.sections {
        section.track_overrides.retain(|id, _| *id == track_id);
        for o in section.track_overrides.values_mut() {
            o.volume = None;
            o.pan = None;
        }
    }
    stem.master_volume = 1.0;
    stem.master_pan = 0.0;
    stem.master_muted = false;
    stem.master_automation.clear();
    stem.master_effects.clear();
    stem.master_fx_bypass = false;
    stem.master_mix.clear();
    stem.buses.clear();
    stem.ducks.clear();
    stem.preserved.regions.retain(|r| {
        !matches!(r.kind, PreservedKind::Bus | PreservedKind::Master | PreservedKind::Duck | PreservedKind::Send)
    });
    stem.loop_region = None;
    stem.markers.clear();
    stem
}

/// The mix program: every DAW track becomes a silent input track with the
/// same `.lace` name as in the full program, so bus, send and duck code finds
/// it. A track in `with_effects` keeps its insert effects after its input.
/// Returns the session and, per input track, the names that carry it.
///
/// The mix program plays at one tempo. The mixer follows the song's tempo
/// changes itself (see [`MixPlan::tempo`]), so an effect timed in beats reads
/// the tempo of each block. An effect's curve is placed here, at the beats
/// that the program's one tempo turns into the seconds where the curve's
/// points sound in the song.
pub fn mix_session(session: &Session, with_effects: &std::collections::HashSet<u32>) -> (Session, Vec<(u32, Vec<String>)>) {
    let mut mix = session.clone();
    let tempo = crate::tempo_map::TempoMap::of(session);
    let retimed = |effects: &mut Vec<crate::session::EffectSpec>| {
        if session.tempo_changes.is_empty() {
            return;
        }
        for effect in effects.iter_mut() {
            for points in effect.param_automation.values_mut() {
                for p in points.iter_mut() {
                    p.beat = tempo.seconds_at(p.beat) * session.bpm / 60.0;
                }
            }
        }
    };
    for t in mix.tracks.iter_mut().filter(|t| !t.is_group) {
        let mut effects = with_effects.contains(&t.id).then(|| session.track_effects(t).to_vec()).unwrap_or_default();
        retimed(&mut effects);
        // One note: one input track `t_<id>`.
        t.clips = vec![serde_json::from_value(serde_json::json!({
            "id": t.id, "start_bars": 0.0, "length_bars": 1.0, "loop_clip": false,
            "notes": [{ "pitch": 60, "start_beats": 0.0, "length_beats": 1.0, "velocity": 0.5 }],
        }))
        .expect("input clip")];
        t.instrument = "sine(@pitch)".into();
        t.source_synth = None;
        t.effects = effects;
        t.effect_chain_id = None;
        t.fx_bypass = false;
        t.automation.clear();
        t.volume = 1.0;
        t.pan = 0.0;
        t.muted = false;
        t.solo = false;
        t.solo_defeat = false;
        t.group_id = None;
        t.transpose = 0;
        t.swing = None;
        t.delay_beats = 0.0;
    }
    retimed(&mut mix.master_effects);
    for bus in &mut mix.buses {
        retimed(&mut bus.effects);
    }
    mix.sections.clear();
    mix.tempo_changes.clear();
    mix.swing = 0.0;
    mix.master_volume = 1.0;
    mix.master_pan = 0.0;
    mix.master_muted = false;
    mix.master_automation.clear();
    let inputs = mix
        .tracks
        .iter()
        .filter(|t| !t.is_group)
        .map(|t| (t.id, mix.bus_input_idents(t.id)))
        .collect();
    (mix, inputs)
}

/// The mixer-relevant part of a session. The frontend sends this shape while
/// playing, so a fader move does not ship every note across the bridge.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MixView {
    pub bpm: f64,
    pub time_signature: (u8, u8),
    #[serde(default)]
    pub tempo_changes: Vec<TempoChange>,
    #[serde(default)]
    pub sections: Vec<Section>,
    pub tracks: Vec<MixTrack>,
    #[serde(default = "unity")]
    pub master_volume: f64,
    #[serde(default)]
    pub master_pan: f64,
    #[serde(default)]
    pub master_muted: bool,
    #[serde(default)]
    pub master_automation: HashMap<String, Vec<AutoPoint>>,
    /// The effect chains, for a moved effect control to reach the playing
    /// mix. `None` from a sender that leaves them out.
    #[serde(default)]
    pub effects: Option<EffectRacks>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MixTrack {
    pub id: u32,
    #[serde(default)]
    pub is_group: bool,
    #[serde(default)]
    pub group_id: Option<u32>,
    #[serde(default = "unity")]
    pub volume: f64,
    #[serde(default)]
    pub pan: f64,
    #[serde(default)]
    pub muted: bool,
    #[serde(default)]
    pub solo: bool,
    #[serde(default)]
    pub solo_defeat: bool,
    #[serde(default)]
    pub automation: HashMap<String, Vec<AutoPoint>>,
}

fn unity() -> f64 {
    1.0
}

impl MixView {
    pub fn of(session: &Session) -> Self {
        let mix_track = |t: &Track| MixTrack {
            id: t.id,
            is_group: t.is_group,
            group_id: t.group_id,
            volume: t.volume,
            pan: t.pan,
            muted: t.muted,
            solo: t.solo,
            solo_defeat: t.solo_defeat,
            automation: t
                .automation
                .iter()
                .filter(|(k, _)| k.as_str() == "volume" || k.as_str() == "pan")
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect(),
        };
        Self {
            bpm: session.bpm,
            time_signature: session.time_signature,
            tempo_changes: session.tempo_changes.clone(),
            sections: session.sections.clone(),
            tracks: session.tracks.iter().map(mix_track).collect(),
            master_volume: session.master_volume,
            master_pan: session.master_pan,
            master_muted: session.master_muted,
            master_automation: session.master_automation.clone(),
            effects: Some(EffectRacks::of(session)),
        }
    }

    fn tempo(&self) -> crate::tempo_map::TempoMap {
        crate::tempo_map::TempoMap::new(self.bpm, self.time_signature.0 as f64, &self.tempo_changes)
    }

    fn curve(&self, points: Option<&Vec<AutoPoint>>, scale: f64) -> Option<Automation> {
        let points = points.filter(|p| p.len() >= 2)?;
        let mut sorted: Vec<&AutoPoint> = points.iter().collect();
        sorted.sort_by(|a, b| a.beat.total_cmp(&b.beat));
        // One easing per curve, as the language has: the first shaped segment wins.
        let easing = sorted
            .iter()
            .take(sorted.len() - 1)
            .find_map(|p| match p.curve {
                CurveKind::Linear => None,
                CurveKind::Exponential => Some(EnvCurve::Exponential),
                CurveKind::Logarithmic => Some(EnvCurve::Logarithmic),
                CurveKind::Step => Some(EnvCurve::Step),
            })
            .unwrap_or(EnvCurve::Linear);
        let tempo = self.tempo();
        let pairs = sorted.iter().map(|p| (tempo.seconds_at(p.beat), p.value * scale)).collect();
        Some(Automation::new(pairs, easing))
    }

    /// A hold-and-jump curve for per-section overrides of one track value.
    fn section_steps(&self, default: f64, value: impl Fn(&Section) -> Option<f64>) -> Option<Automation> {
        let beats_per_bar = self.time_signature.0.max(1) as f64;
        let mut ranges: Vec<(f64, f64, f64)> = self
            .sections
            .iter()
            .filter_map(|s| value(s).map(|v| (s.start_bar * beats_per_bar, (s.start_bar + s.length_bars) * beats_per_bar, v)))
            .collect();
        if ranges.is_empty() {
            return None;
        }
        ranges.sort_by(|a, b| a.0.total_cmp(&b.0));
        let tempo = self.tempo();
        let mut points = vec![(0.0, default)];
        for (start, end, v) in ranges {
            points.push((tempo.seconds_at(start), v));
            points.push((tempo.seconds_at(end), default));
        }
        Some(Automation::new(points, EnvCurve::Step))
    }

    /// Strip settings per non-folder track, in session order.
    pub fn strips(&self) -> Vec<(u32, StripParams)> {
        let groups: HashMap<u32, &MixTrack> = self.tracks.iter().filter(|t| t.is_group).map(|t| (t.id, t)).collect();
        self.tracks
            .iter()
            .filter(|t| !t.is_group)
            .map(|t| {
                let group = t.group_id.and_then(|id| groups.get(&id).copied());
                let group_volume = group.map_or(1.0, |g| g.volume);
                let gain_automation = self.curve(t.automation.get("volume"), group_volume).or_else(|| {
                    self.section_steps(t.volume * group_volume, |s| {
                        s.track_overrides.get(&t.id).and_then(|o| o.volume).map(|v| v * group_volume)
                    })
                });
                let (pan, pan_automation) = self.strip_pan(t);
                let params = StripParams {
                    gain: (t.volume * group_volume) as f32,
                    pan,
                    mute: t.muted || group.is_some_and(|g| g.muted),
                    solo: t.solo || group.is_some_and(|g| g.solo),
                    solo_defeat: t.solo_defeat,
                    gain_automation,
                    pan_automation,
                };
                (t.id, params)
            })
            .collect()
    }

    /// A track's pan with the master pan added, as the `.lace` text writes it:
    /// the master pan shifts every track's pan, clamped to the field.
    fn strip_pan(&self, t: &MixTrack) -> (f32, Option<Automation>) {
        let master_curve = self.master_automation.get("pan").filter(|p| p.len() >= 2);
        let master_at = |beat: f64| master_curve.map_or(self.master_pan, |m| crate::session::eval_breakpoints(m, beat));
        let shifted = |points: &[AutoPoint], by: &dyn Fn(f64) -> f64| -> Vec<AutoPoint> {
            points
                .iter()
                .map(|p| AutoPoint { beat: p.beat, value: (p.value + by(p.beat)).clamp(-1.0, 1.0), curve: p.curve })
                .collect()
        };
        let static_pan = (t.pan + self.master_pan).clamp(-1.0, 1.0) as f32;
        if let Some(track_curve) = t.automation.get("pan").filter(|p| p.len() >= 2) {
            return (static_pan, self.curve(Some(&shifted(track_curve, &master_at)), 1.0));
        }
        if let Some(master) = master_curve {
            return (static_pan, self.curve(Some(&shifted(master, &|_| t.pan)), 1.0));
        }
        let steps = self.section_steps(t.pan + self.master_pan, |s| {
            s.track_overrides.get(&t.id).and_then(|o| o.pan).map(|p| (p + self.master_pan).clamp(-1.0, 1.0))
        });
        (static_pan, steps)
    }

    /// Master gain and mute. Master pan is folded into the strips instead.
    pub fn master(&self) -> MasterParams {
        MasterParams {
            gain: self.master_volume as f32,
            pan: 0.0,
            mute: self.master_muted,
            gain_automation: self.curve(self.master_automation.get("volume"), 1.0),
            pan_automation: self.curve(self.master_automation.get("pan"), 1.0),
        }
    }
}

/// Song length in frames before any stem's own tail: the end of the last clip
/// plus half a second for releases.
#[cfg(test)]
pub fn song_frames(session: &Session) -> u64 {
    song_frames_at(session, SAMPLE_RATE)
}

fn song_frames_at(session: &Session, rate: u32) -> u64 {
    (crate::estimate_duration_seconds(session) * rate as f64).ceil() as u64
}

fn render_config(rate: u32) -> lovelace::RenderConfig {
    lovelace::RenderConfig {
        sample_rate: rate as f64,
        duration_seconds: 0.0,
        channels: CHANNELS as usize,
        rng_seed: None,
    }
}

/// A stem's compiled engine and the frame at which its part of the song ends:
/// its own scheduled length, or the song length when that is longer.
pub struct StemEngine {
    pub engine: lovelace::AudioEngine,
    pub frames: u64,
}

pub fn compile_stem(lace: &str, base: &std::path::Path, song_frames: u64) -> Result<StemEngine, String> {
    compile_stem_at(lace, base, song_frames, SAMPLE_RATE)
}

/// [`compile_stem`] for a render at `rate`.
fn compile_stem_at(lace: &str, base: &std::path::Path, song_frames: u64, rate: u32) -> Result<StemEngine, String> {
    let mut engine = lovelace::prepare_audio_engine_with_base(lace, base, &render_config(rate))
        .map_err(|e| e.to_string())?;
    engine.soft_clip = false;
    let own = engine.song_duration_samples.unwrap_or(0);
    Ok(StemEngine { engine, frames: own.max(song_frames) })
}

/// Compile the mix program of `plan` into an engine: the buses that only a
/// duck hears kept out of the master, and the song's tempo changes in force.
fn compile_mix_engine(plan: &MixPlan, base: &std::path::Path) -> Result<lovelace::AudioEngine, String> {
    let mut engine = lovelace::prepare_audio_engine_with_base(&plan.mix, base, &render_config(plan.rate))
        .map_err(|e| format!("mix: {e}"))?;
    for bus in &plan.cue_buses {
        engine.graph.set_master_level(bus, f64::NEG_INFINITY);
    }
    if plan.tempo.len() > 1 {
        engine.set_tempo_points(plan.tempo.clone());
    }
    Ok(engine)
}

/// The two halves of a session, as `.lace` text.
pub struct MixPlan {
    /// `(track id, stem program)` per non-folder track, in session order.
    pub stems: Vec<(u32, String)>,
    pub mix: String,
    pub inputs: Vec<(u32, Vec<String>)>,
    pub view: MixView,
    pub song_frames: u64,
    /// The hidden tracks that play one kit pad for a duck. Each has a stem
    /// and a strip, after the session's tracks. See [`crate::pad_duck`].
    pub cues: Vec<PadCue>,
    /// The buses the cues feed, which the master does not hear.
    pub cue_buses: Vec<String>,
    /// The frame where each tempo of the song starts, and its BPM.
    pub tempo: Vec<(u64, f64)>,
    /// The sample rate the plan renders at. Its frame counts are at this rate.
    pub rate: u32,
}

impl MixPlan {
    pub fn of(session: &Session) -> Result<Self, String> {
        Self::at_rate(session, SAMPLE_RATE)
    }

    /// The plan of a render at `rate`, as an export at 48 or 96 kHz uses.
    pub fn at_rate(session: &Session, rate: u32) -> Result<Self, String> {
        let (with_cues, cues) = crate::pad_duck::with_pad_cues(session);
        let cue_buses = crate::pad_duck::cue_buses(session, &with_cues);
        let live = effects_in_mix(&with_cues);
        let (mix_session, inputs) = mix_session(&with_cues, &live);
        let mix = mix_session.to_mix_lace().map_err(|e| e.to_string())?;
        let stems = inputs
            .iter()
            .map(|(id, _)| {
                stem_session(&with_cues, *id, live.contains(id)).to_lace().map(|lace| (*id, lace)).map_err(|e| e.to_string())
            })
            .collect::<Result<Vec<_>, _>>()?;
        let tempo = crate::tempo_map::TempoMap::of(session).starts(rate);
        Ok(Self { stems, mix, inputs, view: MixView::of(session), song_frames: song_frames_at(session, rate), cues, cue_buses, tempo, rate })
    }

    /// Compile the mix program and hand its input tracks to a [`Mixer`].
    pub fn compile_mixer(&self, base: &std::path::Path) -> Result<Mixer, String> {
        let names: Vec<Vec<String>> = self.inputs.iter().map(|(_, n)| n.clone()).collect();
        Mixer::new(compile_mix_engine(self, base)?, &names)
    }

    /// Strip settings in the order of the mixer's strips.
    pub fn strip_params(&self, view: &MixView) -> Vec<StripParams> {
        let ids: Vec<u32> = self.inputs.iter().map(|(id, _)| *id).collect();
        strip_params(&ids, &self.cues, view)
    }
}

/// Strip settings for the strips of the tracks `ids`, in that order. A cue's
/// strip follows the mute and solo of the track it listens to.
pub fn strip_params(ids: &[u32], cues: &[PadCue], view: &MixView) -> Vec<StripParams> {
    let by_id: HashMap<u32, StripParams> = view.strips().into_iter().collect();
    ids.iter()
        .map(|id| match cues.iter().find(|cue| cue.id == *id) {
            Some(cue) => crate::pad_duck::cue_strip(&by_id.get(&cue.track_id).cloned().unwrap_or_default()),
            None => by_id.get(id).cloned().unwrap_or_default(),
        })
        .collect()
}

/// The longest tail an offline render adds after the song's end.
const TAIL_MAX_SECONDS: u64 = 10;

/// Render the whole mix offline. The render runs past the song's end until
/// releases and effect tails have faded. `solo_track` renders one track through the
/// mixer with every other strip silent, ignoring that track's own mute.
pub fn render_mix(session: &Session, base: &std::path::Path, solo_track: Option<u32>) -> Result<Vec<f32>, String> {
    render_mix_keeping_tracks(session, base, solo_track, false, false).map(|r| r.mix)
}

/// Keep only the requested frames of the offline mix. The mixer still runs from
/// frame zero so a note, echo or automation that began earlier sounds the same
/// here as it does in an export. Stop after the last block we need.
pub fn render_mix_range(session: &Session, base: &std::path::Path, range: Range<u64>) -> Result<Vec<f32>, String> {
    render_mix_blocks(session, base, None, false, false, SAMPLE_RATE, range).map(|r| r.mix)
}

/// Which engine a gain-reduction series was read from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GainSource {
    /// The mix program: the master chain and the buses.
    Mix,
    /// The stem engine of the track with this id: the track's own effects.
    Track(u32),
}

/// Who an effect chain in a compiled program belongs to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChainOwner {
    Master,
    /// A bus, with its [`crate::session::Bus::id`] when the session has a bus
    /// of that name.
    Bus { id: Option<u32>, name: String },
    /// A track's own effects: in its stem engine, or in the phrase-lane bus
    /// the mix program gives it.
    Track(u32),
}

/// For each chain of a session, the index in the session's `effects` array
/// of each effect the program runs. Only switched-on effects reach the
/// program, so the effect at chain position `p` is the `p`-th switched-on
/// one. Stages after the effects, such as the master fader, have no index.
#[derive(Debug, Clone, Default)]
pub struct EffectMap {
    master: Vec<usize>,
    /// Where the master rack starts in the master chain, see
    /// [`EffectRacks::master_from`].
    master_from: usize,
    /// By bus name: the bus id and its effects.
    buses: HashMap<String, (u32, Vec<usize>)>,
    tracks: HashMap<u32, Vec<usize>>,
    /// The tracks whose effects run in the mix program. Their stems hold
    /// only the stages of their instrument.
    in_mix: std::collections::HashSet<u32>,
}

/// The id of the track a phrase-lane bus carries the effects of. The emitter
/// names that bus `phrase_lane_<id>`, with `_` added while a session bus has
/// that name.
fn lane_track(bus: &str) -> Option<u32> {
    bus.strip_prefix("phrase_lane_")?.trim_end_matches('_').parse().ok()
}

impl EffectMap {
    pub fn of(session: &Session) -> Self {
        let switched_on = |effects: &[crate::session::EffectSpec], bypass: bool| -> Vec<usize> {
            if bypass {
                return Vec::new();
            }
            effects.iter().enumerate().filter(|(_, e)| e.enabled).map(|(i, _)| i).collect()
        };
        Self {
            master: switched_on(&session.master_effects, session.master_fx_bypass),
            master_from: session.kept_master_stages(),
            buses: session.buses.iter().map(|b| (b.name.clone(), (b.id, switched_on(&b.effects, false)))).collect(),
            tracks: session
                .tracks
                .iter()
                .map(|t| (t.id, switched_on(session.track_effects(t), t.fx_bypass)))
                .collect(),
            in_mix: effects_in_mix(session),
        }
    }

    /// Who the chain at `place` belongs to, in the engine `source`.
    pub fn owner(&self, source: GainSource, place: &lovelace::audio::meter::ChainPlace) -> Option<ChainOwner> {
        use lovelace::audio::meter::ChainPlace;
        match (source, place) {
            (GainSource::Mix, ChainPlace::Master) => Some(ChainOwner::Master),
            (_, ChainPlace::Bus(name)) => Some(match (self.buses.get(name), lane_track(name)) {
                (Some((id, _)), _) => ChainOwner::Bus { id: Some(*id), name: name.clone() },
                (None, Some(track)) => ChainOwner::Track(track),
                (None, None) => ChainOwner::Bus { id: None, name: name.clone() },
            }),
            (GainSource::Track(id), ChainPlace::Track(_)) => (!self.in_mix.contains(&id)).then_some(ChainOwner::Track(id)),
            (GainSource::Mix, ChainPlace::Track(name)) => name.strip_prefix("t_")?.parse().ok().map(ChainOwner::Track),
            _ => None,
        }
    }

    /// The index in `owner`'s `effects` of the effect at `position` in its chain.
    pub fn effect_index(&self, owner: &ChainOwner, position: usize) -> Option<usize> {
        let (effects, position) = match owner {
            ChainOwner::Master => (&self.master, position.checked_sub(self.master_from)?),
            ChainOwner::Bus { name, .. } => (&self.buses.get(name)?.1, position),
            ChainOwner::Track(id) => (self.tracks.get(id)?, position),
        };
        effects.get(position).copied()
    }
}

/// What [`render_mix_keeping_tracks`] returns.
pub struct MixRender {
    pub mix: Vec<f32>,
    /// Each strip's audio before the mixer (instrument, clips and insert
    /// effects, fader at unity), in the order of `plan.inputs`, as long as
    /// `mix`. Empty unless asked for.
    pub tracks: Vec<Vec<f32>>,
    pub plan: MixPlan,
    /// Every compressor, limiter, multiband and clipper meter, one reading per
    /// block, with the engine it was read from. Empty unless asked for.
    pub gain: Vec<(GainSource, Vec<lovelace::audio::meter::GainReductionSeries>)>,
}

/// [`render_mix`], and with `keep_tracks` also the audio each track sends
/// into the mixer, block for block. With `record_gain` it also reads every
/// gain-reduction meter after each block. The mix is the same either way.
pub fn render_mix_keeping_tracks(
    session: &Session,
    base: &std::path::Path,
    solo_track: Option<u32>,
    keep_tracks: bool,
    record_gain: bool,
) -> Result<MixRender, String> {
    render_mix_at(session, base, solo_track, keep_tracks, record_gain, SAMPLE_RATE)
}

/// [`render_mix_keeping_tracks`], rendered by the engine at `rate`.
pub fn render_mix_at(
    session: &Session,
    base: &std::path::Path,
    solo_track: Option<u32>,
    keep_tracks: bool,
    record_gain: bool,
    rate: u32,
) -> Result<MixRender, String> {
    render_mix_blocks(session, base, solo_track, keep_tracks, record_gain, rate, 0..u64::MAX)
}

fn render_mix_blocks(
    session: &Session,
    base: &std::path::Path,
    solo_track: Option<u32>,
    keep_tracks: bool,
    record_gain: bool,
    rate: u32,
    range: Range<u64>,
) -> Result<MixRender, String> {
    let plan = MixPlan::at_rate(session, rate)?;
    let mut mixer = plan.compile_mixer(base)?;
    let mut params = plan.strip_params(&plan.view);
    if let Some(solo) = solo_track {
        for ((id, _), p) in plan.inputs.iter().zip(params.iter_mut()) {
            let me = *id == solo;
            *p = StripParams { mute: !me, solo: false, solo_defeat: false, ..p.clone() };
        }
    }
    for (i, p) in params.into_iter().enumerate() {
        mixer.set_strip(i, p);
    }
    mixer.set_master(plan.view.master());

    let mut stems: Vec<Option<StemEngine>> = plan
        .stems
        .iter()
        .map(|(id, lace)| {
            if solo_track.is_some_and(|solo| solo != *id) {
                return Ok(None);
            }
            compile_stem_at(lace, base, plan.song_frames, rate).map(Some).map_err(|e| format!("track {id}: {e}"))
        })
        .collect::<Result<_, String>>()?;
    let total = stems.iter().flatten().map(|s| s.frames).max().unwrap_or(plan.song_frames).max(plan.song_frames);

    let frames = mixer.block_frames();
    let channels = mixer.channels();
    let block_seconds = frames as f64 / rate as f64;
    let tail_max_frames = TAIL_MAX_SECONDS * rate as u64;
    if range.is_empty() || range.start >= (total + tail_max_frames).next_multiple_of(frames as u64) {
        return Ok(MixRender { mix: Vec::new(), tracks: Vec::new(), plan, gain: Vec::new() });
    }
    use lovelace::audio::meter::GainReductionRecorder;
    let mut recorders: Vec<(GainSource, GainReductionRecorder)> = Vec::new();
    if record_gain {
        recorders.push((GainSource::Mix, GainReductionRecorder::new(mixer.gain_reduction_meters(), block_seconds)));
        for ((id, _), stem) in plan.stems.iter().zip(&stems) {
            if let Some(stem) = stem {
                recorders.push((GainSource::Track(*id), GainReductionRecorder::new(stem.engine.gain_reduction_meters(), block_seconds)));
            }
        }
    }
    let mut stem_blocks: Vec<Vec<f32>> = vec![vec![0.0; frames * 2]; stems.len()];
    let mut block = vec![0.0; frames * channels];
    let reserved = total.min(range.end).saturating_sub(range.start) as usize;
    let mut out = Vec::with_capacity(reserved.div_ceil(frames) * frames * channels);
    let mut tracks: Vec<Vec<f32>> = if keep_tracks { vec![Vec::with_capacity(out.capacity()); stems.len()] } else { Vec::new() };
    // One pass from the first block until the song has ended and every track
    // and the mix are silent. Releases, reverbs and echoes ring out, for at
    // most `TAIL_MAX_SECONDS` past the song's end. A full render keeps the
    // final block whole, even if the song ends in the middle of it.
    let silent = |stems: &[Option<StemEngine>], mixer: &Mixer| {
        mixer.is_silent() && stems.iter().flatten().all(|s| s.engine.is_silent())
    };
    let mut at = 0u64;
    while at < range.end && (at < total || (at < total + tail_max_frames && !silent(&stems, &mixer))) {
        let first = range.start.saturating_sub(at).min(frames as u64) as usize;
        let end = (range.end - at).min(frames as u64) as usize;
        for (stem, buf) in stems.iter_mut().zip(stem_blocks.iter_mut()) {
            match stem {
                Some(s) => s.engine.process(buf),
                None => buf.fill(0.0),
            }
        }
        for (kept, buf) in tracks.iter_mut().zip(&stem_blocks) {
            kept.extend_from_slice(&buf[first * 2..end * 2]);
        }
        mixer.process(&stem_blocks, &mut block);
        for (_, recorder) in &mut recorders {
            recorder.record();
        }
        out.extend_from_slice(&block[first * channels..end * channels]);
        at += frames as u64;
        // An engine hands back what it has stopped using, to be freed
        // outside its audio processing. Here that is between blocks.
        for stem in stems.iter().flatten() {
            stem.engine.collect_retired();
        }
        mixer.collect_retired();
    }
    let gain = recorders.into_iter().map(|(source, r)| (source, r.finish())).collect();
    Ok(MixRender { mix: out, tracks, plan, gain })
}

/// The mix program with its master effects taken out and the soft clip off,
/// so its output is what reaches the master chain, after the master fader.
fn compile_premaster_mixer(plan: &MixPlan, base: &std::path::Path) -> Result<Mixer, String> {
    let mut engine = compile_mix_engine(plan, base)?;
    engine.master_effects.clear();
    engine.soft_clip = false;
    let names: Vec<Vec<String>> = plan.inputs.iter().map(|(_, n)| n.clone()).collect();
    Mixer::new(engine, &names)
}

/// Runs the kept track audio of `render` through a pre-master mixer with
/// only the strips in `heard` audible, each with its fader, pan and
/// automation as in the app. Returns interleaved stereo as long as the mix.
pub fn premaster_pass(render: &MixRender, base: &std::path::Path, heard: &[u32]) -> Result<Vec<f32>, String> {
    let plan = &render.plan;
    let mut mixer = compile_premaster_mixer(plan, base)?;
    let params = plan.strip_params(&plan.view);
    for (i, ((id, _), p)) in plan.inputs.iter().zip(params).enumerate() {
        mixer.set_strip(i, StripParams { mute: !heard.contains(id), solo: false, solo_defeat: false, ..p });
    }
    mixer.set_master(plan.view.master());
    let frames = mixer.block_frames();
    let channels = mixer.channels();
    let total = render.mix.len() / channels.max(1);
    let mut out = Vec::with_capacity(render.mix.len());
    let mut block = vec![0.0; frames * channels];
    let mut start = 0;
    while start < total {
        let inputs: Vec<&[f32]> = render
            .tracks
            .iter()
            .map(|t| &t[(start * 2).min(t.len())..((start + frames) * 2).min(t.len())])
            .collect();
        mixer.process(&inputs, &mut block);
        out.extend_from_slice(&block);
        start += frames;
        mixer.collect_retired();
    }
    out.truncate(render.mix.len());
    Ok(out)
}

/// Runs the kept track audio of `render` through a pre-master mixer with
/// every strip as the song has it, and returns what the bus `bus` plays:
/// after its effects and its level in the master mix. Interleaved stereo,
/// as long as the mix. `None` when the mix has no such bus.
pub fn bus_pass(render: &MixRender, base: &std::path::Path, bus: &str) -> Result<Option<Vec<f32>>, String> {
    let plan = &render.plan;
    let mut mixer = compile_premaster_mixer(plan, base)?;
    if !mixer.bus_names().iter().any(|name| name == bus) {
        return Ok(None);
    }
    for (i, p) in plan.strip_params(&plan.view).into_iter().enumerate() {
        mixer.set_strip(i, p);
    }
    mixer.set_master(plan.view.master());
    let frames = mixer.block_frames();
    let channels = mixer.channels();
    let total = render.mix.len() / channels.max(1);
    let mut out = Vec::with_capacity(render.mix.len());
    let mut block = vec![0.0; frames * channels];
    let mut bus_block = vec![0.0; frames * 2];
    let mut start = 0;
    while start < total {
        let inputs: Vec<&[f32]> = render
            .tracks
            .iter()
            .map(|t| &t[(start * 2).min(t.len())..((start + frames) * 2).min(t.len())])
            .collect();
        mixer.process(&inputs, &mut block);
        mixer.bus_block(bus, &mut bus_block);
        out.extend_from_slice(&bus_block);
        start += frames;
        mixer.collect_retired();
    }
    out.truncate(render.mix.len());
    Ok(Some(out))
}

/// Every effect chain of a session, as the session stores it: the master
/// chain, each bus's chain and each track's chain. The frontend sends this
/// with the mixer settings, so a moved control reaches the playing mix
/// without a new render.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct EffectRacks {
    #[serde(default)]
    pub master: Vec<crate::session::EffectSpec>,
    /// Where the master rack starts in the master chain: after the stages
    /// of a master block the session keeps as text.
    #[serde(skip)]
    pub master_from: usize,
    #[serde(default)]
    pub master_bypass: bool,
    #[serde(default)]
    pub buses: Vec<BusRack>,
    #[serde(default)]
    pub tracks: Vec<TrackRack>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BusRack {
    pub name: String,
    #[serde(default)]
    pub effects: Vec<crate::session::EffectSpec>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrackRack {
    pub id: u32,
    #[serde(default)]
    pub effects: Vec<crate::session::EffectSpec>,
    #[serde(default)]
    pub bypass: bool,
}

/// One value of one effect for the playing mix to glide to.
#[derive(Debug, Clone, PartialEq)]
pub struct ParamChange {
    pub place: lovelace::audio::meter::ChainPlace,
    /// The effect's position in its chain, which counts the effects that
    /// are switched on.
    pub position: usize,
    /// The processor's name for the value, see `Processor::set_param`.
    pub name: String,
    pub value: f32,
}

/// The processor's name for stored number `index` of an effect of `kind`,
/// when the running processor can take a new value for it. Any other
/// change to the number needs a new mix program.
pub fn live_param(kind: &str, params: &[f64], index: usize) -> Option<String> {
    let name = match (kind, index) {
        // A slope other than 12 dB makes a steep filter, which has no glide.
        ("lpf" | "hpf", 0 | 1) if params.get(2).is_none_or(|slope| *slope == 12.0) => ["freq", "res"][index],
        ("compress" | "compressor", 0) => "threshold",
        ("compress" | "compressor", 1) => "ratio",
        ("compress" | "compressor", 2) => "attack",
        ("compress" | "compressor", 3) => "release",
        ("compress" | "compressor", 4) => "makeup",
        ("compress", 5) => "knee",
        ("compress", 7) => "detector_hpf",
        ("compress", 8) => "mix",
        ("reverb", 0) => "size",
        ("reverb", 1) => "damping",
        ("reverb", 2) => "mix",
        ("delay", 1) => "feedback",
        ("delay", 2) => "mix",
        ("drive", 0) => "amount",
        ("drive", 1) => "mix",
        ("chorus", 0) => "rate",
        ("chorus", 1) => "depth",
        ("chorus", 2) => "mix",
        ("limit", 0) => "ceiling",
        ("limit", 1) => "release",
        ("clip", 0) => "ceiling",
        ("clip", 1) => "softness",
        ("width", 0) => "amount",
        (crate::equalizer::KIND, _) => return crate::equalizer::live_param(index),
        _ => return None,
    };
    Some(name.to_string())
}

/// Whether stored number `index` of `effect` is set by a value the running
/// processor can take, rather than by a curve.
fn is_live(effect: &crate::session::EffectSpec, index: usize) -> bool {
    !effect.param_automation.get(&index).is_some_and(|curve| curve.len() >= 2)
        && live_param(&effect.kind, &effect.params, index).is_some()
}

impl EffectRacks {
    /// Every chain of `session`, as the page sends them: a track with no
    /// effect switched on has a chain too, which its stem plays.
    pub fn of(session: &Session) -> Self {
        Self {
            master: session.master_effects.clone(),
            master_from: session.kept_master_stages(),
            master_bypass: session.master_fx_bypass,
            buses: session.buses.iter().map(|b| BusRack { name: b.name.clone(), effects: b.effects.clone() }).collect(),
            tracks: session
                .tracks
                .iter()
                .filter(|t| !t.is_group)
                .map(|t| TrackRack { id: t.id, effects: session.track_effects(t).to_vec(), bypass: t.fx_bypass })
                .collect(),
        }
    }

    /// Every chain with where the mix program runs it, and the position
    /// of its first effect in that chain.
    fn chains(&self) -> Vec<(lovelace::audio::meter::ChainPlace, &[crate::session::EffectSpec], bool, usize)> {
        use lovelace::audio::meter::ChainPlace;
        let mut chains = vec![(ChainPlace::Master, &self.master[..], self.master_bypass, self.master_from)];
        chains.extend(self.buses.iter().map(|b| (ChainPlace::Bus(b.name.clone()), &b.effects[..], false, 0)));
        chains.extend(self.tracks.iter().map(|t| (ChainPlace::Track(format!("t_{}", t.id)), &t.effects[..], t.bypass, 0)));
        chains
    }

    /// The values that changed from `self` to `next`, or `None` when the
    /// change needs a new mix program: an effect added, removed, moved,
    /// switched or changed in a number the running processor cannot take.
    pub fn changes_to(&self, next: &EffectRacks) -> Option<Vec<ParamChange>> {
        let (before, after) = (self.chains(), next.chains());
        if before.len() != after.len() {
            return None;
        }
        let mut changes = Vec::new();
        for ((place, old, old_bypass, first), (next_place, new, new_bypass, _)) in before.into_iter().zip(after) {
            if place != next_place || old_bypass != new_bypass || old.len() != new.len() {
                return None;
            }
            let mut position = first;
            for (a, b) in old.iter().zip(new) {
                let same_curves = serde_json::to_value(&a.param_automation).ok() == serde_json::to_value(&b.param_automation).ok();
                // A modulator added, changed or removed needs a new mix
                // program. The new mixer takes over the running state and
                // fades the change in.
                if a.kind != b.kind
                    || a.enabled != b.enabled
                    || a.params.len() != b.params.len()
                    || !same_curves
                    || a.modulators != b.modulators
                {
                    return None;
                }
                if !a.enabled || new_bypass {
                    continue;
                }
                for (index, (x, y)) in a.params.iter().zip(&b.params).enumerate() {
                    if x == y {
                        continue;
                    }
                    if !is_live(a, index) || !is_live(b, index) {
                        return None;
                    }
                    let name = live_param(&b.kind, &b.params, index)?;
                    changes.push(ParamChange { place: place.clone(), position, name, value: *y as f32 });
                }
                position += 1;
            }
        }
        Some(changes)
    }
}

/// The mix program of `session` with every value the running processors
/// can take set to 0, and the song's tempo changes, which the mixer reads
/// from outside the program. Two sessions with the same shape differ only
/// in such values, so one mix can play both.
pub fn mix_shape(session: &Session) -> Result<String, String> {
    let live = effects_in_mix(session);
    let mut shaped = session.clone();
    let flatten = |effects: &mut Vec<crate::session::EffectSpec>| {
        for effect in effects.iter_mut() {
            for index in 0..effect.params.len() {
                if is_live(effect, index) {
                    effect.params[index] = 0.0;
                }
            }
        }
    };
    flatten(&mut shaped.master_effects);
    for bus in &mut shaped.buses {
        flatten(&mut bus.effects);
    }
    for i in 0..shaped.tracks.len() {
        if live.contains(&shaped.tracks[i].id) {
            let mut effects = shaped.track_effects(&shaped.tracks[i]).to_vec();
            flatten(&mut effects);
            shaped.tracks[i].effects = effects;
            shaped.tracks[i].effect_chain_id = None;
        }
    }
    let (mix, _) = mix_session(&shaped, &live);
    let tempo = crate::tempo_map::TempoMap::of(session).starts(SAMPLE_RATE);
    Ok(format!("{}\n// tempo {tempo:?}", mix.to_mix_lace().map_err(|e| e.to_string())?))
}

#[cfg(test)]
pub(crate) mod tests {
    use crate::session::{Session, Track};

    pub(crate) fn track(id: u32, instrument: &str, notes: serde_json::Value) -> Track {
        serde_json::from_value(serde_json::json!({
            "id": id,
            "name": format!("Track {id}"),
            "instrument": instrument,
            "clips": [{ "id": id * 100, "start_bars": 0.0, "length_bars": 1.0, "notes": notes, "loop_clip": false }],
        }))
        .expect("test track")
    }

    pub(crate) fn one_note(velocity: f32) -> serde_json::Value {
        serde_json::json!([{ "pitch": 57, "start_beats": 0.0, "length_beats": 2.0, "velocity": velocity }])
    }

    pub(crate) fn session(tracks: Vec<Track>) -> Session {
        let mut s = crate::project::blank_session();
        s.tracks = tracks;
        s
    }

    fn seconds(samples: &[f32]) -> f64 {
        samples.len() as f64 / 2.0 / super::SAMPLE_RATE as f64
    }

    #[test]
    fn a_short_excerpt_keeps_only_its_own_frames() {
        let lead = track(1, "sine(@pitch) -> adsr(0.01, 0.1, 0.8, 0.1)", one_note(0.8));
        let song = session(vec![lead]);
        let base = crate::plugins::plugins_dir();
        let full = super::render_mix(&song, &base, None).unwrap();
        let clip = super::render_mix_range(&song, &base, 11_013..11_037).unwrap();
        assert_eq!(clip, &full[11_013 * 2..11_037 * 2]);
        assert!(clip.capacity() < 11_013 * 2, "allocated space for the lead-in");
        let end = (full.len() / 2) as u64;
        assert!(super::render_mix_range(&song, &base, end..end + 1).unwrap().is_empty());
    }

    #[test]
    fn a_reverb_tail_rings_out_after_the_song_ends() {
        let mut wet = track(1, "sine(@pitch) -> adsr(0.01, 0.1, 0.8, 0.1)", one_note(0.8));
        wet.effects = vec![serde_json::from_value(serde_json::json!({ "kind": "reverb", "params": [0.8, 0.2, 0.5] })).unwrap()];
        let song = session(vec![wet]);
        let song_end = crate::estimate_duration_seconds(&song);
        let samples = super::render_mix(&song, &crate::plugins::plugins_dir(), None).expect("render");

        assert!(seconds(&samples) > song_end + 1.0, "the tail was cut at {:.2} s", seconds(&samples));
        let last_tenth = &samples[samples.len() - super::SAMPLE_RATE as usize / 10 * 2..];
        assert!(last_tenth.iter().all(|v| v.abs() < lovelace::audio::QUIET_LEVEL), "the render ends while the tail still sounds");
    }

    #[test]
    fn an_echo_that_arrives_after_a_silence_is_still_rendered() {
        // A short note near the end of the bar, through a fully wet 1.5 s
        // delay. The echo arrives well after the song's end, after a silence.
        let mut late = track(1, "sine(@pitch) -> adsr(0.001, 0.01, 1, 0.01)", serde_json::json!([
            { "pitch": 69, "start_beats": 3.5, "length_beats": 0.25, "velocity": 0.9 }
        ]));
        late.effects = vec![serde_json::from_value(serde_json::json!({ "kind": "delay", "params": [1.5, 0.0, 1.0] })).unwrap()];
        let song = session(vec![late]);
        let song_end = crate::estimate_duration_seconds(&song);
        let samples = super::render_mix(&song, &crate::plugins::plugins_dir(), None).expect("render");
        let after_end = &samples[(song_end * super::SAMPLE_RATE as f64) as usize * 2..];
        let peak = after_end.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(peak > 0.01, "the echo after the song's end is missing: peak {peak}");

        // The delay is fully wet, so the first sound is the echo: the note's
        // start at beat 3.5 (1.75 s at 120 BPM) plus 1.5 s. A render that drops
        // or repeats frames where the tail begins moves it.
        let expected = ((1.75 + 1.5) * super::SAMPLE_RATE as f64) as usize;
        let first_audible = samples.chunks(2).position(|f| f[0].abs() > 1e-3).expect("the echo sounds");
        assert!(
            (expected..expected + 8).contains(&first_audible),
            "the echo starts at frame {first_audible}, expected {expected}"
        );
    }

    #[test]
    fn a_dry_song_ends_soon_after_its_last_note() {
        let dry = track(1, "sine(@pitch) -> adsr(0.01, 0.1, 0.8, 0.1)", one_note(0.8));
        let song = session(vec![dry]);
        let song_end = crate::estimate_duration_seconds(&song);
        let samples = super::render_mix(&song, &crate::plugins::plugins_dir(), None).expect("render");
        assert!(seconds(&samples) < song_end + 1.0, "a dry song rendered {:.2} s", seconds(&samples));
    }

    /// Bounce through the `bounce_session` command and read the WAV back.
    /// The file is 32-bit float, so the samples are the mix exactly, with no
    /// dither noise.
    pub(crate) fn bounce(session: &Session) -> Vec<f32> {
        let path = std::env::temp_dir().join(format!(
            "lovelace_mixdown_{}_{:?}.wav",
            std::process::id(),
            std::thread::current().id()
        ));
        let float = crate::export::ExportOptions { format: crate::export::ExportFormat::Wav32Float, normalize: None, sample_rate: None };
        crate::bounce_session(session.clone(), path.to_string_lossy().into_owned(), 0.0, 0.0, Some(float))
            .expect("bounce");
        let wav = lovelace::audio::sample::SampleData::load_wav(&path).expect("read bounce");
        let _ = std::fs::remove_file(&path);
        wav.buffer.clone()
    }

    fn peak(samples: &[f32]) -> f32 {
        samples.iter().fold(0.0f32, |m, s| m.max(s.abs()))
    }

    #[test]
    fn a_fader_above_unity_makes_the_track_louder() {
        let unity = session(vec![track(1, "sine(@pitch)", one_note(0.8))]);
        let mut boosted = unity.clone();
        boosted.tracks[0].volume = 2.0;
        let (a, b) = (peak(&bounce(&unity)), peak(&bounce(&boosted)));
        assert!(a > 0.05 && a < 0.45, "unity level should leave headroom, got {a}");
        assert!((b / a - 2.0).abs() < 0.02, "a fader at 2.0 should double the level: {a} -> {b}");
    }

    #[test]
    fn the_fader_scales_the_sound_without_changing_its_tone() {
        // The filter cutoff follows note velocity, so a fader that scaled
        // velocity would also darken the sound.
        let instrument = "saw(@pitch) -> lpf_vel(300, 6000, 0.2)";
        let full = session(vec![track(1, instrument, one_note(0.9))]);
        let mut half = full.clone();
        half.tracks[0].volume = 0.5;
        let (full, half) = (bounce(&full), bounce(&half));
        assert_eq!(full.len(), half.len());
        let scale = peak(&full);
        let max_err = full.iter().zip(&half).map(|(f, h)| (f * 0.5 - h).abs()).fold(0.0f32, f32::max);
        assert!(scale > 0.05, "the test tone must be audible, peak {scale}");
        assert!(max_err < scale * 1e-4, "half fader must be exactly half the signal, max error {max_err} of peak {scale}");
    }

    /// One note per track, each in its own beat, so the energy of each beat
    /// tells which track was heard.
    fn three_tracks_in_turn() -> Session {
        let note_at = |beat: f64| serde_json::json!([{ "pitch": 57, "start_beats": beat, "length_beats": 0.5, "velocity": 0.8 }]);
        session(vec![
            track(1, "sine(@pitch)", note_at(0.0)),
            track(2, "sine(@pitch)", note_at(1.0)),
            track(3, "sine(@pitch)", note_at(2.0)),
        ])
    }

    /// Peak of each of the first three beats (120 BPM).
    fn beat_peaks(samples: &[f32]) -> [f32; 3] {
        let beat = 22050 * 2;
        [0, 1, 2].map(|b| peak(&samples[b * beat + 2000..(b * beat + 18000).min(samples.len())]))
    }

    #[test]
    fn solo_mute_and_solo_defeat_choose_the_tracks_in_a_bounce() {
        let mut s = three_tracks_in_turn();
        s.tracks[0].solo = true;
        s.tracks[2].solo_defeat = true;
        let [a, b, c] = beat_peaks(&bounce(&s));
        assert!(a > 0.05, "the soloed track plays, got {a}");
        assert!(b < 1e-4, "an unsoloed track is silent while another is soloed, got {b}");
        assert!(c > 0.05, "a solo-defeat track plays through the solo, got {c}");

        s.tracks[2].muted = true;
        let [_, _, c] = beat_peaks(&bounce(&s));
        assert!(c < 1e-4, "mute silences even a solo-defeat track, got {c}");
    }

    #[test]
    fn master_volume_and_mute_scale_the_bounce() {
        let s = three_tracks_in_turn();
        let mut half = s.clone();
        half.master_volume = 0.5;
        let mut muted = s.clone();
        muted.master_muted = true;
        let full = peak(&bounce(&s));
        assert!((peak(&bounce(&half)) - full * 0.5).abs() < full * 1e-3, "master 0.5 halves the bounce");
        assert_eq!(peak(&bounce(&muted)), 0.0, "master mute silences the bounce");
    }

    #[test]
    fn a_folder_fader_scales_its_members() {
        let mut s = three_tracks_in_turn();
        let mut folder = track(9, "sine(@pitch)", serde_json::json!([]));
        folder.is_group = true;
        folder.clips.clear();
        folder.volume = 0.5;
        s.tracks.push(folder);
        let before = beat_peaks(&bounce(&s));
        s.tracks[0].group_id = Some(9);
        let after = beat_peaks(&bounce(&s));
        assert!((after[0] - before[0] * 0.5).abs() < before[0] * 1e-3, "folder at 0.5 halves its member");
        assert!((after[1] - before[1]).abs() < 1e-6, "tracks outside the folder are untouched");
    }

    fn faded() -> Session {
        let mut s = session(vec![
            track(1, "saw(@pitch) -> lpf_vel(300, 6000, 0.2)", one_note(0.9)),
            track(2, "sine(@pitch) -> lpf(2000, 0.1)", serde_json::json!([{ "pitch": 64, "start_beats": 1.0, "length_beats": 2.0, "velocity": 0.7 }])),
        ]);
        s.tracks[0].volume = 1.4;
        s.tracks[0].pan = 0.3;
        s.tracks[1].volume = 0.5;
        s.tracks[1].pan = -0.6;
        s.master_volume = 0.8;
        s.master_pan = 0.4;
        s.master_effects = serde_json::from_value(serde_json::json!([{ "kind": "lpf", "params": [6000.0, 0.1] }])).unwrap();
        s
    }

    #[test]
    fn the_lace_text_writes_the_fader_as_a_fader_stage() {
        let lace = faded().to_lace().unwrap();
        assert!(lace.contains("|> fader(1.4)"), "track fader missing:\n{lace}");
        assert!(lace.contains("|> fader(0.5)"), "track fader missing:\n{lace}");
        assert!(!lace.contains("volume("), "a fader is not velocity scaling:\n{lace}");
        assert!(lace.contains("-> lpf(6000.0, 0.1) -> fader(0.8) }"), "master fader ends the master chain:\n{lace}");
    }

    #[test]
    fn a_muted_master_and_a_master_curve_are_master_fader_stages() {
        let mut s = faded();
        s.master_muted = true;
        assert!(s.to_lace().unwrap().contains("-> fader(0) }"), "master mute is a zero fader");
        s.master_muted = false;
        s.master_effects.clear();
        s.master_automation.insert("volume".into(), serde_json::from_value(serde_json::json!([{ "beat": 0.0, "value": 1.0 }, { "beat": 4.0, "value": 0.2 }])).unwrap());
        let lace = s.to_lace().unwrap();
        assert!(lace.contains("master { mix -> fader(line { 0: 1.0, 1.0bars: 0.2 }) }"), "master curve:\n{lace}");
    }

    #[test]
    fn rendering_the_lace_text_sounds_like_playback() {
        let s = faded();
        let text = lovelace::render_to_samples_with_base(
            &s.to_lace().unwrap(),
            std::env::temp_dir(),
            &lovelace::RenderConfig { sample_rate: 44100.0, duration_seconds: 0.0, channels: 2, rng_seed: None },
        )
        .unwrap();
        let mixed = super::render_mix(&s, &std::env::temp_dir(), None).unwrap();
        let n = text.len().min(mixed.len());
        let scale = peak(&mixed);
        let max_err = text[..n].iter().zip(&mixed[..n]).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
        assert!(scale > 0.05, "the session is audible");
        assert!(max_err < scale * 1e-4, "the .lace text must mix like playback: error {max_err} of {scale}");
    }

    /// A pad that plays a chord and, over it, a note of another length, with
    /// drive and a compressor. A kick plays on every beat.
    fn chord_pad_song() -> Session {
        let chord = serde_json::json!([
            { "pitch": 57, "start_beats": 0.0, "length_beats": 4.0, "velocity": 0.8 },
            { "pitch": 60, "start_beats": 0.0, "length_beats": 4.0, "velocity": 0.8 },
            { "pitch": 64, "start_beats": 0.0, "length_beats": 4.0, "velocity": 0.8 },
            { "pitch": 69, "start_beats": 1.0, "length_beats": 2.0, "velocity": 0.7 },
        ]);
        let hits: Vec<serde_json::Value> = (0..4)
            .map(|b| serde_json::json!({ "pitch": 36, "start_beats": b as f64, "length_beats": 0.25, "velocity": 0.9 }))
            .collect();
        let kick = track(1, "sine(@pitch) -> adsr(0.001, 0.1, 0.0, 0.05)", serde_json::Value::Array(hits));
        let mut pad = track(2, "saw(@pitch) -> adsr(0.01, 0.1, 0.7, 0.2)", chord);
        pad.name = "Pad".into();
        pad.effects = serde_json::from_value(serde_json::json!([
            { "kind": "drive", "params": [0.6, 1.0] },
            { "kind": "compress", "params": [-24.0, 4.0, 0.005, 0.1] },
        ]))
        .unwrap();
        session(vec![kick, pad])
    }

    /// Both texts of `s` play what the bounce plays, and the song text reads
    /// back to one pad with one effect chain.
    fn assert_the_text_plays_the_bounce(s: &Session) {
        let mixed = super::render_mix(s, &std::env::temp_dir(), None).unwrap();
        let scale = peak(&mixed);
        assert!(scale > 0.05, "the song is audible");
        for text in [s.to_lace().unwrap(), s.to_song_text().unwrap()] {
            let played = lovelace::render_to_samples_with_base(
                &text,
                std::env::temp_dir(),
                &lovelace::RenderConfig { sample_rate: 44100.0, duration_seconds: 0.0, channels: 2, rng_seed: None },
            )
            .unwrap();
            let n = played.len().min(mixed.len());
            let worst = played[..n].iter().zip(&mixed[..n]).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
            assert!(worst < scale * 1e-4, "the text departs from the bounce by {worst} of {scale}:\n{text}");
        }
        let text = s.to_song_text().unwrap();
        let back = crate::lace_import::import_lace_source(&text, None).unwrap();
        let pads: Vec<_> = back.tracks.iter().filter(|t| t.name == "Pad").collect();
        assert_eq!(pads.len(), 1, "the pad reads back as one track:\n{text}");
        let kinds = |t: &Track| s.track_effects(t).iter().map(|e| e.kind.clone()).collect::<Vec<_>>();
        assert_eq!(kinds(pads[0]), kinds(&s.tracks[1]), "the pad keeps one effect chain:\n{text}");
    }

    #[test]
    fn a_chord_track_plays_its_effects_once_in_the_text_as_in_the_bounce() {
        assert_the_text_plays_the_bounce(&chord_pad_song());
    }

    #[test]
    fn a_ducked_chord_track_plays_its_effects_once_in_the_text_as_in_the_bounce() {
        let mut s = chord_pad_song();
        s.ducks = serde_json::from_value(serde_json::json!([
            { "trigger": "t_1", "target": "t_2", "amount_db": -9.0, "attack_ms": 5.0, "release_ms": 120.0 }
        ]))
        .unwrap();
        assert_the_text_plays_the_bounce(&s);
    }

    #[test]
    fn a_chord_track_with_a_send_plays_its_effects_once_in_the_text_as_in_the_bounce() {
        let mut s = chord_pad_song();
        s.tracks[1].sends = vec![crate::session::Send { bus: "Room".into(), gain_db: Some(-6.0), ..Default::default() }];
        s.buses = serde_json::from_value(serde_json::json!([
            { "id": 1, "name": "Room", "effects": [{ "kind": "reverb", "params": [0.5, 0.4, 1.0] }], "modified": true }
        ]))
        .unwrap();
        assert_the_text_plays_the_bounce(&s);
    }

    #[test]
    fn a_chord_track_with_an_effect_curve_plays_its_effects_once_in_the_text_as_in_the_bounce() {
        let mut s = chord_pad_song();
        s.tracks[1].effects[0].param_automation.insert(
            0,
            serde_json::from_value(serde_json::json!([{ "beat": 0.0, "value": 0.1 }, { "beat": 4.0, "value": 0.9 }])).unwrap(),
        );
        assert_the_text_plays_the_bounce(&s);
    }

    #[test]
    fn a_track_with_a_graph_synth_is_a_plain_input_of_the_mix() {
        // The importer keeps `s_4` as a graph synth, because its filter
        // follows the velocity. Its delay and reverb make it no plain input.
        let text = "synth s_4 {\n  out = saw(@pitch) -> lpf(700 + @velocity*3200, 0.4) -> delay(0.36, 0.28, 0.24) -> reverb(0.6, 0.25, 0.18)\n}\n\
                    pattern p_4 = {\n  C5:4 >> A#4:4\n}\n\
                    track t_4 {\n  s_4 plays p_4\n}\n\
                    section main {\n  t_4:1bars\n}\n\
                    song s {\n  structure { main }\n}\n\
                    play(s)\n";
        let mut session = crate::lace_import::import_lace_source(text, None).expect("import");
        // The mix program names the track's synth `s_<id>`, which is also
        // the name of the graph synth when the id is 4.
        session.tracks[0].id = 4;
        let plan = super::MixPlan::of(&session).expect("plan");
        plan.compile_mixer(&std::env::temp_dir()).map(|_| ()).expect("the mix program compiles");
    }

    /// A low-pass at 8 kHz on a held saw, for three bars at 120 BPM. With
    /// `curve`, a curve on the cutoff holds 300 Hz from bar 2 on.
    fn filtered_saw(curve: bool) -> Session {
        let mut t = track(1, "saw(@pitch)", serde_json::json!([{ "pitch": 45, "start_beats": 0.0, "length_beats": 12.0, "velocity": 0.8 }]));
        t.clips[0].length_bars = 3.0;
        let mut lpf = crate::session::EffectSpec { kind: "lpf".into(), params: vec![8000.0, 0.1], ..Default::default() };
        if curve {
            lpf.param_automation.insert(0, vec![
                crate::session::AutoPoint { beat: 8.0, value: 300.0, curve: Default::default() },
                crate::session::AutoPoint { beat: 12.0, value: 300.0, curve: Default::default() },
            ]);
        }
        t.effects = vec![lpf];
        session(vec![t])
    }

    #[test]
    fn before_the_first_point_of_an_effect_curve_the_effect_plays_the_value_on_its_control() {
        let base = crate::plugins::plugins_dir();
        let curved = super::render_mix(&filtered_saw(true), &base, None).expect("render");
        let plain = super::render_mix(&filtered_saw(false), &base, None).expect("render");
        let bar = 2 * 44_100 * 2;
        let rms = |x: &[f32]| (x.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / x.len() as f64).sqrt();
        let first_two_bars = 0..2 * bar - 2000;
        let diff: Vec<f32> = curved[first_two_bars.clone()].iter().zip(&plain[first_two_bars.clone()]).map(|(a, b)| a - b).collect();
        let off = rms(&diff) / rms(&plain[first_two_bars]);
        assert!(off < 1e-3, "before the curve's first point, the sound is {:.1} % off the value on the control", off * 100.0);
        let slope = |x: &[f32]| rms(&x.chunks(2).collect::<Vec<_>>().windows(2).map(|w| w[1][0] - w[0][0]).collect::<Vec<_>>());
        let third = 2 * bar + 8000..3 * bar - 2000;
        assert!(slope(&curved[third.clone()]) < slope(&plain[third]) * 0.3, "from the first point on, the curve darkens the saw");
    }

    #[test]
    fn imported_bus_and_send_text_names_one_input_per_track_in_the_mix() {
        let endpoints: std::collections::HashMap<String, Vec<String>> =
            [("t_3", "\"t_3\""), ("t_1", "\"t_1\"")].iter().map(|(a, b)| (a.to_string(), vec![b.to_string()])).collect();
        let bus = "bus pad_bus {\n  inputs: [t_3_0, t_1, t_3_1, t_3_2]\n}";
        assert_eq!(Session::remap_routing_source(bus, &endpoints), "bus pad_bus {\n  inputs: [\"t_3\", \"t_1\"]\n}");
        assert_eq!(Session::remap_routing_source("send(t_3_1, verb)", &endpoints), "send(\"t_3\", verb)");
    }

    /// An imported song with every kind of node and effect a mix program
    /// can hold, see `scripts/fixtures/every_mix_kind.lace`.
    pub(crate) fn every_mix_kind() -> Session {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/fixtures/every_mix_kind.lace");
        crate::lace_import::import_lace_file(&path).expect("the fixture imports")
    }

    /// A song whose master block mixes a bus by name, so the importer keeps
    /// the block as text.
    pub(crate) const BUS_MASTER_SONG: &str = "const BPM = 120\n\
        synth keys { out = saw(@pitch) -> adsr(0.01, 0.1, 0.7, 0.1) }\n\
        pattern chords = { [C4 E4 G4]:2 >> [A3 C4 E4]:2 }\n\
        track t_1 { keys plays chords }\n\
        bus room { inputs: [t_1] -> reverb(0.4, 0.5, 0.3) }\n\
        master {\n  mix [\n    room: -3db,\n  ]\n  -> compress(ratio: 2, threshold: -10db)\n}\n\
        section main { t_1:2bars }\n\
        song tune { ctx tempo = BPM\n structure { main } }\n\
        play(tune)\n";

    /// A low-pass that a person adds to the master of [`BUS_MASTER_SONG`].
    fn kept_master_with_an_lpf() -> (Session, Session) {
        let song = crate::lace_import::import_lace_source(BUS_MASTER_SONG, None).expect("the song imports");
        assert!(song.preserved.regions.iter().any(|r| r.kind == crate::session::PreservedKind::Master), "the master block is kept as text");
        assert!(song.master_effects.is_empty(), "the compressor stays in the block");
        let mut edited = song.clone();
        edited.master_effects = serde_json::from_value(serde_json::json!([{ "kind": "lpf", "params": [300.0, 0.1] }])).unwrap();
        (song, edited)
    }

    #[test]
    fn an_effect_added_to_a_kept_master_block_is_heard_in_the_bounce_and_the_text() {
        let base = crate::plugins::plugins_dir();
        let (song, edited) = kept_master_with_an_lpf();
        let (before, after) = (super::render_mix(&song, &base, None).unwrap(), super::render_mix(&edited, &base, None).unwrap());
        let scale = peak(&before);
        let moved = before.iter().zip(&after).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
        assert!(moved > scale * 0.1, "the low-pass changes the bounce by only {moved} of {scale}");
        for text in [edited.to_lace().unwrap(), edited.to_song_text().unwrap()] {
            let played = lovelace::render_to_samples_with_base(
                &text,
                &base,
                &lovelace::RenderConfig { sample_rate: 44100.0, duration_seconds: 0.0, channels: 2, rng_seed: None },
            )
            .unwrap();
            let n = played.len().min(after.len());
            let worst = played[..n].iter().zip(&after[..n]).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
            assert!(worst < scale * 1e-4, "the text departs from the bounce by {worst} of {scale}:\n{text}");
        }
    }

    #[test]
    fn an_effect_added_to_a_kept_master_block_reads_back_into_the_master_rack() {
        let (_, edited) = kept_master_with_an_lpf();
        let text = edited.to_song_text().unwrap();
        let back = crate::lace_import::import_lace_source(&text, None).unwrap();
        assert_eq!(back.master_effects, edited.master_effects, "the master rack reads back\n{text}");
        assert_eq!(back.to_song_text().unwrap(), text, "a second write gives the same text");
        let mut off = edited.clone();
        off.master_effects[0].enabled = false;
        let text = off.to_song_text().unwrap();
        assert_eq!(crate::lace_import::import_lace_source(&text, None).unwrap().master_effects, off.master_effects, "an effect that is off reads back\n{text}");
    }

    #[test]
    fn a_hand_written_master_block_writes_back_as_it_was() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/fixtures/every_mix_kind.lace");
        let source = std::fs::read_to_string(&path).unwrap();
        let block = &source[source.find("master {").unwrap()..];
        let block = &block[..=block.find("\n}").unwrap() + 1];
        let song = every_mix_kind();
        assert!(song.master_effects.is_empty(), "the hand-written stages stay in the block");
        assert!(song.to_song_text().unwrap().contains(block), "the master block is written as it was");
    }

    /// When a new mixer, built from the same song as the playing one, takes
    /// over its state mid-song, it plays on bit for bit as the playing one
    /// does: every delay line, envelope, duck, LFO phase and fader ramp
    /// carries over.
    #[test]
    fn a_new_mixer_of_the_same_song_plays_on_bit_for_bit_as_the_playing_one() {
        let base = crate::plugins::plugins_dir();
        let song = every_mix_kind();
        let render = super::render_mix_keeping_tracks(&song, &base, None, true, false).expect("render");
        let plan = &render.plan;
        let start = |mixer: &mut super::Mixer| {
            for (i, p) in plan.strip_params(&plan.view).into_iter().enumerate() {
                mixer.set_strip(i, p);
            }
            mixer.set_master(plan.view.master());
        };
        // `old` plays on with no swap. `taken` plays the same until the swap,
        // when the new mixer takes over its state and it stops.
        let (mut old, mut taken) = (plan.compile_mixer(&base).expect("mixer"), plan.compile_mixer(&base).expect("mixer"));
        start(&mut old);
        start(&mut taken);
        let frames = old.block_frames();
        let mut played = vec![0.0f32; frames * old.channels()];
        let stems = |b: usize| -> Vec<&[f32]> { render.tracks.iter().map(|t| &t[b * frames * 2..(b + 1) * frames * 2]).collect() };
        // A fader moves just before the swap, so its ramp is still running.
        let swap_at = 300;
        for b in 0..swap_at {
            if b == swap_at - 1 {
                old.set_strip(0, lovelace::audio::mixer::StripParams { gain: 0.3, ..Default::default() });
                taken.set_strip(0, lovelace::audio::mixer::StripParams { gain: 0.3, ..Default::default() });
            }
            old.process(&stems(b), &mut played);
            taken.process(&stems(b), &mut played);
        }
        let mut new = plan.compile_mixer(&base).expect("mixer");
        start(&mut new);
        new.set_strip(0, lovelace::audio::mixer::StripParams { gain: 0.3, ..Default::default() });
        new.seek(taken.position());
        let hand_over = lovelace::audio::mixer::MixerHandOver::between(&taken.layout(), &new.layout());
        new.adopt_state(&mut taken, &hand_over, 0);
        let mut swapped = played.clone();
        let mut first_off = None;
        for b in swap_at..swap_at + 400 {
            old.process(&stems(b), &mut played);
            new.process(&stems(b), &mut swapped);
            assert!(played.iter().all(|v| v.is_finite()), "the song plays finite samples");
            if first_off.is_none() && played.iter().zip(&swapped).any(|(a, b)| a.to_bits() != b.to_bits()) {
                first_off = Some(b - swap_at);
            }
        }
        assert_eq!(first_off, None, "the new mixer departs from the playing one this many blocks after the swap");
    }

    /// A kick on every beat ducks a held pad by 12 dB. When the pad gains
    /// its first effect, a gain at 0 dB, the new mixer has a node more on
    /// the pad's way. The duck still holds, so the pad sounds as before.
    #[test]
    fn a_duck_keeps_holding_when_the_track_it_lowers_gains_its_first_effect() {
        let base = crate::plugins::plugins_dir();
        let hits: Vec<serde_json::Value> =
            (0..16).map(|b| serde_json::json!({ "pitch": 36, "start_beats": b as f64, "length_beats": 0.25, "velocity": 0.9 })).collect();
        let mut kick = track(1, "sine(@pitch) -> adsr(0.001, 0.1, 0.0, 0.05)", serde_json::Value::Array(hits));
        kick.clips[0].length_bars = 4.0;
        let mut pad = track(2, "saw(@pitch)", serde_json::json!([{ "pitch": 45, "start_beats": 0.0, "length_beats": 16.0, "velocity": 0.8 }]));
        pad.clips[0].length_bars = 4.0;
        let mut song = session(vec![kick, pad]);
        song.ducks = serde_json::from_value(serde_json::json!([
            { "trigger": "t_1", "target": "t_2", "amount_db": -12.0, "attack_ms": 30.0, "release_ms": 300.0 }
        ]))
        .unwrap();
        let mut edited = song.clone();
        edited.tracks[1].effects = vec![crate::session::EffectSpec { kind: "gain".into(), params: vec![0.0], ..Default::default() }];

        let render = super::render_mix_keeping_tracks(&song, &base, None, true, false).expect("render");
        let start = |plan: &super::MixPlan, mixer: &mut super::Mixer| {
            for (i, p) in plan.strip_params(&plan.view).into_iter().enumerate() {
                mixer.set_strip(i, p);
            }
            mixer.set_master(plan.view.master());
        };
        // `old` plays on with no edit. `taken` plays the same until the edit,
        // when the new mixer takes over its state.
        let (mut old, mut taken) = (render.plan.compile_mixer(&base).expect("mixer"), render.plan.compile_mixer(&base).expect("mixer"));
        start(&render.plan, &mut old);
        start(&render.plan, &mut taken);
        let frames = old.block_frames();
        let stems = |b: usize| -> Vec<&[f32]> { render.tracks.iter().map(|t| &t[b * frames * 2..(b + 1) * frames * 2]).collect() };
        let mut played = vec![0.0f32; frames * old.channels()];
        // Just after the third beat's hit, the duck holds the pad down.
        let swap_at = (2.05 * 22_050.0) as usize / frames;
        for b in 0..swap_at {
            old.process(&stems(b), &mut played);
            taken.process(&stems(b), &mut played);
        }
        let plan = super::MixPlan::of(&edited).expect("plan");
        let mut new = plan.compile_mixer(&base).expect("mixer");
        start(&plan, &mut new);
        new.seek(taken.position());
        let hand_over = lovelace::audio::mixer::MixerHandOver::between(&taken.layout(), &new.layout());
        new.adopt_state(&mut taken, &hand_over, 0);
        let mut swapped = played.clone();
        let mut largest = 0.0f32;
        let mut loudest = 0.0f32;
        for b in swap_at..swap_at + 16 {
            old.process(&stems(b), &mut played);
            new.process(&stems(b), &mut swapped);
            largest = played.iter().zip(&swapped).map(|(a, b)| (a - b).abs()).fold(largest, f32::max);
            loudest = played.iter().map(|a| a.abs()).fold(loudest, f32::max);
        }
        assert!(largest < loudest * 1e-3, "the pad departs by {largest} from the ducked pad, which peaks at {loudest}");
    }

    /// For every effect of the catalogue: a new mixer that takes over the
    /// state of a playing one plays on sample for sample as the playing one
    /// does. So a change that brings a new mixer keeps reverb tails, echoes,
    /// envelopes and LFOs where they are.
    #[test]
    fn a_new_mixer_that_takes_over_the_state_of_a_playing_one_plays_on_as_it_does() {
        let base = std::env::temp_dir();
        let mut kinds = std::collections::HashSet::new();
        let mut failed = Vec::new();
        for m in crate::live::drag_bench::catalogue_moves() {
            if !kinds.insert(m.kind.clone()) {
                continue;
            }
            let effect = crate::session::EffectSpec { kind: m.kind.clone(), params: m.params.clone(), ..Default::default() };
            let song = crate::live::drag_bench::plucked_saw(vec![effect]);
            let render = super::render_mix_keeping_tracks(&song, &base, None, true, false).expect("render");
            let plan = &render.plan;
            let start = |mixer: &mut super::Mixer| {
                for (i, p) in plan.strip_params(&plan.view).into_iter().enumerate() {
                    mixer.set_strip(i, p);
                }
                mixer.set_master(plan.view.master());
            };
            let (mut old, mut taken) = (plan.compile_mixer(&base).expect("mixer"), plan.compile_mixer(&base).expect("mixer"));
            start(&mut old);
            start(&mut taken);
            let frames = old.block_frames();
            let mut block = vec![0.0f32; frames * old.channels()];
            let stem = |b: usize| &render.tracks[0][b * frames * 2..(b + 1) * frames * 2];
            for b in 0..150 {
                old.process(&[stem(b)], &mut block);
                taken.process(&[stem(b)], &mut block);
            }
            let mut new = plan.compile_mixer(&base).expect("mixer");
            start(&mut new);
            new.seek(taken.position());
            let hand_over = lovelace::audio::mixer::MixerHandOver::between(&taken.layout(), &new.layout());
            new.adopt_state(&mut taken, &hand_over, 0);
            let mut other = block.clone();
            let mut differs = false;
            for b in 150..300 {
                old.process(&[stem(b)], &mut block);
                new.process(&[stem(b)], &mut other);
                differs |= block != other;
            }
            if differs {
                failed.push(m.kind.clone());
            }
        }
        assert!(failed.is_empty(), "a new mixer does not play on from these effects: {failed:?}");
    }

    /// The frame where a fully wet delay's first echo of one short note at
    /// beat 0 starts, at `bpm`.
    fn first_echo_frame(bpm: f64, delay: serde_json::Value) -> usize {
        let mut t = track(1, "sine(@pitch) -> adsr(0.001, 0.01, 1, 0.01)", serde_json::json!([
            { "pitch": 69, "start_beats": 0.0, "length_beats": 0.05, "velocity": 0.9 }
        ]));
        t.effects = vec![serde_json::from_value(delay).unwrap()];
        let mut song = session(vec![t]);
        song.bpm = bpm;
        let samples = super::render_mix(&song, &crate::plugins::plugins_dir(), None).expect("render");
        samples.chunks(2).position(|f| f[0].abs() > 1e-3).expect("the echo sounds")
    }

    #[test]
    fn a_delay_that_follows_the_tempo_echoes_a_beat_later_at_any_tempo() {
        let one_beat = serde_json::json!({ "kind": "delay", "params": [0.25, 0.0, 1.0, 1.0] });
        for bpm in [120.0, 90.0] {
            let expected = (60.0 / bpm * super::SAMPLE_RATE as f64) as usize;
            let echo = first_echo_frame(bpm, one_beat.clone());
            assert!((expected..expected + 8).contains(&echo), "at {bpm} BPM the echo starts at frame {echo}, expected {expected}");
        }
    }

    #[test]
    fn a_delay_in_seconds_keeps_its_time_when_the_tempo_changes() {
        let quarter_second = serde_json::json!({ "kind": "delay", "params": [0.25, 0.0, 1.0] });
        let expected = (0.25 * super::SAMPLE_RATE as f64) as usize;
        for bpm in [120.0, 90.0] {
            let echo = first_echo_frame(bpm, quarter_second.clone());
            assert!((expected..expected + 8).contains(&echo), "at {bpm} BPM the echo starts at frame {echo}, expected {expected}");
        }
    }

    #[test]
    fn an_effect_curve_follows_a_tempo_change_inside_the_song() {
        // 120 BPM, then 60 BPM from bar 1. Bar 1 starts at 2 s and bar 2 at
        // 6 s. A fader effect falls from 1 at bar 1 to 0 at bar 2, so it is
        // at half its level at 4 s, in the middle of the fall.
        let mut t = track(1, "sine(@pitch)", serde_json::json!([
            { "pitch": 69, "start_beats": 0.0, "length_beats": 12.0, "velocity": 0.9 }
        ]));
        t.clips[0].length_bars = 3.0;
        t.effects = vec![serde_json::from_value(serde_json::json!({
            "kind": "fader", "params": [1.0],
            "param_automation": { "0": [{ "beat": 4.0, "value": 1.0 }, { "beat": 8.0, "value": 0.0 }] },
        })).unwrap()];
        let mut song = session(vec![t]);
        song.tempo_changes = vec![crate::session::TempoChange { bar: 1.0, bpm: 60.0, time_signature: None }];
        let samples = super::render_mix(&song, &crate::plugins::plugins_dir(), None).expect("render");
        let level_at = |seconds: f64| {
            let start = (seconds * super::SAMPLE_RATE as f64) as usize * 2;
            peak(&samples[start..start + 2 * 2205])
        };
        let (full, middle) = (level_at(1.0), level_at(4.0));
        assert!(full > 0.05, "the note sounds before the fall");
        assert!((middle / full - 0.5).abs() < 0.05, "at 4 s the fader is at {} of full, expected 0.5", middle / full);
    }

    #[test]
    fn a_delay_that_follows_the_tempo_follows_a_tempo_change_inside_the_song() {
        // 120 BPM, then 60 BPM from bar 1. The note at beat 4 sounds at 2 s,
        // and its echo one 60 BPM beat later.
        let mut t = track(1, "sine(@pitch) -> adsr(0.001, 0.01, 1, 0.01)", serde_json::json!([
            { "pitch": 69, "start_beats": 4.0, "length_beats": 0.05, "velocity": 0.9 }
        ]));
        t.clips[0].length_bars = 3.0;
        t.effects = vec![serde_json::from_value(serde_json::json!({ "kind": "delay", "params": [0.25, 0.0, 1.0, 1.0] })).unwrap()];
        let mut song = session(vec![t]);
        song.tempo_changes = vec![crate::session::TempoChange { bar: 1.0, bpm: 60.0, time_signature: None }];
        let samples = super::render_mix(&song, &crate::plugins::plugins_dir(), None).expect("render");
        let echo = samples.chunks(2).position(|f| f[0].abs() > 1e-3).expect("the echo sounds");
        let expected = 3 * super::SAMPLE_RATE as usize;
        assert!((expected..expected + 8).contains(&echo), "the echo starts at frame {echo}, expected {expected}");
    }
}
