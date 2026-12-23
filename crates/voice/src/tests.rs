use std::f32::consts::TAU;

use super::glottis::Glottis;
use super::*;

const RATE: f32 = SAMPLE_RATE as f32;

/// A relaxed, open vowel with resonances near 600, 1500 and 2600 Hz.
fn vowel() -> Shape {
    let mut shape = Shape {
        air: [-24.0; AIR],
        voiced: true,
        ..Shape::default()
    };
    for (level, hz) in shape.spectrum.iter_mut().zip(band_hz()) {
        let peak = |center: f32, width: f32, gain: f32| {
            gain - 10.0 * (1.0 + ((hz - center) / width).powi(2)).log10()
        };
        let sum = [(600.0, 60.0, 0.0), (1500.0, 90.0, -8.0), (2600.0, 130.0, -14.0)]
            .iter()
            .map(|&(c, w, g)| 10.0_f32.powf(peak(c, w, g) / 10.0))
            .sum::<f32>();
        *level = 10.0 * sum.log10();
    }
    shape
}

fn power(audio: &[f32], hz: f32) -> f32 {
    let (mut re, mut im) = (0.0, 0.0);
    for (i, x) in audio.iter().enumerate() {
        let window = 0.5 - 0.5 * (TAU * i as f32 / audio.len() as f32).cos();
        let phase = TAU * hz * i as f32 / RATE;
        re += window * x * phase.cos();
        im += window * x * phase.sin();
    }
    10.0 * ((re * re + im * im) / (audio.len() as f32).powi(2)).max(1e-20).log10()
}

/// Period by normalized autocorrelation, refined between samples.
fn pitch(audio: &[f32], low: f32, high: f32) -> f32 {
    let score = |lag: usize| {
        let (a, b) = (&audio[..audio.len() - lag], &audio[lag..]);
        let dot: f32 = a.iter().zip(b).map(|(x, y)| x * y).sum();
        dot / (a.iter().map(|x| x * x).sum::<f32>() * b.iter().map(|x| x * x).sum::<f32>())
            .sqrt()
            .max(1e-12)
    };
    let range = (RATE / high) as usize..(RATE / low) as usize;
    let top = range.clone().map(score).fold(f32::MIN, f32::max);
    let lag = range
        .clone()
        .find(|&lag| {
            score(lag) > 0.93 * top && score(lag) >= score(lag - 1) && score(lag) >= score(lag + 1)
        })
        .expect("a period");
    let (a, b, c) = (score(lag - 1), score(lag), score(lag + 1));
    RATE / (lag as f32 + 0.5 * (a - c) / (a - 2.0 * b + c))
}

fn hold(hz: f32, colour: Colour) -> Vec<f32> {
    let palette = Palette::default();
    let shape = vowel();
    let mut audio = vec![0.0; SAMPLE_RATE as usize + LATENCY];
    Throat::new().render(&mut audio, |_| palette.mix(&shape, &colour, hz, -20.0));
    audio.split_off(LATENCY + 2400)
}

#[test]
fn a_held_note_has_the_written_pitch() {
    for hz in [82.4, 110.0, 220.0, 440.0, 698.5] {
        let measured = pitch(&hold(hz, Colour::default())[..8000], hz / 1.5, hz * 1.5);
        let cents = 1200.0 * (measured / hz).log2();
        assert!(cents.abs() < 6.0, "{hz} Hz sounds {cents} cents away");
    }
}

#[test]
fn the_folds_change_the_balance_of_harmonics() {
    let tilt = |colour| {
        let audio = hold(200.0, colour);
        power(&audio, 2600.0) - power(&audio, 200.0)
    };
    let plain = tilt(Colour::default());
    let pressed = tilt(Colour {
        tension: 1.0,
        ..Colour::default()
    });
    let slack = tilt(Colour {
        tension: -1.0,
        ..Colour::default()
    });
    assert!(pressed > plain + 3.0, "pressed {pressed}, plain {plain}");
    assert!(slack < plain - 3.0, "slack {slack}, plain {plain}");
}

