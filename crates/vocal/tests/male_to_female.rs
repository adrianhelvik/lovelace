//! A male take becomes a tuned female lead.
//!
//! This is the whole engine in one case: a low voice sings four notes off
//! pitch, and one edit turns it into a higher, lighter, airier voice that sits
//! on the notes of the key. The test measures the result in three ways: the
//! pitch of every note, the place of the formants, and the air in the voice.
//!
//! The singer is the synthetic one from `lovelace_vocal::testing`, so the pitch
//! and the formants of the take are known numbers.

use lovelace_vocal::testing::{sing, SungNote, Voice};
use lovelace_vocal::{analysis, hz_to_midi, midi_to_hz, process, Curve, Key, VocalEdit};

const SAMPLE_RATE: u32 = 44_100;

/// How far `gender: 0.9` moves the formants: 3.5 semitones per unit of gender.
const FORMANT_SCALE: f64 = 1.199_6;

/// The edit that turns a male take into a female lead.
fn female_lead() -> VocalEdit {
    VocalEdit {
        key: Key::parse("A minor"),
        tune: 1.0,
        glide: 0.02,
        vibrato: 0.6,
        transpose: Curve::constant(12.0),
        gender: Curve::constant(0.9),
        breath: Curve::constant(0.12),
        ..VocalEdit::default()
    }
}

/// One note of the take: when it is sung, the pitch the singer hits, and the
/// pitch the lead must sound at.
struct TakeNote {
    start: f64,
    sung: f32,
    lead: f32,
}

const NOTE_SECONDS: f64 = 0.6;

/// A2, C3, E3 and D3, each sung 25 to 40 cents off. The lead sounds an octave
/// above the note of A minor nearest to each: A3, C4, E4 and D4.
const TAKE: [TakeNote; 4] = [
    TakeNote { start: 0.10, sung: 45.30, lead: 57.0 },
    TakeNote { start: 0.80, sung: 47.60, lead: 60.0 },
    TakeNote { start: 1.50, sung: 52.25, lead: 64.0 },
    TakeNote { start: 2.20, sung: 49.70, lead: 62.0 },
];

fn male_take() -> Vec<f32> {
    let notes: Vec<SungNote> =
        TAKE.iter().map(|note| SungNote::steady(note.start, NOTE_SECONDS, note.sung)).collect();
    sing(&Voice::ah(), &notes, 3.0, SAMPLE_RATE).audio
}

/// The samples of the steady middle of a note, away from its start and end.
fn middle_of<'a>(audio: &'a [f32], note: &TakeNote) -> &'a [f32] {
    let from = ((note.start + 0.15) * SAMPLE_RATE as f64) as usize;
    let to = ((note.start + NOTE_SECONDS - 0.15) * SAMPLE_RATE as f64) as usize;
    &audio[from..to]
}

/// Level of the sine at `hz` in `signal`, under a Hann window.
fn level_at(signal: &[f32], hz: f64) -> f64 {
    let step = std::f64::consts::TAU * hz / SAMPLE_RATE as f64;
    let (mut real, mut imaginary, mut weight_sum) = (0.0, 0.0, 0.0);
    for (i, &sample) in signal.iter().enumerate() {
        let weight = 0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / signal.len() as f64).cos();
        real += weight * sample as f64 * (step * i as f64).cos();
        imaginary += weight * sample as f64 * (step * i as f64).sin();
        weight_sum += weight;
    }
    2.0 * (real * real + imaginary * imaginary).sqrt() / weight_sum
}

/// `(frequency, level)` of every harmonic of `f0` between 300 Hz and 3.6 kHz,
/// the band that holds the formants of the singer.
fn harmonics(signal: &[f32], f0: f64) -> Vec<(f64, f64)> {
    (1..)
        .map(|harmonic| harmonic as f64 * f0)
        .take_while(|&hz| hz <= 3600.0)
        .filter(|&hz| hz >= 300.0)
        .map(|hz| (hz, level_at(signal, hz)))
        .collect()
}

