//! A synthetic singer with a known answer, for tests.
//!
//! A recording of a real voice has no ground truth: nobody can say what its
//! pitch was to the cent, or where its formants sat. [`sing`] builds a voice
//! from numbers instead, so a test can ask the engine a question and check the
//! reply against the numbers the voice was built from.
//!
//! The voice is a sum of harmonics. Harmonic `h` of a note at `f0` has the
//! frequency `h * f0` and the level [`Voice::envelope`] gives for that
//! frequency. The envelope is therefore exact and known, and so are the pitch
//! of every sample and the instant of every glottal pulse.

use crate::{frame_count, midi_to_hz, HOP_SECONDS};

/// The timbre of the synthetic singer.
#[derive(Debug, Clone, PartialEq)]
pub struct Voice {
    /// Formants as `(centre Hz, bandwidth Hz, gain)`.
    pub formants: Vec<(f32, f32, f32)>,
    /// How fast the glottal source falls off above 100 Hz, in dB per octave.
    pub source_tilt_db: f32,
    /// Level of the noise mixed into voiced sound. `0.0` is a clean voice.
    pub breath: f32,
}

impl Voice {
    /// An "ah" vowel in a low register.
    pub fn ah() -> Self {
        Self {
            formants: vec![(700.0, 90.0, 1.0), (1220.0, 110.0, 0.5), (2600.0, 160.0, 0.25), (3500.0, 200.0, 0.1)],
            source_tilt_db: 12.0,
            breath: 0.0,
        }
    }

    /// An "ee" vowel: a low first formant and a high second one.
    pub fn ee() -> Self {
        Self {
            formants: vec![(280.0, 60.0, 1.0), (2250.0, 120.0, 0.4), (2900.0, 160.0, 0.2), (3600.0, 200.0, 0.1)],
            source_tilt_db: 12.0,
            breath: 0.0,
        }
    }

    /// Level of a harmonic at `hz`. This is the spectral envelope of the voice.
    pub fn envelope(&self, hz: f32) -> f32 {
        let octaves_above_100 = (hz.max(1.0) / 100.0).log2();
        let source = 10f32.powf(-self.source_tilt_db * octaves_above_100 / 20.0);
        let tract: f32 = self
            .formants
            .iter()
            .map(|&(centre, bandwidth, gain)| {
                let distance = (hz - centre) / (bandwidth * 0.5);
                gain / (1.0 + distance * distance).sqrt()
            })
            .sum();
        source * (tract + 0.02)
    }
}

/// One note for the synthetic singer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SungNote {
    /// Start and length, in seconds.
    pub start: f64,
    pub length: f64,
    /// Centre pitch, as a MIDI note number with fractions.
    pub pitch: f32,
    /// Vibrato depth in cents, to each side of the centre, and its rate in Hz.
    pub vibrato_cents: f32,
    pub vibrato_hz: f32,
    /// A straight pitch drift across the note, in cents. A note with `40.0`
    /// starts 20 cents flat and ends 20 cents sharp.
    pub drift_cents: f32,
}

impl SungNote {
    /// A steady note with no vibrato and no drift.
    pub fn steady(start: f64, length: f64, pitch: f32) -> Self {
        Self { start, length, pitch, vibrato_cents: 0.0, vibrato_hz: 5.5, drift_cents: 0.0 }
    }

    /// The same note with vibrato.
    pub fn with_vibrato(mut self, cents: f32, hz: f32) -> Self {
        self.vibrato_cents = cents;
        self.vibrato_hz = hz;
        self
    }

    /// The same note with a straight drift.
    pub fn with_drift(mut self, cents: f32) -> Self {
        self.drift_cents = cents;
        self
    }

    fn end(&self) -> f64 {
        self.start + self.length
    }

    /// Pitch at `seconds`, as a MIDI note number with fractions.
    fn pitch_at(&self, seconds: f64) -> f32 {
        let into = (seconds - self.start) as f32;
        let position = (into / self.length as f32).clamp(0.0, 1.0);
        let vibrato = self.vibrato_cents * (std::f32::consts::TAU * self.vibrato_hz * into).sin();
        let drift = self.drift_cents * (position - 0.5);
        self.pitch + (vibrato + drift) / 100.0
    }
}

/// What the synthetic singer sang, with the answers a test checks against.
#[derive(Debug, Clone, PartialEq)]
pub struct Performance {
    pub sample_rate: u32,
    pub audio: Vec<f32>,
    /// The true fundamental per analysis frame, in Hz. `0.0` where no note
    /// sounds. Same layout as [`crate::Analysis::f0`].
    pub f0: Vec<f32>,
    /// The instant of every glottal pulse, in seconds. The waveform peaks here.
    pub pulses: Vec<f64>,
}