#[test]
fn breath_fills_the_gaps_between_harmonics() {
    let gap = |breath| {
        let audio = hold(
            300.0,
            Colour {
                breath,
                ..Colour::default()
            },
        );
        power(&audio, 3000.0)
            - (0..8)
                .map(|i| power(&audio, 3075.0 + 21.0 * i as f32))
                .fold(f32::MIN, f32::max)
    };
    let (clean, airy) = (gap(0.0), gap(0.5));
    assert!(clean > airy + 5.0, "clean {clean}, airy {airy}");
}

#[test]
fn the_mouth_moves_its_resonances() {
    let peak = |colour, low: f32, high: f32| {
        let audio = hold(50.0, colour);
        (0..40)
            .map(|i| low + (high - low) * i as f32 / 40.0)
            .map(|hz| (hz / 50.0).round() * 50.0)
            .max_by(|&a, &b| power(&audio, a).total_cmp(&power(&audio, b)))
            .expect("a peak")
    };
    let open = Colour {
        jaw: 0.8,
        ..Colour::default()
    };
    let front = Colour {
        tongue: 0.8,
        ..Colour::default()
    };
    assert!(peak(open, 350.0, 1050.0) > peak(Colour::default(), 350.0, 1050.0) + 60.0);
    assert!(peak(front, 1200.0, 2300.0) > peak(Colour::default(), 1200.0, 2300.0) + 150.0);
}

#[test]
fn the_throat_doesnt_care_how_its_output_is_sliced() {
    let palette = Palette::default();
    let shape = vowel();
    let posture = |sample: usize| {
        let hz = 220.0 * (0.4 * sample as f32 / RATE).exp2();
        palette.mix(&shape, &Colour::default(), hz, -20.0)
    };
    let mut whole = vec![0.0; 24_000];
    Throat::new().render(&mut whole, posture);
    let mut parts = Vec::new();
    let mut throat = Throat::new();
    for size in [64, 1, 512, 128, 2048, 333].iter().cycle() {
        let start = parts.len();
        if start >= whole.len() {
            break;
        }
        let mut block = vec![0.0; *size];
        throat.render(&mut block, |i| posture(start + i));
        parts.extend(block);
    }
    assert_eq!(whole[..], parts[..whole.len()]);
}

#[test]
fn a_silent_posture_is_silent_and_loud_ones_stay_finite() {
    let mut audio = vec![0.0; 9600];
    Throat::new().render(&mut audio, |_| Posture::default());
    assert!(audio.iter().all(|x| x.abs() < 1e-4));
    let palette = Palette::default();
    let wild = Colour {
        size: 0.5,
        jaw: 3.0,
        tongue: -3.0,
        lips: 3.0,
        tension: 9.0,
        breath: 4.0,
        metal: 2.0,
        density: 3.0,
        twang: 2.0,
        roughness: 5.0,
        song: 1.0,
    };
    Throat::new().render(&mut audio, |i| palette.mix(&vowel(), &wild, i as f32, -20.0));
    assert!(audio.iter().all(|x| x.is_finite()));
}

#[test]
fn glottal_shapes_fall_in_order() {
    let glottis = Glottis::new();
    let slopes: Vec<f32> = [0.4, 0.8, 1.2, 1.8, 2.6]
        .iter()
        .map(|&rd| glottis.change(1.0, rd, 40.0) - glottis.change(1.0, rd, 1.0))
        .collect();
    assert!(slopes.windows(2).all(|w| w[0] > w[1]), "{slopes:?}");
    assert_eq!(glottis.change(1.0, 1.0, 7.0), 0.0);
    assert_eq!(BANDS, band_hz().count());
}

#[test]
fn a_damaged_file_is_refused() {
    assert!(Voice::read(b"LVOICE2\0 but not really").is_err());
    assert!(Voice::read(&include_bytes!("../voices/ada.voice")[..5_000_000]).is_err());
}
