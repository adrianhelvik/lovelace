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
        let sum = [
            (600.0, 60.0, 0.0),
            (1500.0, 90.0, -8.0),
            (2600.0, 130.0, -14.0),
        ]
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
    10.0 * ((re * re + im * im) / (audio.len() as f32).powi(2))
        .max(1e-20)
        .log10()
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
fn a_moving_pitch_keeps_the_harmonics_apart() {
    let rate = SAMPLE_RATE as f32;
    let hz = |i: usize| {
        let swing = (std::f32::consts::TAU * 5.5 * i as f32 / rate).sin();
        261.0 * (0.4 / 12.0 * swing).exp2()
    };
    for tension in [-0.6, 0.0, 0.6] {
        let palette = Palette::default();
        let mut shape = Shape {
            air: [-60.0; AIR],
            poise: 1.0,
            ..vowel()
        };
        // In a soft note the top is far below the lowest harmonics.
        for (level, hz) in shape.spectrum.iter_mut().zip(band_hz()) {
            *level -= 10.0 * (hz / 400.0).max(1.0).log2();
        }
        let colour = Colour {
            tension,
            ..Colour::default()
        };
        let mut audio = vec![0.0; SAMPLE_RATE as usize];
        Throat::new().render(&mut audio, |i| palette.mix(&shape, &colour, hz(i), 0.0));
        // Listen along the moving harmonics, and halfway between them.
        let mut turns = vec![0.0_f64; audio.len()];
        for i in LATENCY + 1..audio.len() {
            turns[i] = turns[i - 1] + f64::from(hz(i - LATENCY) / rate);
        }
        let along = |harmonic: f64| {
            let span = 8 * 92;
            (4000..audio.len() - span)
                .step_by(span / 2)
                .map(|start| {
                    let (mut re, mut im) = (0.0, 0.0);
                    for i in 0..span {
                        let angle = std::f64::consts::TAU * harmonic * turns[start + i];
                        let window = 1.0 - (std::f64::consts::TAU * i as f64 / span as f64).cos();
                        re += f64::from(audio[start + i]) * window * angle.cos();
                        im += f64::from(audio[start + i]) * window * angle.sin();
                    }
                    re * re + im * im
                })
                .sum::<f64>()
        };
        for harmonic in [4.0, 7.0, 10.0, 13.0, 18.0] {
            let gap = 10.0 * (along(harmonic + 0.5) / along(harmonic)).log10();
            assert!(gap < -22.0, "tension {tension}, harmonic {harmonic}: {gap:.0} dB");
        }
    }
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
    Throat::new().render(&mut audio, |i| {
        palette.mix(&vowel(), &wild, i as f32, -20.0)
    });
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
    assert!(Voice::read(b"LVOICE3\0 but not really").is_err());
    assert!(Voice::read(&include_bytes!("../voices/ada.voice")[..5_000_000]).is_err());
}

/// What the throat says, the ear should hear.
#[test]
fn the_ear_hears_what_the_throat_says() {
    let ada = Voice::named("ada").unwrap();
    let palette = Palette::default();
    let register = ada.register();
    for (hz, name) in [(120.0, "iy"), (180.0, "aa"), (240.0, "eh"), (440.0, "uw")] {
        let symbol = ada.sound(name).unwrap();
        let take = ada
            .0
            .takes
            .iter()
            .find(|t| t.symbol == symbol && t.stress == 1 && t.voiced && t.frames > 20)
            .unwrap();
        let mut said = ada
            .0
            .at(take.anchor as f32, take.start, take.start + take.frames);
        said.voiced = true;
        let mut audio = vec![0.0; 24_000];
        Throat::new().render(&mut audio, |_| {
            palette.mix(&said, &Colour::default(), hz, -20.0)
        });
        let mut heard = Vec::new();
        Ear::new(register).hear(&audio, |shape| heard.push(shape));
        let shapes = &heard[60..180];
        assert!(shapes.iter().all(|s| s.voiced), "{name}");
        let mean =
            |f: &dyn Fn(&Shape) -> f32| shapes.iter().map(f).sum::<f32>() / shapes.len() as f32;
        let pitch = register * mean(&|s| s.pitch).exp2();
        assert!(
            (1200.0 * (pitch / hz).log2()).abs() < 12.0,
            "{name} at {pitch} Hz"
        );
        // There is only sound at the harmonics, so compare the bands there.
        // The level itself is relative.
        let mut bands: Vec<usize> = (1..=(3000.0 / hz) as usize)
            .map(|k| {
                let near = |f: f32| (f - k as f32 * hz).abs();
                (0..BANDS)
                    .zip(band_hz())
                    .min_by(|a, b| near(a.1).total_cmp(&near(b.1)))
                    .unwrap()
                    .0
            })
            .collect();
        bands.dedup();
        let peak = bands
            .iter()
            .map(|&i| said.spectrum[i])
            .fold(f32::MIN, f32::max);
        bands.retain(|&i| said.spectrum[i] > peak - 25.0);
        let difference: Vec<f32> = bands
            .iter()
            .map(|&i| mean(&|s| s.spectrum[i]) - said.spectrum[i])
            .collect();
        let offset = difference.iter().sum::<f32>() / difference.len() as f32;
        let error = (difference.iter().map(|d| (d - offset).powi(2)).sum::<f32>()
            / difference.len() as f32)
            .sqrt();
        assert!(error < 4.0, "{name} is off by {error} dB");
    }
}

