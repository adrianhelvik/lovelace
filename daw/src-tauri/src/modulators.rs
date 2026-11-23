//! Modulators on the values of an effect in a rack, and how the song text
//! writes them: `lpf(800.0 ~ lfo(1/4) * 2oct, 0.3)`.
//!
//! A [`Modulator`] is one moving source with the values it moves, each with
//! its own amount. The text writes the source again at every value it moves.
//! A reader groups the same source on several values of one effect back into
//! one modulator. See `lovelace::audio::effect_mod` for the engine side and
//! for the meaning of each source.

use lovelace::ast::{BinaryOp, CallArg, Expr, UnaryOp};
use serde::{Deserialize, Serialize};

/// How fast a source runs: in Hz, or one cycle per a number of beats.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModRate {
    Hz(f64),
    Beats(f64),
}

/// A moving source.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ModSource {
    /// A repeating wave. `shape` is `"sine"`, `"triangle"`, `"square"`,
    /// `"saw up"` or `"saw down"`. `phase` is in degrees. With `free`, the
    /// wave runs from when playback starts instead of following the song.
    Lfo {
        rate: ModRate,
        #[serde(default = "sine")]
        shape: String,
        #[serde(default)]
        phase: f64,
        #[serde(default)]
        free: bool,
    },
    /// A new value at every cycle of `rate`, gliding over `smooth_ms`.
    Random {
        rate: ModRate,
        #[serde(default)]
        smooth_ms: f64,
        #[serde(default = "one")]
        seed: u64,
    },
    /// Up to sixteen values from -1 to 1, one per cycle of `rate`.
    Steps { rate: ModRate, values: Vec<f64> },
    /// The level of a track (`track`, its id) or a bus (`bus`, its name).
    Follow {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        track: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bus: Option<String>,
        #[serde(default = "follow_attack")]
        attack_ms: f64,
        #[serde(default = "follow_release")]
        release_ms: f64,
    },
}

fn sine() -> String {
    "sine".to_string()
}

fn one() -> u64 {
    1
}

/// The attack of a follower the text leaves out, in ms.
pub const FOLLOW_ATTACK_MS: f64 = 10.0;
/// The release of a follower the text leaves out, in ms.
pub const FOLLOW_RELEASE_MS: f64 = 150.0;

fn follow_attack() -> f64 {
    FOLLOW_ATTACK_MS
}

fn follow_release() -> f64 {
    FOLLOW_RELEASE_MS
}

/// One value a modulator moves: the effect's stored number `param`, by
/// `amount` in the value's terms (see [`unit_of`]).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ModTarget {
    pub param: usize,
    pub amount: f64,
}

/// A moving source on one or more values of an effect.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Modulator {
    pub source: ModSource,
    pub targets: Vec<ModTarget>,
}

/// The unit an amount on stored number `index` of an effect of `kind` is
/// written in: `"oct"` for a frequency, `"db"` for a level, `"%"` of the
/// value's range for the rest. The engine moves the value by the same rule
/// (`lovelace::audio::effect_mod::Scale`). `None` for a value no modulator
/// can move: a choice, such as a filter's slope.
pub fn unit_of(kind: &str, index: usize) -> Option<&'static str> {
    let param = catalogue_param(kind, index)?;
    if param.get("choices").is_some() || (kind == "phaser" && index == 2) {
        return None;
    }
    let unit = param["unit"].as_str().unwrap_or("");
    let min = param["min"].as_f64().unwrap_or(0.0);
    Some(match unit {
        "Hz" if min > 0.0 => "oct",
        "dB" | "dBTP" => "db",
        _ => "%",
    })
}

fn catalogue_param(kind: &str, index: usize) -> Option<&'static serde_json::Value> {
    static CATALOGUE: std::sync::OnceLock<serde_json::Value> = std::sync::OnceLock::new();
    let catalogue = CATALOGUE.get_or_init(|| {
        serde_json::from_str(include_str!("../../src/effectCatalog.json")).expect("effectCatalog.json is valid")
    });
    let effect = catalogue.as_array()?.iter().find(|e| e["kind"] == kind)?;
    effect["params"].get(index)
}

/// A number as a person writes it: `2`, `-1.5`, `0.25`.
fn number(x: f64) -> String {
    let x = (x * 1e6).round() / 1e6;
    if x.fract() == 0.0 {
        format!("{}", x as i64)
    } else {
        format!("{x}")
    }
}

