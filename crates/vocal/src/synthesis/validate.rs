//! Check a performance before allocating audio or opening a model.

use std::collections::HashSet;

use super::{Curve, Length, Notation, Score, Segment, Syllable, Voice};

pub(super) const MAX_SECONDS: f64 = 120.0;

pub(super) fn score(score: &Score) -> Result<(), String> {
    if score.segments.len() > 4096 {
        return Err("takes at most 4096 segments per phrase".into());
    }
    if let Some(directions) = &score.notation {
        notation(score, directions)?;
    }
    amount("rate", score.rate, 0.25, 4.0)?;
    voice(&score.voice).map_err(|e| format!("voice {e}"))?;
    expression(&score.sung, &score.gain, &score.bend)?;
    let mut symbols = 0;
    let mut specified = 0.0;
    for (index, segment) in score.segments.iter().enumerate() {
        let result = match segment {
            Segment::Rest(length) => {
                specified += length;
                time("rest", *length, 0.001, MAX_SECONDS)
            }
            Segment::Inhale { seconds, gain } => {
                specified += seconds;
                time("inhale", *seconds, 0.001, MAX_SECONDS)
                    .and_then(|()| amount("inhale gain", *gain, -96.0, 24.0))
            }
            Segment::Syllable(s) => {
                symbols += s.ipa.chars().count();
                specified += s.length.as_ref().map_or(0.0, Length::seconds);
                syllable(score, index, s)
            }
        };
        result.map_err(|e| format!("{} {e}", score.location(index)))?;
    }
    if symbols > 8192 {
        return Err("takes at most 8192 IPA characters per phrase".into());
    }
    if specified / f64::from(score.rate) > MAX_SECONDS + 1e-7 {
        return Err(format!("takes at most {MAX_SECONDS} seconds per phrase"));
    }
    Ok(())
}

fn notation(score: &Score, notation: &Notation) -> Result<(), String> {
    if notation.rows.len() != score.segments.len() {
        return Err("needs one timing row per segment".into());
    }
    let mut labels = HashSet::new();
    let mut pronounced = false;
    let mut can_join = false;
    for (index, (row, segment)) in notation.rows.iter().zip(&score.segments).enumerate() {
        if let Some(label) = &row.label {
            if !labels.insert(label) {
                return Err(format!(
                    "{} repeats row label @{label}",
                    score.location(index)
                ));
            }
        }
        let mut notes = HashSet::new();
        let count = if let Segment::Syllable(s) = segment {
            if !can_join && s.ipa.trim_start().starts_with('-') {
                return Err(format!(
                    "{} needs a preceding syllable to join",
                    score.location(index)
                ));
            }
            pronounced = true;
            can_join = !s
                .ipa
                .trim_end()
                .ends_with([',', ';', '.', '!', '?', '…', '—']);
            s.pitch.len()
        } else {
            can_join = false;
            0
        };
        for (name, position) in &row.labels {
            if *position >= count
                || !notes.insert(name)
                || matches!(
                    name.as_str(),
                    "start" | "beat" | "vowel" | "offglide" | "coda" | "end"
                )
            {
                return Err(format!(
                    "{} has invalid or duplicate note label @{name}",
                    score.location(index)
                ));
            }
        }
    }
    if !pronounced {
        return Err("a phrase needs at least one pronounced row".into());
    }
    Ok(())
}

fn voice(v: &Voice) -> Result<(), String> {
    if let Some(p) = v.pitch {
        pitch(p)?;
    }
    amount("formant", v.formant, -12.0, 12.0)?;
    amount("roughness", v.roughness, 0.0, 1.0)?;
    amount("support", v.support, 0.0, 1.0)?;
    amount("articulation", v.articulation, 0.2, 3.0)?;
    amount("consonant_lead", v.consonant_lead, 0.0, 1.0)?;
    amount("sibilance", v.sibilance, 0.0, 2.0)?;
    amount("vibrato", v.vibrato, 0.0, 2.0)?;
    amount("vibrato_rate", v.vibrato_rate, 0.5, 12.0)?;
    amount("fluctuation", v.fluctuation, 0.0, 0.25)?;
    time("vibrato_delay", v.vibrato_delay, 0.0, 10.0)?;
    time("glide", v.glide, 0.0, 2.0)?;
    for (name, value) in [
        ("drift", v.drift),
        ("preparation", v.preparation),
        ("overshoot", v.overshoot),
    ] {
        amount(name, value, 0.0, 2.0)?;
    }
    colour(&v.mode, &v.metal, &v.density, &v.twang)?;
    curve("breath", &v.breath, 0.0, 1.0)?;
    curve("tension", &v.tension, -1.0, 1.0)
}