#[test]
fn the_ear_tells_breath_from_voice() {
    let ada = Voice::named("ada").unwrap();
    let mut shape = vowel();
    let palette = Palette::default();
    let hear = |shape: &Shape, hz: f32| {
        let mut audio = vec![0.0; 12_000];
        Throat::new().render(&mut audio, |_| {
            palette.mix(shape, &Colour::default(), hz, -20.0)
        });
        let mut heard = Vec::new();
        Ear::new(ada.register()).hear(&audio, |s| heard.push(s));
        heard.split_off(40)
    };
    let mut readings = Vec::new();
    for air in [-30.0, -12.0, -5.0] {
        shape.air = [air; AIR];
        let heard = hear(&shape, 200.0);
        readings.push(heard.iter().map(|s| s.air[4]).sum::<f32>() / heard.len() as f32);
    }
    // The ear is careful about small readings, because real folds fill the
    // gaps between their harmonics too. The order must hold.
    assert!(
        readings.windows(2).all(|w| w[1] > w[0] + 1.0),
        "{readings:?}"
    );
    // The breath of real people, held.
    for name in ["ada", "byron"] {
        let voice = Voice::named(name).unwrap();
        let symbol = voice.sound("hh").unwrap();
        let breaths = voice
            .0
            .takes
            .iter()
            .filter(|t| t.symbol == symbol && !t.voiced);
        let (mut wrong, mut all) = (0, 0);
        for take in breaths.step_by(5).take(12) {
            let end = take.start + take.frames;
            let mut breath = voice.0.at(take.anchor as f32, take.start, end);
            breath.voiced = false;
            let heard = hear(&breath, 0.0);
            wrong += heard.iter().filter(|s| s.voiced).count();
            all += heard.len();
        }
        assert!(all > 300 && wrong * 10 < all, "{name}: {wrong} of {all}");
    }
}

/// How far forward the tongue is, in dB, at every frame of a word that is
/// sung with its vowel `long` seconds long. Starts with the vowel.
fn front(voice: &Voice, ipa: &str, long: f64) -> Vec<f32> {
    let pause = voice.sound("pau").expect("silence");
    let quiet = voice.read_text("a").remove(0);
    let quiet = Sound {
        symbol: pause,
        stress: -1,
        word: 9,
        ..quiet
    };
    let mut sounds = voice.read_text(&format!("/{ipa}/"));
    for sound in &mut sounds {
        sound.note = Some(0.3);
    }
    let vowel = sounds.iter().position(|s| s.stress >= 0).expect("a vowel") + 1;
    let sounds = [vec![quiet.clone()], sounds, vec![quiet]].concat();
    let performance = voice.perform(&sounds);
    let mut slots = Vec::new();
    let mut start = 0;
    for i in 0..sounds.len() {
        let seconds = if i == vowel { long } else { performance.seconds(i) };
        let end = start + (seconds * f64::from(SAMPLE_RATE)) as usize;
        slots.push(Slot {
            start,
            end,
            turn: None,
        });
        start = end;
    }
    let shapes = performance.trace(&slots, start);
    let scale = if voice.register() > 150.0 { 1.0 } else { 0.86 };
    let level = |shape: &Shape, low: f32, high: f32| {
        let bands = shape.spectrum.iter().zip(band_hz());
        let inside: Vec<f32> = bands
            .filter(|(_, hz)| (low * scale..high * scale).contains(hz))
            .map(|(level, _)| *level)
            .collect();
        inside.iter().sum::<f32>() / inside.len() as f32
    };
    shapes[slots[vowel].start / HOP..slots[vowel].end / HOP]
        .iter()
        .map(|s| level(s, 1900.0, 2600.0) - level(s, 1000.0, 1700.0))
        .collect()
}