/// The note lengths a rate in beats is written as, as `(denominator,
/// beats of one 1/denominator)`.
const NOTE_LENGTHS: [u32; 12] = [1, 2, 3, 4, 6, 8, 12, 16, 24, 32, 48, 64];

impl ModRate {
    /// The rate as the text writes it: `2hz`, a note length such as `1/4`
    /// or `3/8`, or `1.25beats` for a length no note value gives.
    pub fn to_lace(self) -> String {
        match self {
            ModRate::Hz(hz) => format!("{}hz", number(hz)),
            ModRate::Beats(beats) => {
                let whole = beats / 4.0;
                for d in NOTE_LENGTHS {
                    let n = whole * d as f64;
                    if (n - n.round()).abs() < 1e-9 && n.round() >= 1.0 {
                        return format!("{}/{d}", n.round() as i64);
                    }
                }
                format!("{}beats", number(beats))
            }
        }
    }
}

impl ModSource {
    /// The source as the text writes it after a `~`. A setting at its
    /// default is left out. `track_name` gives the text's name of a track.
    pub fn to_lace(&self, track_name: &dyn Fn(u32) -> String) -> String {
        match self {
            ModSource::Lfo { rate, shape, phase, free } => {
                let mut args = vec![rate.to_lace()];
                if shape != "sine" {
                    args.push(format!("{shape:?}"));
                }
                if *phase != 0.0 {
                    args.push(format!("phase: {}", number(*phase)));
                }
                if *free {
                    args.push("free: true".to_string());
                }
                format!("lfo({})", args.join(", "))
            }
            ModSource::Random { rate, smooth_ms, seed } => {
                let mut args = vec![rate.to_lace()];
                if *smooth_ms > 0.0 {
                    args.push(format!("smooth: {}ms", number(*smooth_ms)));
                }
                if *seed != 1 {
                    args.push(format!("seed: {seed}"));
                }
                format!("random({})", args.join(", "))
            }
            ModSource::Steps { rate, values } => {
                let values: Vec<String> = values.iter().map(|v| number(*v)).collect();
                format!("steps({}, [{}])", rate.to_lace(), values.join(", "))
            }
            ModSource::Follow { track, bus, attack_ms, release_ms } => {
                let name = match (track, bus) {
                    (Some(id), _) => track_name(*id),
                    (None, Some(bus)) => crate::song_text::bus_ident(bus),
                    (None, None) => "none".to_string(),
                };
                let mut args = vec![name];
                if *attack_ms != FOLLOW_ATTACK_MS {
                    args.push(format!("attack: {}ms", number(*attack_ms)));
                }
                if *release_ms != FOLLOW_RELEASE_MS {
                    args.push(format!("release: {}ms", number(*release_ms)));
                }
                format!("follow({})", args.join(", "))
            }
        }
    }
}

/// `base` with every modulator of `modulators` that moves stored number
/// `index` of an effect of `kind` after it: `800.0 ~ lfo(1/4) * 2oct`.
pub fn with_modulators(base: String, kind: &str, index: usize, modulators: &[Modulator], track_name: &dyn Fn(u32) -> String) -> String {
    let Some(unit) = unit_of(kind, index) else { return base };
    let mut text = base;
    for modulator in modulators {
        for target in modulator.targets.iter().filter(|t| t.param == index) {
            text.push_str(&format!(" ~ {} * {}{unit}", modulator.source.to_lace(track_name), number(target.amount)));
        }
    }
    text
}

/// Where stored number `index` of an effect of `kind` sits in the call the
/// text writes: the native the engine runs and the argument, record field or
/// array element. See `lovelace::audio::effect_mod::effect_value`.
pub fn engine_place(kind: &str, index: usize) -> Option<(&'static str, lovelace::audio::effect_mod::Place<'static>)> {
    use lovelace::audio::effect_mod::Place::{Arg, Element, Field};
    use lovelace::stdlib::equalizer::{value_names, BANDS, VALUES_PER_BAND};
    let native = |name: &str| -> &'static str {
        match name {
            "gain" => "fader",
            other => NATIVES.iter().copied().find(|n| *n == other).unwrap_or("unknown"),
        }
    };
    Some(match kind {
        "gain" => (native(kind), Arg(0)),
        "compress" => (native(kind), Arg(match index {
            0..=5 => index,
            7 => 8,
            8 => 9,
            _ => return None,
        })),
        "multiband" => (native(kind), match index {
            0..=2 => Element(0, index),
            3..=6 => Element(1, index - 3),
            7..=11 => Arg(index - 5),
            _ => return None,
        }),
        k if k == crate::equalizer::KIND => {
            let band = index / VALUES_PER_BAND;
            let field = value_names(BANDS.get(band)?.kind)[index % VALUES_PER_BAND];
            (native(kind), Field(band, field))
        }
        other => (native(other), Arg(index)),
    })
}