/// Level of the voiced part. It puts the peaks of the built-in voices near
/// half of full scale.
const VOICED_GAIN: f32 = 2.0;
/// Seconds a note takes to fade in and out.
const EDGE_SECONDS: f64 = 0.015;
/// Seconds the pitch takes to slide between two notes that touch.
const SLIDE_SECONDS: f64 = 0.03;

/// Sing `notes` with `voice`. Notes must be in time order and must not
/// overlap. Two notes that touch are sung legato: the level stays up and the
/// pitch slides from one to the next.
pub fn sing(voice: &Voice, notes: &[SungNote], seconds: f64, sample_rate: u32) -> Performance {
    let rate = sample_rate as f64;
    let length = (seconds * rate).round() as usize;
    let nyquist_limit = (sample_rate as f32 * 0.5 * 0.9).min(16_000.0);

    let mut audio = vec![0.0f32; length];
    let mut pulses = Vec::new();
    // Phase of the fundamental at the current sample. A pulse sits at phase 0.
    let mut phase = 0.0f64;
    let mut sounding = false;
    let mut noise = Noise::new(0x5EED_1234);
    let mut smoothed_noise = 0.0f32;

    for (i, sample) in audio.iter_mut().enumerate() {
        let time = i as f64 / rate;
        let Some(index) = notes.iter().position(|n| time >= n.start && time < n.end()) else {
            sounding = false;
            continue;
        };
        if !sounding {
            // A note that starts from silence starts on a pulse.
            sounding = true;
            phase = 0.0;
            pulses.push(time);
        }
        let f0 = midi_to_hz(slid_pitch(notes, index, time));

        // cos(h * phase) for h = 1, 2, 3… by the Chebyshev recurrence.
        let cos_phase = phase.cos() as f32;
        let (mut two_back, mut one_back) = (1.0f32, cos_phase);
        let mut voiced = 0.0f32;
        let mut harmonic = 1;
        while harmonic as f32 * f0 < nyquist_limit {
            voiced += voice.envelope(harmonic as f32 * f0) * one_back;
            let next = 2.0 * cos_phase * one_back - two_back;
            two_back = one_back;
            one_back = next;
            harmonic += 1;
        }

        // Breath noise, with the lows taken out so it sits above the voice.
        let white = noise.sample();
        let high_passed = white - smoothed_noise;
        smoothed_noise += 0.2 * (white - smoothed_noise);

        let level = edge_level(notes, index, time);
        *sample = level * (voiced * VOICED_GAIN + voice.breath * high_passed * 0.2);

        let step = std::f64::consts::TAU * f0 as f64 / rate;
        if phase + step >= std::f64::consts::TAU {
            // The next pulse falls between this sample and the next one.
            let until_pulse = (std::f64::consts::TAU - phase) / step;
            pulses.push((i as f64 + until_pulse) / rate);
            phase += step - std::f64::consts::TAU;
        } else {
            phase += step;
        }
    }

    let frames = frame_count(length, sample_rate);
    let f0 = (0..frames)
        .map(|frame| {
            let time = frame as f64 * HOP_SECONDS;
            notes
                .iter()
                .position(|n| time >= n.start && time < n.end())
                .map_or(0.0, |index| midi_to_hz(slid_pitch(notes, index, time)))
        })
        .collect();

    Performance { sample_rate, audio, f0, pulses }
}

/// The pitch of note `index` at `time`, with the slide from the note before it
/// when the two touch.
fn slid_pitch(notes: &[SungNote], index: usize, time: f64) -> f32 {
    let note = &notes[index];
    let own = note.pitch_at(time);
    if index == 0 {
        return own;
    }
    let previous = &notes[index - 1];
    let touches = (note.start - previous.end()).abs() < 1e-9;
    let into = time - note.start;
    if !touches || into >= SLIDE_SECONDS {
        return own;
    }
    let from = previous.pitch_at(previous.end());
    let position = (into / SLIDE_SECONDS) as f32;
    let eased = 0.5 - 0.5 * (std::f32::consts::PI * position).cos();
    from + (own - from) * eased
}

