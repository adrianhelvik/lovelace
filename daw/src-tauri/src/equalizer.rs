//! The equalizer as the DAW stores it: 28 numbers, four per band, in the
//! band order of `lovelace::stdlib::equalizer::BANDS`. A band's numbers are
//! its frequency, then its gain (a cut: its resonance), then its Q (a cut:
//! its slope), then 1 for on and 0 for off.
//!
//! This module writes those numbers as an `equalizer(…)` call, reads the
//! values of a call's band back into them, and tells an agent what the bands
//! do in words.

use lovelace::stdlib::equalizer::{value_names, BandKind, BandSlot, BANDS, VALUES_PER_BAND};

pub const KIND: &str = "equalizer";

/// The stored numbers of a new, flat equalizer.
pub fn default_params() -> Vec<f64> {
    BANDS.iter().flat_map(|slot| slot.default.values(slot.kind)).collect()
}

/// A number as the shortest text that reads back as the same number.
fn plain(v: f64) -> String {
    format!("{v}")
}

/// The `.lace` text of stored number `index` of `slot`, with its unit.
fn value_text(slot: &BandSlot, index: usize, v: f64) -> String {
    match value_names(slot.kind)[index] {
        "freq" => format!("{}hz", plain(v)),
        "gain" => format!("{}db", plain(v)),
        "slope" => plain(lovelace::stdlib::equalizer::slope_of(v) as f64),
        "on" => (v >= 0.5).to_string(),
        _ => plain(v),
    }
}

/// The `equalizer(…)` call of the stored numbers `params`. `curve(i)` is the
/// `.lace` curve of stored number `i`, when a curve sets it.
///
/// A band is written only when it differs from a new equalizer's band, and
/// then with its frequency and the values that differ: a written band is on
/// unless it says `on: false`, and a band left out keeps its default. So the
/// call holds every number with nothing to spare.
/// `curve` gives the curve of a value that has one. A value that `moved`
/// says a modulator moves is written even at its default, and `modulated`
/// adds the modulators to a value's text.
pub fn to_call(
    params: &[f64],
    curve: impl Fn(usize) -> Option<String>,
    moved: impl Fn(usize) -> bool,
    modulated: impl Fn(usize, String) -> String,
) -> String {
    let mut bands = Vec::new();
    for (b, slot) in BANDS.iter().enumerate() {
        let base = b * VALUES_PER_BAND;
        let defaults = slot.default.values(slot.kind);
        let value = |i: usize| params.get(base + i).copied().unwrap_or(defaults[i]);
        let curves: Vec<Option<String>> = (0..VALUES_PER_BAND).map(|i| curve(base + i)).collect();
        let on = value(3) >= 0.5;
        // A cut that is on differs from its default, which is off.
        let differs = (0..3).any(|i| value(i) != defaults[i] || moved(base + i))
            || on != slot.default.on
            || curves.iter().any(Option::is_some);
        if !differs {
            continue;
        }
        let mut fields = Vec::new();
        for (i, name) in value_names(slot.kind).iter().enumerate() {
            let text = match &curves[i] {
                Some(curve) => Some(curve.clone()),
                // The frequency always, so a reader sees where the band is,
                // and a cut's slope, so a reader sees how steep it is.
                None if i == 0 || (*name == "slope") => Some(value_text(slot, i, value(i))),
                None if i == 3 => (!on).then(|| "false".to_string()),
                None => (value(i) != defaults[i] || moved(base + i)).then(|| value_text(slot, i, value(i))),
            };
            if let Some(text) = text.map(|text| modulated(base + i, text)) {
                fields.push(format!("{name}: {text}"));
            }
        }
        bands.push(format!("{}: {{ {} }}", slot.name, fields.join(", ")));
    }
    format!("{KIND}({})", bands.join(", "))
}

/// The processor's name for stored number `index`, such as `bell2_gain`.
/// The running equalizer glides every value to a new one.
pub fn live_param(index: usize) -> Option<String> {
    let slot = BANDS.get(index / VALUES_PER_BAND)?;
    let names = value_names(slot.kind);
    Some(format!("{}_{}", slot.name, names.get(index % VALUES_PER_BAND)?))
}

/// The stored number that field `field` of band `band` sets, such as
/// `("bell2", "gain")`. `frequency` and `resonance` are the long names of
/// `freq` and `res`.
pub fn param_of(band: &str, field: &str) -> Option<usize> {
    let b = BANDS.iter().position(|slot| slot.name == band)?;
    let field = match field {
        "frequency" => "freq",
        "resonance" => "res",
        other => other,
    };
    let i = value_names(BANDS[b].kind).iter().position(|n| *n == field)?;
    Some(b * VALUES_PER_BAND + i)
}

/// The stored number that turns band `band` on or off.
pub fn on_param(band: &str) -> Option<usize> {
    param_of(band, "on")
}

/// The words for the band in `slot`, such as "low cut" or "bell 2".
fn band_words(slot: &BandSlot) -> String {
    match slot.name.strip_prefix("bell") {
        Some(n) => format!("bell {n}"),
        None => slot.name.replace('_', " "),
    }
}