/// The natives of the effects a rack holds, as `'static` names.
const NATIVES: &[&str] = &[
    "lpf", "hpf", "bpf", "ladder", "compress", "multiband", "limit", "clip", "gate", "transient", "width", "mono_below",
    "equalizer", "eq", "eq_peak", "tilt", "drive", "saturate", "exciter", "wavefold", "bitcrush", "chorus", "doubler",
    "tremolo", "vibrato", "flanger", "phaser", "delay", "reverb",
];

/// The stored number of an effect of `kind` that the engine calls `param`,
/// such as 0 for `freq` of an `lpf`.
pub fn param_index(kind: &str, param: &str) -> Option<usize> {
    (0..64).find(|&i| {
        unit_of(kind, i).is_some()
            && engine_place(kind, i)
                .and_then(|(native, place)| lovelace::audio::effect_mod::effect_value(native, place))
                .is_some_and(|v| v.param == param)
    })
}

/// Whether any modulator moves stored number `index`.
pub fn moves(modulators: &[Modulator], index: usize) -> bool {
    modulators.iter().any(|m| m.targets.iter().any(|t| t.param == index))
}

/// `expr` without its modulators, and each modulator as `(source, amount)`
/// expressions, in the order the text writes them.
pub fn split(expr: &Expr) -> (&Expr, Vec<(&Expr, &Expr)>) {
    let mut modulators = Vec::new();
    let mut base = expr;
    while let Expr::Binary { op: BinaryOp::Modulate, left, right } = base {
        if let Expr::Binary { op: BinaryOp::Mul, left: source, right: amount } = &right.node {
            modulators.push((&source.node, &amount.node));
        }
        base = &left.node;
    }
    modulators.reverse();
    (base, modulators)
}

/// An amount as the text writes it: `2oct`, `-6db`, `40%`. The unit is
/// the value's own, so only the number is kept.
pub fn amount_of(expr: &Expr) -> Option<f64> {
    match expr {
        Expr::Octaves(v) | Expr::Percent(v) | Expr::Decibel(v) | Expr::Float(v) => Some(*v),
        Expr::Integer(v) => Some(*v as f64),
        Expr::Unary { op: UnaryOp::Neg, operand } => amount_of(&operand.node).map(|v| -v),
        _ => None,
    }
}

fn rate_of(expr: &Expr) -> Option<ModRate> {
    match expr {
        Expr::Frequency { value, unit } => {
            let hz = match unit {
                lovelace::lexer::FrequencyUnit::Khz => value * 1000.0,
                _ => *value,
            };
            Some(ModRate::Hz(hz))
        }
        Expr::Ratio { num, denom } if *denom != 0 => Some(ModRate::Beats(4.0 * *num as f64 / *denom as f64)),
        Expr::Float(_) | Expr::Integer(_) => amount_of(expr).map(ModRate::Hz),
        other => crate::lace_import::duration_expr_to_beats(other).map(ModRate::Beats),
    }
}

fn milliseconds(expr: &Expr) -> Option<f64> {
    match expr {
        Expr::Duration { value, unit } => match unit {
            lovelace::lexer::DurationUnit::Ms => Some(*value),
            lovelace::lexer::DurationUnit::S => Some(value * 1000.0),
            _ => None,
        },
        other => amount_of(other).map(|s| s * 1000.0),
    }
}