/// The level of note `index` at `time`: a short fade at each edge that has
/// silence on its other side.
fn edge_level(notes: &[SungNote], index: usize, time: f64) -> f32 {
    let note = &notes[index];
    let touches_previous = index > 0 && (note.start - notes[index - 1].end()).abs() < 1e-9;
    let touches_next = index + 1 < notes.len() && (notes[index + 1].start - note.end()).abs() < 1e-9;
    let fade = |distance: f64| -> f32 {
        let position = (distance / EDGE_SECONDS).clamp(0.0, 1.0) as f32;
        0.5 - 0.5 * (std::f32::consts::PI * position).cos()
    };
    let fade_in = if touches_previous { 1.0 } else { fade(time - note.start) };
    let fade_out = if touches_next { 1.0 } else { fade(note.end() - time) };
    fade_in * fade_out
}

/// White noise in `-1.0..1.0` that is the same on every run.
pub struct Noise(u64);

impl Noise {
    pub fn new(seed: u64) -> Self {
        Self(seed.max(1))
    }

    /// The next sample of the noise.
    pub fn sample(&mut self) -> f32 {
        // xorshift64*
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        let bits = self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 40;
        bits as f32 / (1u64 << 23) as f32 - 1.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hz_to_midi;

    #[test]
    fn a_steady_note_has_its_pitch_in_every_frame() {
        let sung = sing(&Voice::ah(), &[SungNote::steady(0.1, 0.5, 57.0)], 0.8, 44_100);
        assert_eq!(sung.audio.len(), 35_280);
        assert_eq!(sung.f0.len(), frame_count(sung.audio.len(), 44_100));
        assert_eq!(sung.f0[0], 0.0);
        let middle = sung.f0[(0.3 / HOP_SECONDS) as usize];
        assert!((hz_to_midi(middle) - 57.0).abs() < 1e-3);
        assert_eq!(*sung.f0.last().unwrap(), 0.0);
    }

    #[test]
    fn pulses_are_one_period_apart() {
        let sung = sing(&Voice::ah(), &[SungNote::steady(0.0, 0.5, 57.0)], 0.5, 44_100);
        let period = 1.0 / midi_to_hz(57.0) as f64;
        assert!(sung.pulses.len() > 100);
        for pair in sung.pulses.windows(2) {
            assert!((pair[1] - pair[0] - period).abs() < 2e-5, "gap {}", pair[1] - pair[0]);
        }
    }

    #[test]
    fn the_waveform_peaks_at_a_pulse() {
        let sung = sing(&Voice::ah(), &[SungNote::steady(0.0, 0.5, 57.0)], 0.5, 44_100);
        let pulse = sung.pulses[40];
        let centre = (pulse * 44_100.0).round() as usize;
        let period = (44_100.0 / midi_to_hz(57.0)) as usize;
        let window = &sung.audio[centre - period / 2..centre + period / 2];
        let peak = window.iter().cloned().fold(f32::MIN, f32::max);
        let at_pulse = sung.audio[centre - 1..=centre + 1].iter().cloned().fold(f32::MIN, f32::max);
        assert_eq!(peak, at_pulse);
    }

    #[test]
    fn touching_notes_slide_and_stay_loud() {
        let notes = [SungNote::steady(0.0, 0.3, 57.0), SungNote::steady(0.3, 0.3, 60.0)];
        let sung = sing(&Voice::ah(), &notes, 0.6, 44_100);
        let at = |seconds: f64| hz_to_midi(sung.f0[(seconds / HOP_SECONDS).round() as usize]);
        assert!((at(0.2) - 57.0).abs() < 1e-3);
        assert!(at(0.315) > 57.5 && at(0.315) < 59.5);
        assert!((at(0.4) - 60.0).abs() < 1e-3);
        let around_join = &sung.audio[(0.29 * 44_100.0) as usize..(0.31 * 44_100.0) as usize];
        assert!(around_join.iter().any(|s| s.abs() > 0.05));
    }

    #[test]
    fn the_envelope_peaks_at_the_first_formant() {
        let voice = Voice::ee();
        assert!(voice.envelope(280.0) > voice.envelope(180.0));
        assert!(voice.envelope(280.0) > voice.envelope(400.0));
    }

    #[test]
    fn noise_is_repeatable_and_centred() {
        let mut a = Noise::new(7);
        let mut b = Noise::new(7);
        let values: Vec<f32> = (0..10_000).map(|_| a.sample()).collect();
        assert!(values.iter().zip((0..10_000).map(|_| b.sample())).all(|(x, y)| *x == y));
        let mean: f32 = values.iter().sum::<f32>() / values.len() as f32;
        assert!(mean.abs() < 0.05);
        assert!(values.iter().all(|v| (-1.0..=1.0).contains(v)));
    }
}