const WORDS: [&str; 9] = [
    "hˈɪɹ", "jˈɔɹ", "ˈɪɹ", "nˈɪɹ", "kˈɑɹ", "ju", "jˈɛs", "wˈɛn", "fˈɔɹ",
];

/// Reported by ear as “close-i-your-a-eyes” and “mor-neh-ing”.
#[test]
fn a_mouth_reaches_a_long_vowel_soon_and_then_holds_it() {
    for name in Voice::NAMES {
        let voice = Voice::named(name).expect("a voice");
        for word in WORDS {
            let front = front(voice, word, 1.2);
            let held = front[front.len() * 2 / 5];
            for (frame, now) in front.iter().enumerate().take(front.len() / 2).skip(36) {
                assert!(
                    (now - held).abs() < 3.5,
                    "{name} {word}: {now:.0} dB after {} ms, then {held:.0}",
                    frame * 5
                );
            }
        }
    }
}

/// Reported by ear as “heyr”. The tongue went forward again before the R.
#[test]
fn a_vowel_moves_into_an_r_in_one_go() {
    for name in Voice::NAMES {
        let voice = Voice::named(name).expect("a voice");
        for word in WORDS.iter().filter(|w| w.ends_with('ɹ')) {
            let front = front(voice, word, 1.2);
            let steps = front[36..front.len() * 9 / 10].windows(10);
            let fastest = steps.map(|w| (w[9] - w[0]).abs()).fold(0.0, f32::max);
            assert!(fastest < 4.0, "{name} {word}: {fastest:.0} dB within 50 ms");
        }
    }
}

/// Reported by ear as “hee-er-thya-ray”. The opening of the mouth had been
/// stretched along with the note.
#[test]
fn a_mouth_opens_and_closes_at_its_own_pace() {
    for name in Voice::NAMES {
        let voice = Voice::named(name).expect("a voice");
        for word in ["dɑd", "ðɛs", "hɛd", "sɔs", "tʌt"] {
            let front = front(voice, word, 1.2);
            let held = front[front.len() / 2];
            let away: Vec<f32> = front.iter().map(|now| (now - held).abs()).collect();
            // It lets go at once. Easing in had made “the” into “thya”.
            assert!(away[9] < 4.0, "{name} {word}: {:.1} dB away after 45 ms", away[9]);
            let (open, close) = (18, front.len() - 24);
            for frame in open..close {
                assert!(
                    away[frame] < 2.0,
                    "{name} {word}: {:.0} dB away at {} of {} ms",
                    away[frame],
                    frame * 5,
                    front.len() * 5
                );
            }
        }
    }
}

/// Reported by ear as “lee-vuh” and “wih-mee”. These sounds had as little
/// breath in them as an L, so they buzzed.
#[test]
fn voiced_hisses_are_mostly_air() {
    for name in Voice::NAMES {
        let voice = Voice::named(name).expect("a voice");
        for text in ["leave a", "with a", "is a", "a hero"] {
            let shapes = spoken(voice, text, &["v", "dh", "z", "hh"]);
            let middle = shapes[shapes.len() / 2];
            for (air, hz) in middle.air.iter().zip(AIR_HZ) {
                if hz > 1500.0 {
                    assert!(*air > -3.0, "{name} “{text}”: {air:.0} dB of air at {hz:.0} Hz");
                }
            }
        }
    }
}

/// Reported by ear as “heer-thya-ray”. The weak vowels of speech are mostly
/// like the last one in “roses”, and a held “the” took their average.
#[test]
fn a_held_the_opens_like_a_cup() {
    for name in Voice::NAMES {
        let voice = Voice::named(name).expect("a voice");
        let front = |word| {
            let path = front(voice, word, 0.5);
            path[path.len() / 2]
        };
        let (the, cup, sit) = (front("ðˈə"), front("kˈʌp"), front("sˈɪt"));
        assert!(
            the < cup + 0.3 * (sit - cup),
            "{name}: “the” at {the:.0} dB, “cup” {cup:.0}, “sit” {sit:.0}"
        );
    }
}