/// A source the text writes after a `~`, such as `lfo(1/4, "triangle")`.
/// `name_of` finds the track or bus a follower follows: `(Some(track id),
/// None)` or `(None, Some(bus name))`. `None` for a source the model cannot
/// hold.
pub fn source_of(expr: &Expr, name_of: &dyn Fn(&str) -> Option<(Option<u32>, Option<String>)>) -> Option<ModSource> {
    let Expr::Call { callee, args } = expr else { return None };
    let Expr::Ident(kind) = &callee.node else { return None };
    let positional: Vec<&CallArg> = args.iter().filter(|a| a.name.is_none()).collect();
    let named = |name: &str| args.iter().find(|a| a.name.as_ref().is_some_and(|n| n.node == name)).map(|a| &a.value.node);
    let known = |names: &[&str]| args.iter().all(|a| a.name.as_ref().is_none_or(|n| names.contains(&n.node.as_str())));
    match kind.as_str() {
        "lfo" if positional.len() <= 2 && known(&["phase", "free", "shape"]) => {
            let rate = rate_of(&positional.first()?.value.node)?;
            let shape = match positional.get(1).map(|a| &a.value.node).or_else(|| named("shape")) {
                Some(Expr::String(shape)) => lovelace::audio::effect_mod::Wave::from_name(shape)?.name().to_string(),
                Some(_) => return None,
                None => "sine".to_string(),
            };
            let phase = match named("phase") {
                Some(e) => amount_of(e)?,
                None => 0.0,
            };
            let free = match named("free") {
                Some(Expr::Bool(b)) => *b,
                Some(_) => return None,
                None => false,
            };
            Some(ModSource::Lfo { rate, shape, phase, free })
        }
        "random" if positional.len() == 1 && known(&["smooth", "seed"]) => Some(ModSource::Random {
            rate: rate_of(&positional[0].value.node)?,
            smooth_ms: match named("smooth") {
                Some(e) => milliseconds(e)?,
                None => 0.0,
            },
            seed: match named("seed") {
                Some(e) => amount_of(e).filter(|s| *s >= 0.0 && s.fract() == 0.0)? as u64,
                None => 1,
            },
        }),
        "steps" if positional.len() == 2 && args.len() == 2 => {
            let Expr::Array(values) = &positional[1].value.node else { return None };
            let values = values.iter().map(|v| amount_of(&v.node)).collect::<Option<Vec<_>>>()?;
            Some(ModSource::Steps { rate: rate_of(&positional[0].value.node)?, values })
        }
        "follow" if positional.len() == 1 && known(&["attack", "release"]) => {
            let Expr::Ident(name) = &positional[0].value.node else { return None };
            let (track, bus) = name_of(name)?;
            Some(ModSource::Follow {
                track,
                bus,
                attack_ms: match named("attack") {
                    Some(e) => milliseconds(e)?,
                    None => FOLLOW_ATTACK_MS,
                },
                release_ms: match named("release") {
                    Some(e) => milliseconds(e)?,
                    None => FOLLOW_RELEASE_MS,
                },
            })
        }
        _ => None,
    }
}