/// How the stored numbers are laid out, in a few lines for an agent that
/// writes a JSON Patch for one band.
pub fn layout() -> Vec<String> {
    let bands: Vec<String> = BANDS
        .iter()
        .enumerate()
        .map(|(b, slot)| format!("{}: params {} to {}", band_words(slot), b * VALUES_PER_BAND, b * VALUES_PER_BAND + VALUES_PER_BAND - 1))
        .collect();
    vec![
        format!("{} numbers: {} bands of {}, from low to high. Band b starts at params[{} * b].", BANDS.len() * VALUES_PER_BAND, BANDS.len(), VALUES_PER_BAND, VALUES_PER_BAND),
        format!("The bands: {}.", bands.join(", ")),
        "A shelf or a bell is: frequency in Hz, gain in dB, Q, on. A bell's Q is its width: higher is narrower. A shelf's Q is its steepness.".into(),
        "A cut is: frequency in Hz, resonance from 0 to 1, slope in dB per octave (12, 24 or 48), on.".into(),
        "The fourth number switches the band: 1 is on and 0 is off. A new EQ has both cuts off and the other bands on at 0 dB, so a shelf or a bell is heard once its gain is not 0.".into(),
        "Each number's range is in settings, under its name.".into(),
        format!(
            "Example: bell 2 at 2 kHz, -3 dB, Q 1.5 replaces params {}, {} and {} with 2000, -3 and 1.5.",
            param_of("bell2", "freq").unwrap_or(0),
            param_of("bell2", "gain").unwrap_or(0),
            param_of("bell2", "q").unwrap_or(0),
        ),
    ]
}

/// A number with at most `places` decimals, without trailing zeros.
fn short(v: f64, places: i32) -> String {
    let f = 10f64.powi(places);
    plain((v * f).round() / f)
}

/// What the bands of an equalizer do, in words, such as "low cut at 40 Hz
/// 24 dB/oct, bell 1 at 350 Hz -3 dB Q 0.8". Only the bands that change the
/// sound are named: a cut that is on and a bell or a shelf with a gain.
/// "flat" when none does. `automated(i)` tells whether a curve sets stored
/// number `i`.
pub fn describe(params: &[f64], automated: impl Fn(usize) -> bool) -> String {
    let mut parts = Vec::new();
    for (b, slot) in BANDS.iter().enumerate() {
        let base = b * VALUES_PER_BAND;
        let value = |i: usize| params.get(base + i).copied().unwrap_or(slot.default.values(slot.kind)[i]);
        let curves: Vec<&str> = value_names(slot.kind)
            .iter()
            .enumerate()
            .filter(|(i, _)| automated(base + i))
            .map(|(_, name)| *name)
            .collect();
        let on = value(3) >= 0.5 || curves.contains(&"on");
        let heard = if slot.kind.is_cut() { on } else { on && (value(1) != 0.0 || curves.contains(&"gain")) };
        if !heard {
            continue;
        }
        let freq = value(0);
        let freq = if freq >= 1000.0 { format!("{} kHz", short(freq / 1000.0, 2)) } else { format!("{} Hz", short(freq, 1)) };
        let mut text = format!("{} at {freq}", band_words(slot));
        match slot.kind {
            BandKind::LowCut | BandKind::HighCut => {
                text.push_str(&format!(" {} dB/oct", lovelace::stdlib::equalizer::slope_of(value(2))));
                if value(1) > 0.0 {
                    text.push_str(&format!(" resonance {}", short(value(1), 2)));
                }
            }
            _ => {
                let gain = value(1);
                text.push_str(&format!(" {}{} dB Q {}", if gain > 0.0 { "+" } else { "" }, short(gain, 1), short(value(2), 2)));
            }
        }
        if !curves.is_empty() {
            text.push_str(&format!(" ({} on a curve)", curves.join(", ")));
        }
        parts.push(text);
    }
    if parts.is_empty() { "flat".to_string() } else { parts.join(", ") }
}


#[cfg(test)]
mod tests {
    use super::*;

    fn with(changes: &[(&str, &str, f64)]) -> Vec<f64> {
        let mut params = default_params();
        for (band, field, v) in changes {
            params[param_of(band, field).unwrap()] = *v;
        }
        params
    }

    #[test]
    fn a_flat_equalizer_writes_no_bands() {
        assert_eq!(to_call(&default_params(), |_| None, |_| false, |_, t| t), "equalizer()");
        assert_eq!(describe(&default_params(), |_| false), "flat");
    }

    #[test]
    fn a_band_writes_its_frequency_and_what_differs() {
        let params = with(&[("low_cut", "on", 1.0), ("bell1", "freq", 350.0), ("bell1", "gain", -3.0), ("bell1", "q", 0.8)]);
        assert_eq!(
            to_call(&params, |_| None, |_| false, |_, t| t),
            "equalizer(low_cut: { freq: 40hz, slope: 24 }, bell1: { freq: 350hz, gain: -3db, q: 0.8 })"
        );
        assert_eq!(describe(&params, |_| false), "low cut at 40 Hz 24 dB/oct, bell 1 at 350 Hz -3 dB Q 0.8");
    }

    #[test]
    fn a_band_that_is_off_says_so() {
        let params = with(&[("bell2", "on", 0.0), ("high_cut", "freq", 12000.0)]);
        assert_eq!(
            to_call(&params, |_| None, |_| false, |_, t| t),
            "equalizer(bell2: { freq: 1000hz, on: false }, high_cut: { freq: 12000hz, slope: 24, on: false })"
        );
        assert_eq!(describe(&params, |_| false), "flat");
    }

    #[test]
    fn a_curve_takes_the_place_of_its_value() {
        let gain = param_of("bell3", "gain").unwrap();
        let call = to_call(&default_params(), |i| (i == gain).then(|| "line { 0: 0.0, 2bars: -6.0 }".to_string()), |_| false, |_, t| t);
        assert_eq!(call, "equalizer(bell3: { freq: 4000hz, gain: line { 0: 0.0, 2bars: -6.0 } })");
        assert_eq!(describe(&default_params(), |i| i == gain), "bell 3 at 4 kHz 0 dB Q 1 (gain on a curve)");
    }
}