fn syllable(score: &Score, index: usize, s: &Syllable) -> Result<(), String> {
    if score.singing
        && s.pitch.is_empty()
        && s.sung.is_none()
        && score.sung.is_none()
        && score.row_sung(index).is_none()
    {
        return Err("needs a pitch for singing. Use pitch: A3 or sung: 0 for speech.".into());
    }
    if s.pitch.len() > 128 {
        return Err("takes at most 128 pitches per syllable".into());
    }
    for p in &s.pitch {
        pitch(*p)?;
    }
    if let Some(length) = &s.length {
        if let Length::Notes(durations) = length {
            if durations.is_empty() || durations.len() != s.pitch.len() {
                return Err("needs one length per pitch, or one total length".into());
            }
            for &duration in durations {
                time("note length", duration, 0.001, MAX_SECONDS)?;
            }
        }
        time("length", length.seconds(), 0.001, MAX_SECONDS)?;
    }
    if let Some(c) = &s.vibrato {
        curve("vibrato", c, 0.0, 2.0)?;
    }
    if let Some(c) = &s.vibrato_rate {
        curve("vibrato_rate", c, 0.5, 12.0)?;
    }
    if let Some(n) = s.glide {
        time("glide", n, 0.0, 2.0)?;
    }
    if let Some(n) = s.consonant_lead {
        amount("consonant_lead", n, 0.0, 1.0)?;
    }
    if let Some(c) = &s.breath {
        curve("breath", c, 0.0, 1.0)?;
    }
    if let Some(c) = &s.roughness {
        curve("roughness", c, 0.0, 1.0)?;
    }
    if let Some(c) = &s.tension {
        curve("tension", c, -1.0, 1.0)?;
    }
    amount("emphasis", s.emphasis, 0.0, 1.0)?;
    colour(&s.mode, &s.metal, &s.density, &s.twang)?;
    expression(&s.sung, &s.gain, &s.bend)?;
    for edit in &s.phones {
        if let Some(length) = edit.length {
            time("phone length", length, 0.001, MAX_SECONDS)?;
        }
        if let Some(seconds) = edit.offglide {
            if !(seconds > 0.0 && seconds <= MAX_SECONDS) {
                return Err(format!(
                    "phone({}) offglide needs a positive duration up to {MAX_SECONDS} seconds, got {seconds}",
                    edit.index
                ));
            }
        }
        if let Some(value) = edit.breath {
            amount("phone breath", value, 0.0, 1.0)?;
        }
        if let Some(value) = edit.roughness {
            amount("phone roughness", value, 0.0, 1.0)?;
        }
        amount("phone bend", edit.bend, -24.0, 24.0)?;
        amount("phone gain", edit.gain, -96.0, 24.0)?;
    }
    Ok(())
}

fn colour(
    mode: &Option<String>,
    metal: &Option<Curve>,
    density: &Option<Curve>,
    twang: &Option<Curve>,
) -> Result<(), String> {
    if let Some(mode) = mode {
        if super::performance::mode(mode).is_none() {
            return Err(format!(
                "does not know mode {mode:?}. Choose neutral, curbing, overdrive or edge."
            ));
        }
    }
    for (name, value) in [("metal", metal), ("density", density), ("twang", twang)] {
        if let Some(c) = value {
            curve(name, c, 0.0, 1.0)?;
        }
    }
    Ok(())
}

fn expression(sung: &Option<Curve>, gain: &Curve, bend: &Curve) -> Result<(), String> {
    if let Some(c) = sung {
        curve("sung", c, 0.0, 1.0)?;
    }
    curve("gain", gain, -96.0, 24.0)?;
    curve("bend", bend, -24.0, 24.0)
}

fn curve(name: &str, points: &Curve, min: f32, max: f32) -> Result<(), String> {
    let mut previous = 0.0;
    for &(at, value) in &points.0 {
        if !at.is_finite() || at < previous {
            return Err(format!("{name} needs nonnegative times in order"));
        }
        previous = at;
        amount(name, value, min, max)?;
    }
    Ok(())
}

fn pitch(value: f32) -> Result<(), String> {
    amount("pitch (MIDI)", value, 24.0, 96.0)
}

fn amount(name: &str, value: f32, min: f32, max: f32) -> Result<(), String> {
    if !(min..=max).contains(&value) {
        return Err(format!(
            "{name} must be between {min} and {max}, got {value}"
        ));
    }
    Ok(())
}

fn time(name: &str, value: f64, min: f64, max: f64) -> Result<(), String> {
    if !(min..=max).contains(&value) {
        return Err(format!(
            "{name} must be between {min} and {max} seconds, got {value}"
        ));
    }
    Ok(())
}