/// The first reported “I hear” had 80 ms of nearly nothing in the middle. In
/// nine of ten recordings the voice goes on under an H between two vowels.
#[test]
fn an_h_inside_a_phrase_is_a_sigh() {
    for name in Voice::NAMES {
        let voice = Voice::named(name).expect("a voice");
        for text in ["I hear", "a hero", "say hello", "you have"] {
            let hum = |shape: &Shape| shape.spectrum[..6].iter().copied().fold(-99.0, f32::max);
            for (frame, shape) in spoken(voice, text, &["hh"]).iter().enumerate() {
                let level = hum(shape);
                assert!(shape.voiced, "{name} “{text}”: no voice at {} ms", 5 * frame);
                assert!(level > -20.0, "{name} “{text}”: {level:.0} dB at {} ms", 5 * frame);
            }
        }
        // After a silence the folds are still apart.
        let alone = spoken(voice, "hear", &["hh"]);
        assert!(alone.iter().take(8).all(|shape| !shape.voiced), "{name}");
    }
}

/// Reported by ear as “too flat”: a question that fell and a “Yes” that
/// hardly moved. “Where is it raining?” does fall.
#[test]
fn questions_climb_and_answers_fall() {
    for name in Voice::NAMES {
        let voice = Voice::named(name).expect("a voice");
        // Semitones from the lowest and the highest place in the last phrase
        // to its last 40 ms.
        let end = |text: &str| {
            let (sounds, slots, shapes) = read_aloud(voice, text);
            let pause = sounds[0].symbol;
            let last = sounds.len() - 2;
            let first = sounds[..last].iter().rposition(|s| s.symbol == pause);
            let first = first.expect("a silence") + 1;
            let phrase = &shapes[slots[first].start / HOP..slots[last].end / HOP];
            let mut pitch: Vec<f32> = phrase
                .iter()
                .filter(|shape| shape.voiced)
                .map(|shape| shape.pitch)
                .collect();
            let end = pitch[pitch.len() - 8..].iter().sum::<f32>() / 8.0;
            pitch.sort_by(f32::total_cmp);
            let from = |place: usize| 12.0 * (end - pitch[place]);
            (from(pitch.len() / 20), from(pitch.len() * 19 / 20))
        };
        for text in [
            "Is it still raining?",
            "Tomorrow?",
            "You did?",
            "It was late. Did you hear that?",
            "Where was she? Did you see her?",
        ] {
            let (climb, fall) = end(text);
            assert!(climb > 4.0 && fall > -1.5, "{name} “{text}”: {climb:.1} {fall:.1}");
        }
        for text in [
            "Where is it raining?",
            "And why should he care?",
            "How are you?",
            "It is still raining.",
            "Did you hear that? I did.",
            "Yes.",
            "It doesn't matter anyway.",
        ] {
            let (climb, fall) = end(text);
            assert!(climb < 1.5 && fall < -4.0, "{name} “{text}”: {climb:.1} {fall:.1}");
        }
    }
}

/// The first of these sounds in a phrase.
fn spoken(voice: &Voice, text: &str, wanted: &[&str]) -> Vec<Shape> {
    let (sounds, slots, shapes) = read_aloud(voice, text);
    let wanted: Vec<u8> = wanted.iter().filter_map(|name| voice.sound(name)).collect();
    let at = sounds.iter().position(|s| wanted.contains(&s.symbol));
    let slot = &slots[at.expect("the sound")];
    shapes[slot.start.div_ceil(HOP)..slot.end / HOP].to_vec()
}

/// Text between two silences, at a speaking pace.
fn read_aloud(voice: &Voice, text: &str) -> (Vec<Sound>, Vec<Slot>, Vec<Shape>) {
    let mut sounds = voice.read_text(text);
    let quiet = Sound {
        symbol: voice.sound("pau").expect("silence"),
        stress: -1,
        word: 99,
        punctuation: None,
        ..sounds[0].clone()
    };
    sounds.insert(0, quiet.clone());
    sounds.push(quiet);
    let performance = voice.perform(&sounds);
    let mut start = 0;
    let slots: Vec<Slot> = (0..sounds.len())
        .map(|i| {
            let from = start;
            start += (performance.seconds(i) * f64::from(SAMPLE_RATE)) as usize;
            Slot { start: from, end: start, turn: None }
        })
        .collect();
    let shapes = performance.trace(&slots, start);
    (sounds, slots, shapes)
}
