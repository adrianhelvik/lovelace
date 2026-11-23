//! A duck triggered by one pad of a kit: `trigger: kit_track[C2]`.
//!
//! The kit plays a kick on every beat and a hat between the beats. A steady
//! sine is the duck's target. The kit's own bus is turned all the way down at
//! the master, so the render holds the sine alone, and the tests measure the
//! sine's level just after each hit. The hat is loud enough to cross the
//! duck's threshold, so a duck that hears it dips on it.

use lovelace::RenderConfig;

const SR: f64 = 44_100.0;
/// 120 BPM: a beat lasts half a second.
const BEAT: f64 = 0.5;

fn render(source: &str, seconds: f64) -> Vec<f32> {
    let config = RenderConfig { sample_rate: SR, duration_seconds: seconds, channels: 2, rng_seed: Some(1) };
    let samples = lovelace::render_to_samples_capped(source, &config).unwrap_or_else(|e| panic!("the song renders: {e}\n{source}"));
    samples.chunks(2).map(|frame| 0.5 * (frame[0] + frame[1])).collect()
}

/// A song of four beats. `duck` is the duck block, or empty for none.
fn song(duck: &str) -> String {
    format!(
        "synth Drums = kit {{\n\
           C2: pad(\"Kick\", kick(0.72)),\n\
           F#2: pad(\"Closed hat\", hat(0.05), level: 6db),\n\
         }}\n\
         synth Tone = sine(@pitch) -> adsr(0.005, 0.1, 1, 0.1)\n\
         pattern beat = {{ C2:8 >> F#2:8 >> C2:8 >> F#2:8 >> C2:8 >> F#2:8 >> C2:8 >> F#2:8 }}\n\
         pattern hold = {{ A3:1 }}\n\
         track kit_track {{ Drums plays beat }}\n\
         track tone_track {{ Tone plays hold }}\n\
         section main {{ kit_track:1bars + tone_track:1bars }}\n\
         song s {{ ctx tempo = 120; structure {{ main }} }}\n\
         bus kit_bus {{ inputs: [kit_track] }}\n\
         bus tone_bus {{ inputs: [tone_track] }}\n\
         {duck}\n\
         master {{ mix [kit_bus: -120db, tone_bus: 0db] }}\n\
         play(s)"
    )
}

fn duck(trigger: &str) -> String {
    format!("duck {{ trigger: {trigger}  target: tone_bus  amount: -12db  attack: 1ms  release: 40ms }}")
}

fn rms(samples: &[f32]) -> f64 {
    (samples.iter().map(|s| (*s as f64).powi(2)).sum::<f64>() / samples.len().max(1) as f64).sqrt()
}

/// The gain the duck puts on the tone over `range`: the ducked level over the
/// level without the duck.
fn gain(dry: &[f32], ducked: &[f32], range: std::ops::Range<usize>) -> f64 {
    rms(&ducked[range.clone()]) / rms(&dry[range])
}

/// How deep the tone dips in the 60 ms after `at` seconds, in dB below its
/// level in the 10 ms before. Measured in windows of 3 ms, so the dip is the
/// one this hit makes and not the tail of an earlier one.
fn dip_after(dry: &[f32], ducked: &[f32], at: f64) -> f64 {
    let window = (0.003 * SR) as usize;
    let start = (at * SR) as usize;
    let before = gain(dry, ducked, start - (0.01 * SR) as usize..start);
    let deepest = (0..20)
        .map(|w| gain(dry, ducked, start + w * window..start + (w + 1) * window))
        .fold(f64::INFINITY, f64::min);
    20.0 * (before / deepest).log10()
}

/// How deep the tone dips after each kick and after each hat, from the
/// second beat on.
struct Dips {
    kicks: Vec<f64>,
    hats: Vec<f64>,
}

impl Dips {
    fn least(values: &[f64]) -> f64 {
        values.iter().copied().fold(f64::INFINITY, f64::min)
    }
    fn most(values: &[f64]) -> f64 {
        values.iter().copied().fold(f64::NEG_INFINITY, f64::max)
    }
}

fn dips(trigger: &str) -> Dips {
    let dry = render(&song(""), 2.2);
    let ducked = render(&song(&duck(trigger)), 2.2);
    Dips {
        kicks: (1..4).map(|beat| dip_after(&dry, &ducked, beat as f64 * BEAT)).collect(),
        hats: (1..4).map(|beat| dip_after(&dry, &ducked, beat as f64 * BEAT + BEAT / 2.0)).collect(),
    }
}

/// Every kick dips the tone by more than 6 dB, and no hat dips it by half a
/// decibel.
fn assert_kicks_only(trigger: &str) {
    let dips = dips(trigger);
    assert!(Dips::least(&dips.kicks) > 6.0, "{trigger}: the tone dips by {:.1?} dB after the kicks, want more than 6 dB", dips.kicks);
    assert!(Dips::most(&dips.hats) < 0.5, "{trigger}: the tone dips by {:.2?} dB after the hats, want less than 0.5 dB", dips.hats);
}

#[test]
fn a_pad_trigger_dips_on_the_kicks_and_not_on_the_hats() {
    assert_kicks_only("kit_track[C2]");
}

#[test]
fn the_whole_kit_as_the_trigger_dips_on_the_hats_too() {
    // A hat crosses the duck's threshold only on its first peaks, so it dips
    // the tone less than a kick does.
    let dips = dips("kit_bus");
    assert!(Dips::least(&dips.kicks) > 6.0, "the tone dips by {:.1?} dB after the kicks, want more than 6 dB", dips.kicks);
    assert!(Dips::least(&dips.hats) > 1.2, "the tone dips by {:.1?} dB after the hats, want more than 1.2 dB", dips.hats);
}

#[test]
fn a_pad_of_a_bus_listens_to_the_kits_of_its_tracks() {
    assert_kicks_only("kit_bus[C2]");
}

#[test]
fn a_pad_is_picked_by_its_midi_number_too() {
    assert_kicks_only("kit_track[36]");
}

#[test]
fn a_pad_trigger_on_a_pitch_without_a_pad_is_an_error() {
    let source = song(&duck("kit_track[D2]"));
    let config = RenderConfig { sample_rate: SR, duration_seconds: 1.0, channels: 2, rng_seed: Some(1) };
    let error = lovelace::render_to_samples_capped(&source, &config).expect_err("a pad that does not exist must be an error");
    let message = error.to_string();
    assert!(message.contains("D2") && message.contains("kit_track"), "the error must say which pad and track: {message}");
}

#[test]
fn a_pad_trigger_follows_the_pads_level() {
    // A pad turned all the way down is silent, so it ducks nothing.
    let quiet = song(&duck("kit_track[C2]")).replace("pad(\"Kick\", kick(0.72))", "pad(\"Kick\", kick(0.72), level: -60db)");
    let dry = render(&song(""), 2.2);
    let ducked = render(&quiet, 2.2);
    let dip = dip_after(&dry, &ducked, BEAT);
    assert!(dip < 1.0, "a kick pad at -60 dB dips the tone by {dip:.1} dB, want less than 1 dB");
}