/// How far the formants of `harmonics` sit from the formants of `voice`, as a
/// frequency ratio. `1.2` means every formant is 20 percent higher.
///
/// For each ratio it compares the measured levels, in dB, with the envelope of
/// the voice stretched by that ratio. A straight line over the octaves is taken
/// out of the difference first, so a brighter or duller voice does not count as
/// moved formants. The ratio with the smallest remaining difference wins.
fn formant_ratio(voice: &Voice, harmonics: &[(f64, f64)]) -> f64 {
    let octaves: Vec<f64> = harmonics.iter().map(|&(hz, _)| hz.log2()).collect();
    let mean_octave = octaves.iter().sum::<f64>() / octaves.len() as f64;
    let octave_spread: f64 = octaves.iter().map(|octave| (octave - mean_octave).powi(2)).sum();

    let mismatch = |ratio: f64| -> f64 {
        let differences: Vec<f64> = harmonics
            .iter()
            .map(|&(hz, level)| 20.0 * (level / voice.envelope((hz / ratio) as f32) as f64).log10())
            .collect();
        let mean = differences.iter().sum::<f64>() / differences.len() as f64;
        let slope = differences
            .iter()
            .zip(&octaves)
            .map(|(difference, octave)| (difference - mean) * (octave - mean_octave))
            .sum::<f64>()
            / octave_spread;
        differences
            .iter()
            .zip(&octaves)
            .map(|(difference, octave)| (difference - mean - slope * (octave - mean_octave)).powi(2))
            .sum()
    };

    (160..=320)
        .map(|step| step as f64 * 0.005)
        .min_by(|a, b| mismatch(*a).total_cmp(&mismatch(*b)))
        .expect("the range of ratios is not empty")
}

/// Level of the sound between the harmonics of `f0`, in dB under the level of
/// the harmonics, from 1 kHz to 3.6 kHz. A clean voice has almost nothing
/// there. Air fills it.
fn air_db(signal: &[f32], f0: f64) -> f64 {
    let (mut between, mut on, mut harmonic) = (0.0, 0.0, 1.0);
    while (harmonic + 0.5) * f0 <= 3600.0 {
        if harmonic * f0 >= 1000.0 {
            on += level_at(signal, harmonic * f0).powi(2);
            between += level_at(signal, (harmonic + 0.5) * f0).powi(2);
        }
        harmonic += 1.0;
    }
    10.0 * (between / on).log10()
}

fn median(mut values: Vec<f32>) -> f32 {
    values.sort_by(f32::total_cmp);
    values[values.len() / 2]
}

#[test]
fn every_note_of_the_lead_sits_on_the_key_an_octave_above_the_take() {
    let lead = process(&[male_take()], SAMPLE_RATE, &female_lead()).remove(0);
    let heard = analysis::analyze(&lead, SAMPLE_RATE);

    for note in &TAKE {
        let from = ((note.start + 0.1) / lovelace_vocal::HOP_SECONDS) as usize;
        let to = ((note.start + NOTE_SECONDS - 0.1) / lovelace_vocal::HOP_SECONDS) as usize;
        let voiced: Vec<f32> = heard.f0[from..to].iter().copied().filter(|&hz| hz > 0.0).collect();
        assert!(
            voiced.len() * 10 >= (to - from) * 9,
            "the lead must be heard as a voice through the note at {} s, and {} of {} frames have a pitch",
            note.start,
            voiced.len(),
            to - from
        );
        let pitch = hz_to_midi(median(voiced));
        let cents_off = (pitch - note.lead) * 100.0;
        assert!(
            cents_off.abs() < 5.0,
            "the note at {} s must sound at {}, and it sounds {cents_off:.1} cents from it",
            note.start,
            note.lead
        );
    }
}

#[test]
fn the_formants_of_the_lead_sit_a_minor_third_higher_than_the_take() {
    let take = male_take();
    let lead = process(std::slice::from_ref(&take), SAMPLE_RATE, &female_lead()).remove(0);

    let mut sung = Vec::new();
    let mut heard = Vec::new();
    for note in &TAKE {
        sung.extend(harmonics(middle_of(&take, note), midi_to_hz(note.sung) as f64));
        heard.extend(harmonics(middle_of(&lead, note), midi_to_hz(note.lead) as f64));
    }

    let before = formant_ratio(&Voice::ah(), &sung);
    assert!((before - 1.0).abs() < 0.02, "the measure must read the take itself as 1.0, and it reads {before:.3}");

    let after = formant_ratio(&Voice::ah(), &heard);
    let error = after / FORMANT_SCALE - 1.0;
    assert!(
        error.abs() < 0.05,
        "the formants of the lead must sit {FORMANT_SCALE:.3} times higher, and they sit {after:.3} times higher"
    );
}

#[test]
fn the_lead_has_air_that_the_take_does_not() {
    let take = male_take();
    let lead = process(std::slice::from_ref(&take), SAMPLE_RATE, &female_lead()).remove(0);

    for note in &TAKE {
        let before = air_db(middle_of(&take, note), midi_to_hz(note.sung) as f64);
        let after = air_db(middle_of(&lead, note), midi_to_hz(note.lead) as f64);
        assert!(before < -50.0, "the take is a clean voice, and its air is at {before:.1} dB");
        assert!(
            (-40.0..-6.0).contains(&after),
            "the air of the lead at {} s must be heard and stay under the voice, and it is at {after:.1} dB",
            note.start
        );
    }
}