/// Add `(param, source, amount)` to `modulators`: to the modulator with the
/// same source, or as a new one.
pub fn add(modulators: &mut Vec<Modulator>, param: usize, source: ModSource, amount: f64) {
    let target = ModTarget { param, amount };
    match modulators.iter_mut().find(|m| m.source == source) {
        Some(m) => m.targets.push(target),
        None => modulators.push(Modulator { source, targets: vec![target] }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::{EffectSpec, Session};

    /// Short notes of a wide supersaw, so effects that act on a change of
    /// level (a gate, a compressor's attack) have changes to act on, and a
    /// stereo tool has a side to work on.
    const SONG: &str = r#"
synth s_1 = supersaw(@pitch, 5, 18, 0.8) -> adsr(0.005, 0.08, 0.4, 0.05)
pattern p_1 = { A2:8 >> A3:8 >> E3:8 >> A2:8 >> C3:8 >> A3:8 >> G2:8 >> A2:8 }
track t_1 { s_1 plays p_1 }
section main { t_1 }
song s {
  ctx tempo = 120
  structure { main }
}
play(s)
"#;

    fn session_with(effect: EffectSpec) -> Session {
        let mut session = crate::lace_import::import_lace_source(SONG, None).expect("import");
        session.tracks[0].effects = vec![effect];
        session
    }

    /// `effect` after a gain of 12 dB, so a limiter, a clipper and every band
    /// of a multiband compressor have a level to act on.
    fn loud_session_with(effect: EffectSpec) -> Session {
        let mut session = session_with(effect);
        session.tracks[0].effects.insert(0, EffectSpec { kind: "gain".into(), params: vec![12.0], ..Default::default() });
        session
    }

    fn render(text: &str) -> Vec<f32> {
        let config = lovelace::RenderConfig { duration_seconds: 1.0, ..Default::default() };
        lovelace::render_to_samples_capped(text, &config).unwrap_or_else(|e| panic!("render failed: {e}\n{text}"))
    }

    fn catalogue() -> Vec<serde_json::Value> {
        serde_json::from_str(include_str!("../../src/effectCatalog.json")).expect("catalogue")
    }

    /// Every effect of the catalogue at its defaults, with the bands of an
    /// equalizer switched on, so each value changes the sound.
    fn defaults(effect: &serde_json::Value) -> EffectSpec {
        let kind = effect["kind"].as_str().unwrap().to_string();
        let mut params: Vec<f64> = effect["params"].as_array().unwrap().iter().map(|p| p["default"].as_f64().unwrap()).collect();
        if kind == crate::equalizer::KIND {
            for band in 0..7 {
                params[band * 4 + 3] = 1.0;
            }
        }
        if kind == "delay" {
            params[3] = 0.0;
        }
        // A band, a shelf or a tilt at 0 dB has no frequency or width to
        // move, so they get 6 dB.
        let gains: &[usize] = match kind.as_str() {
            k if k == crate::equalizer::KIND => &[5, 9, 13, 17, 21],
            "eq" => &[1, 3],
            "eq_peak" => &[1],
            "tilt" => &[0],
            _ => &[],
        };
        for &i in gains {
            params[i] = 6.0;
        }
        EffectSpec { kind, params, ..Default::default() }
    }

    #[test]
    fn every_value_a_modulator_can_move_moves_the_sound_through_the_song_text() {
        let mut silent = Vec::new();
        for effect in catalogue() {
            let plain = defaults(&effect);
            let plain_text = loud_session_with(plain.clone()).to_lace().expect("emit");
            let plain_audio = render(&plain_text);
            for index in 0..plain.params.len() {
                let Some(unit) = unit_of(&plain.kind, index) else { continue };
                let amount = match unit {
                    "oct" => 1.0,
                    "db" => 6.0,
                    _ => 40.0,
                };
                let mut moved = plain.clone();
                moved.modulators = vec![Modulator {
                    source: ModSource::Lfo { rate: ModRate::Hz(3.0), shape: "square".into(), phase: 0.0, free: false },
                    targets: vec![ModTarget { param: index, amount }],
                }];
                let text = loud_session_with(moved.clone()).to_lace().expect("emit");
                assert!(text.contains(&format!("~ lfo(3hz, \"square\") * {}{unit}", number(amount))), "{text}");
                let audio = render(&text);
                let difference = plain_audio.iter().zip(&audio).map(|(a, b)| ((a - b) as f64).powi(2)).sum::<f64>().sqrt();
                if difference < 1e-3 {
                    silent.push(format!("{} {} ({}): {difference:.2e}", plain.kind, index, effect["params"][index]["name"]));
                }
                // The text reads back to the same model.
                let back = crate::lace_import::import_lace_source(&text, None).expect("import");
                assert_eq!(back.tracks[0].effects[1].modulators, moved.modulators, "{text}");
            }
        }
        assert!(silent.is_empty(), "these values do not move the sound:\n{}", silent.join("\n"));
    }

    #[test]
    fn each_source_writes_and_reads_back() {
        let lpf = |source: ModSource| EffectSpec {
            kind: "lpf".into(),
            params: vec![800.0, 0.2],
            modulators: vec![Modulator { source, targets: vec![ModTarget { param: 0, amount: 2.0 }, ModTarget { param: 1, amount: -25.0 }] }],
            ..Default::default()
        };
        let sources = [
            (ModSource::Lfo { rate: ModRate::Beats(1.0), shape: "sine".into(), phase: 0.0, free: false }, "lfo(1/4)"),
            (ModSource::Lfo { rate: ModRate::Beats(1.5), shape: "saw down".into(), phase: 90.0, free: true }, "lfo(3/8, \"saw down\", phase: 90, free: true)"),
            (ModSource::Random { rate: ModRate::Hz(4.0), smooth_ms: 30.0, seed: 7 }, "random(4hz, smooth: 30ms, seed: 7)"),
            (ModSource::Steps { rate: ModRate::Beats(0.25), values: vec![1.0, 0.0, -0.5, 0.25] }, "steps(1/16, [1, 0, -0.5, 0.25])"),
            (ModSource::Follow { track: Some(1), bus: None, attack_ms: 5.0, release_ms: FOLLOW_RELEASE_MS }, "follow(t_1, attack: 5ms)"),
        ];
        for (source, text) in sources {
            let session = session_with(lpf(source));
            let emitted = session.to_lace().expect("emit");
            assert!(emitted.contains(&format!("lpf(800.0 ~ {text} * 2oct, 0.2 ~ {text} * -25%)")), "{emitted}");
            let back = crate::lace_import::import_lace_source(&emitted, None).expect("import");
            assert_eq!(back.tracks[0].effects, session.tracks[0].effects, "{emitted}");
            assert_eq!(back.to_lace().expect("emit again"), emitted);
        }
    }

    #[test]
    fn every_value_a_modulator_can_move_is_in_the_engine_table_with_the_same_unit() {
        use lovelace::audio::effect_mod::{effect_value, Scale};
        for effect in catalogue() {
            let kind = effect["kind"].as_str().unwrap();
            for index in 0..effect["params"].as_array().unwrap().len() {
                let Some(unit) = unit_of(kind, index) else { continue };
                let (native, place) = engine_place(kind, index).unwrap_or_else(|| panic!("{kind} {index}"));
                let value = effect_value(native, place).unwrap_or_else(|| panic!("{kind} {index} is not in the engine table"));
                let scale = match unit {
                    "oct" => Scale::Octaves,
                    "db" => Scale::Decibels,
                    _ => Scale::Range,
                };
                assert_eq!(value.range.scale, scale, "{kind} {index}");
                let param = &effect["params"][index];
                assert_eq!((value.range.min, value.range.max), (param["min"].as_f64().unwrap(), param["max"].as_f64().unwrap()), "{kind} {index}");
                assert_eq!(param_index(kind, value.param), Some(index), "{kind} {index}");
            }
        }
    }

    #[test]
    fn a_value_without_a_modulator_is_written_as_before() {
        let spec = EffectSpec { kind: "lpf".into(), params: vec![800.0, 0.2], ..Default::default() };
        assert_eq!(spec.to_call(4.0), "lpf(800.0, 0.2)");
        let json = serde_json::to_string(&spec).unwrap();
        assert!(!json.contains("modulators"), "{json}");
    }
}

/// Every way the app plays a song gives the same sound for effects with
/// modulators: the bounce, the song text rendered on its own, the stems
/// and live playback.
#[cfg(test)]
pub(crate) mod agreement {
    use super::*;
    use crate::mixdown::tests::{session, track};
    use crate::session::{Bus, EffectSpec, Session};

    /// A kick on every beat (track 1) and a held saw (track 2), 2 bars.
    pub(crate) fn kick_and_saw() -> Session {
        let hits: Vec<serde_json::Value> =
            (0..8).map(|b| serde_json::json!({ "pitch": 36, "start_beats": b as f64, "length_beats": 0.25, "velocity": 0.9 })).collect();
        let mut kick = track(1, "sine(@pitch * 2) -> adsr(0.001, 0.12, 0.0, 0.05)", serde_json::Value::Array(hits));
        kick.clips[0].length_bars = 2.0;
        let mut saw = track(2, "saw(@pitch) -> adsr(0.005, 0.0, 1.0, 0.05)", serde_json::json!([{ "pitch": 45, "start_beats": 0.0, "length_beats": 8.0, "velocity": 0.8 }]));
        saw.clips[0].length_bars = 2.0;
        session(vec![kick, saw])
    }

    pub(crate) fn sources() -> Vec<(&'static str, ModSource)> {
        vec![
            ("lfo", ModSource::Lfo { rate: ModRate::Beats(1.0), shape: "triangle".into(), phase: 0.0, free: false }),
            ("free lfo", ModSource::Lfo { rate: ModRate::Hz(3.0), shape: "sine".into(), phase: 45.0, free: true }),
            ("random", ModSource::Random { rate: ModRate::Beats(0.5), smooth_ms: 20.0, seed: 3 }),
            ("steps", ModSource::Steps { rate: ModRate::Beats(0.5), values: vec![1.0, -1.0, 0.5, 0.0] }),
            ("follow", ModSource::Follow { track: Some(1), bus: None, attack_ms: 5.0, release_ms: 80.0 }),
        ]
    }

    /// A low-pass at 600 Hz moved by `source` two octaves each way.
    pub(crate) fn moving_lpf(source: ModSource) -> EffectSpec {
        EffectSpec {
            kind: "lpf".into(),
            params: vec![600.0, 0.3],
            modulators: vec![Modulator { source, targets: vec![ModTarget { param: 0, amount: 2.0 }] }],
            ..Default::default()
        }
    }

    /// The three places an effect can sit, with `source` on it.
    pub(crate) fn songs(source: &ModSource) -> Vec<(&'static str, Session)> {
        let mut on_track = kick_and_saw();
        on_track.tracks[1].effects = vec![moving_lpf(source.clone())];
        let mut on_bus = kick_and_saw();
        on_bus.buses = vec![Bus { id: 1, name: "Synths".into(), inputs: vec![2], effects: vec![moving_lpf(source.clone())], ..Default::default() }];
        let mut on_master = kick_and_saw();
        on_master.master_effects = vec![moving_lpf(source.clone())];
        vec![("track", on_track), ("bus", on_bus), ("master", on_master)]
    }

    fn worst(a: &[f32], b: &[f32]) -> f32 {
        let n = a.len().min(b.len());
        a[..n].iter().zip(&b[..n]).map(|(x, y)| (x - y).abs()).fold(0.0, f32::max)
    }

    fn peak(a: &[f32]) -> f32 {
        a.iter().fold(0.0f32, |m, x| m.max(x.abs()))
    }

    #[test]
    fn the_bounce_and_the_song_text_agree_for_every_source_on_a_track_a_bus_and_the_master() {
        let base = crate::plugins::plugins_dir();
        let mut off = Vec::new();
        for (name, source) in sources() {
            for (place, song) in songs(&source) {
                let bounce = crate::mixdown::render_mix(&song, &base, None).unwrap_or_else(|e| panic!("{name} on the {place}: {e}"));
                let text = song.to_lace().expect("emit");
                let config = lovelace::RenderConfig { sample_rate: 44100.0, duration_seconds: 0.0, channels: 2, rng_seed: None };
                let played = lovelace::render_to_samples_with_base(&text, &base, &config).unwrap_or_else(|e| panic!("{e}\n{text}"));
                let (w, p) = (worst(&played, &bounce), peak(&bounce));
                if w > p * 1e-4 {
                    off.push(format!("{name} on the {place}: the text departs from the bounce by {w} of {p}"));
                }
                // The modulator moves the sound.
                let mut still = song.clone();
                for effects in still.tracks.iter_mut().map(|t| &mut t.effects).chain(still.buses.iter_mut().map(|b| &mut b.effects)).chain([&mut still.master_effects]) {
                    for e in effects.iter_mut() {
                        e.modulators.clear();
                    }
                }
                let fixed = crate::mixdown::render_mix(&still, &base, None).unwrap();
                assert!(worst(&fixed, &bounce) > p * 0.05, "{name} on the {place} does not move the bounce");
            }
        }
        assert!(off.is_empty(), "{}", off.join("\n"));
    }
}

#[cfg(test)]
mod stems {
    use super::agreement::{kick_and_saw, moving_lpf};
    use super::*;
    use crate::session::Bus;

    /// The stems of a song without master effects add up to its mix, also
    /// when a track's effect follows another track.
    #[test]
    fn the_stems_add_up_to_the_mix_when_an_effect_follows_another_track() {
        let base = crate::plugins::plugins_dir();
        let follow = ModSource::Follow { track: Some(1), bus: None, attack_ms: 5.0, release_ms: 80.0 };
        let mut on_track = kick_and_saw();
        on_track.tracks[1].effects = vec![moving_lpf(follow.clone())];
        let mut on_bus = kick_and_saw();
        on_bus.buses = vec![Bus { id: 1, name: "Synths".into(), inputs: vec![2], effects: vec![moving_lpf(follow)], ..Default::default() }];
        for (place, song) in [("track", on_track), ("bus", on_bus)] {
            let rendered = crate::analysis::render(&song, &base, true).expect("render");
            assert_eq!(rendered.stems.len(), 2);
            let peak = rendered.mix.iter().fold(0.0f32, |m, v| m.max(v.abs()));
            let worst = (0..rendered.mix.len())
                .map(|i| (rendered.stems.iter().map(|s| s.audio.get(i).copied().unwrap_or(0.0)).sum::<f32>() - rendered.mix[i]).abs())
                .fold(0.0f32, f32::max);
            assert!(worst < peak * 1e-3, "with the follower on the {place}, the stems depart from the mix by {worst} of {peak}");
        }
    }
}
