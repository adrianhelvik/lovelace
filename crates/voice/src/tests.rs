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
    hold_shape(vowel(), hz, colour)
}

fn hold_shape(shape: Shape, hz: f32, colour: Colour) -> Vec<f32> {
    let palette = Palette::default();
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

/// Reported by ear as “a bit flat”. A louder note was the same note turned up.
/// Twenty singers and 28 actors open the voice, and the singers do it more.
/// The jaw opens as well, and then a resonance may land on a harmonic. The note
/// still grows by as much as you ask for.
#[test]
fn a_harder_push_opens_the_voice() {
    let cases = [130.0, 261.0, 392.0]
        .into_iter()
        .flat_map(|hz| [(hz, 1.0, 0.8, 1.4), (hz, 0.0, 0.95, 1.2)]);
    for (hz, song, dull, bright) in cases {
        let pushed = |force| hold(hz, Colour { force, song, ..Colour::default() });
        let whole = |audio: &[f32]| {
            10.0 * (audio.iter().map(|x| x * x).sum::<f32>() / audio.len() as f32).log10()
        };
        let high = (2600.0_f32 / hz).round() * hz;
        let (soft, loud) = (pushed(-6.0), pushed(6.0));
        let gain = whole(&loud) - whole(&soft);
        let first = power(&loud, hz) - power(&soft, hz);
        let third = power(&loud, high) - power(&soft, high);
        assert!((gain - 12.0).abs() < 0.3, "{hz} Hz grows by {gain:.1} dB, not 12");
        assert!(first < dull * gain, "{hz} Hz: the first harmonic grows by {first:.1}");
        assert!(third > bright * gain, "{hz} Hz: the ring grows by {third:.1}");
    }
}

/// Reported by ear as “electric”. The voices sang as hard as they read aloud.
/// Singers of a calm, held vowel are duller than that, and no quieter. The folds
/// are equally steady here, because jitter alone blurs the high harmonics.
#[test]
fn a_note_is_sung_more_gently_than_a_word_is_read() {
    for hz in [130.0, 196.0, 261.0, 392.0] {
        let steady = Shape { poise: 1.0, ..vowel() };
        let made = |song| hold_shape(steady, hz, Colour { song, ..Colour::default() });
        let (read, sung) = (made(0.0), made(1.0));
        let whole = |audio: &[f32]| {
            10.0 * (audio.iter().map(|x| x * x).sum::<f32>() / audio.len() as f32).log10()
        };
        let high = (2600.0_f32 / hz).round() * hz;
        let ring = |audio: &[f32]| power(audio, high) - whole(audio);
        let level = whole(&sung) - whole(&read);
        let softer = ring(&read) - ring(&sung);
        assert!(level.abs() < 0.3, "{hz} Hz changes by {level:.1} dB when sung");
        assert!((1.0..5.0).contains(&softer), "{hz} Hz rings {softer:.1} dB less when sung");
    }
}

/// Every note used to swell in the middle, and all of them alike.
#[test]
fn a_note_is_struck_and_let_go() {
    let force = |habit: f32, since: f32, length: f32| {
        Effort::at(Moment {
            since,
            left: Some(length - since),
            fresh: false,
            last: false,
            habit,
            arc: 0.0,
        })
        .force
    };
    for length in [0.3, 0.6, 1.0, 2.5] {
        let fall = |habit| force(habit, 0.05, length) - force(habit, 0.9 * length, length);
        assert!((1.5..4.5).contains(&fall(0.0)), "falls {:.1} in {length} s", fall(0.0));
        assert!(fall(-0.8) > fall(0.8) + 2.0, "every note has the same shape");
    }
}

/// Reported by ear as “like an organ”. Some notes were carried through to
/// the end at full strength, even when a breath came next.
#[test]
fn a_breath_runs_out() {
    for length in [1.0, 2.5] {
        for habit in [-1.0, 0.0, 1.0] {
            let force = |place: f32| {
                let moment = Moment {
                    since: place * length,
                    left: Some((1.0 - place) * length),
                    fresh: false,
                    last: true,
                    habit,
                    arc: 0.0,
                };
                Effort::at(moment).force
            };
            let fall = force(0.5) - force(0.83);
            assert!((0.5..9.0).contains(&fall), "{fall:.1} dB in {length} s, habit {habit}");
            assert!(force(0.83) - force(0.6) < 0.0, "it starts to fall by then");
        }
    }
}

/// Most notes ended before the vibrato got there, so they stood still.
#[test]
fn vibrato_arrives_while_the_note_is_young() {
    for habit in [-1.0, 0.0, 1.0] {
        let effort = Effort::at(Moment {
            since: 0.25,
            left: Some(0.5),
            fresh: true,
            last: false,
            habit,
            arc: 0.0,
        });
        assert!(effort.vibrato > 0.6, "{:.2} of it after 250 ms", effort.vibrato);
    }
}

/// Averages had shortened the long vowels and lengthened the short ones. The
/// speakers score 70 and 66 on this, the normalized pairwise variability of
/// their vowels, and Ada and Byron 61 and 58.
#[test]
fn a_sentence_keeps_its_beat() {
    for name in Voice::NAMES {
        let voice = Voice::named(name).expect("a voice");
        let vowels = "aa ae ah ao aw ax ay eh er ey ih iy ow oy uh uw";
        let vowels: Vec<u8> = vowels.split(' ').filter_map(|v| voice.sound(v)).collect();
        let texts = [
            "Then came my boy code.",
            "And as we hurried up town, Joe Goose explained.",
            "The scents of strange vegetation blew off the tropic land.",
            "The life there was healthful and athletic, but too juvenile.",
            "She had a warm coat, but the wind went straight through it.",
            "It was the first time in years that the whole family came.",
        ];
        let mut steps = Vec::new();
        for text in texts {
            let (sounds, slots, _) = read_aloud(voice, text);
            let lengths: Vec<f32> = sounds
                .iter()
                .zip(&slots)
                .filter(|(sound, _)| vowels.contains(&sound.symbol))
                .map(|(_, slot)| (slot.end - slot.start) as f32)
                .collect();
            steps.extend(lengths.windows(2).map(|w| 200.0 * (w[0] - w[1]).abs() / (w[0] + w[1])));
        }
        let beat = steps.iter().sum::<f32>() / steps.len() as f32;
        assert!((59.0..85.0).contains(&beat), "{name} beats {beat:.0}");
    }
}

/// Reported by ear as “a bit flat”. Readers place the top tenth of their pitch
/// 4.3 semitones above the middle. The recorded voices did 2.7 and 3.1.
#[test]
fn accents_reach_as_high_as_people_take_them() {
    for name in Voice::NAMES {
        let voice = Voice::named(name).expect("a voice");
        let texts = [
            "The scents of strange vegetation blew off the tropic land.",
            "She had a warm coat, but the wind went straight through it.",
            "I never said that he was the one who took the money.",
            "It was the first time in years that the whole family came.",
        ];
        let reach = texts.map(|text| {
            let mut pitch: Vec<f32> = read_aloud(voice, text)
                .2
                .iter()
                .filter(|shape| shape.voiced)
                .map(|shape| 12.0 * shape.pitch)
                .collect();
            pitch.sort_by(f32::total_cmp);
            pitch[pitch.len() * 9 / 10] - pitch[pitch.len() / 2]
        });
        let mean = reach.iter().sum::<f32>() / reach.len() as f32;
        assert!((3.4..5.4).contains(&mean), "{name} reaches {mean:.1}: {reach:.1?}");
    }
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
        force: 24.0,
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
    let (shapes, vowel) = held(voice, ipa, long);
    let scale = if voice.register() > 150.0 { 1.0 } else { 0.86 };
    let level = |shape: &Shape, low: f32, high: f32| {
        let bands = shape.spectrum.iter().zip(band_hz());
        let inside: Vec<f32> = bands
            .filter(|(_, hz)| (low * scale..high * scale).contains(hz))
            .map(|(level, _)| *level)
            .collect();
        inside.iter().sum::<f32>() / inside.len() as f32
    };
    shapes[vowel]
        .iter()
        .map(|s| level(s, 1900.0, 2600.0) - level(s, 1000.0, 1700.0))
        .collect()
}

/// A word sung with its vowel `long` seconds long, and where the vowel is.
fn held(voice: &Voice, ipa: &str, long: f64) -> (Vec<Shape>, std::ops::Range<usize>) {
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
    (shapes, slots[vowel].start / HOP..slots[vowel].end / HOP)
}

const WORDS: [&str; 9] = [
    "hˈɪɹ", "jˈɔɹ", "ˈɪɹ", "nˈɪɹ", "kˈɑɹ", "ju", "jˈɛs", "wˈɛn", "fˈɔɹ",
];

/// Reported by ear as “close-i-your-a-eyes” and “mor-neh-ing”. A mouth that
/// turns back and forth adds a syllable.
#[test]
fn a_mouth_turns_once_in_a_long_vowel_at_most() {
    for name in Voice::NAMES {
        let voice = Voice::named(name).expect("a voice");
        for word in WORDS.iter().chain(&["dɑd", "hɛd", "tʌt", "nˈoʊ", "dˈeɪ"]) {
            let front = front(voice, word, 1.2);
            let mut turns = 0;
            let (mut low, mut high, mut way) = (front[24], front[24], 0);
            for &now in &front[24..front.len() - 12] {
                (low, high) = (low.min(now), high.max(now));
                if way <= 0 && now - low > 5.0 || way >= 0 && high - now > 5.0 {
                    turns += i32::from(way != 0);
                    way = if now - low > 5.0 { 1 } else { -1 };
                    (low, high) = (now, now);
                }
            }
            assert!(turns < 2, "{name} {word} turns {turns} times: {front:.0?}");
        }
    }
}

/// Reported by ear as “a bit flat”. Singers change the shape of a long vowel
/// by 6 dB from start to end, and four speakers move 8 to 10 dB in these words.
/// Ours used to wait in the middle.
#[test]
fn a_long_vowel_never_stands_still() {
    for name in Voice::NAMES {
        let voice = Voice::named(name).expect("a voice");
        let mut moves = Vec::new();
        for word in WORDS.iter().chain(&["dɑd", "hɛd", "tʌt", "nˈoʊ", "dˈeɪ"]) {
            let (shapes, vowel) = held(voice, word, 1.2);
            let mouth = |at: f32| {
                let frame = vowel.start + (at * vowel.len() as f32) as usize;
                let shape = shapes[frame].spectrum;
                let mean = shape[4..44].iter().sum::<f32>() / 40.0;
                shape.map(|level| level - mean)
            };
            let apart = |a: f32, b: f32| {
                let (a, b) = (mouth(a), mouth(b));
                let square: f32 = (4..44).map(|i| (a[i] - b[i]).powi(2)).sum();
                (square / 40.0).sqrt()
            };
            // A quarter of a second in the middle, wherever it is.
            for at in [0.25, 0.4, 0.55] {
                let moved = apart(at, at + 0.2);
                assert!(moved > 0.4, "{name} {word} waits at {at}: {moved:.1} dB");
            }
            moves.push(apart(0.1, 0.9));
        }
        moves.sort_by(f32::total_cmp);
        let usual = moves[moves.len() / 2];
        assert!((3.5..10.0).contains(&usual), "{name}: {usual:.1} dB from start to end");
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
            for long in [0.8, 1.6, 3.2] {
                let front = front(voice, word, long);
                let last = front.len() - 1;
                for (edge, near, middle) in [
                    (0, 18, last * 2 / 5),
                    (last, last - 18, last * 4 / 5),
                ] {
                    let whole = front[middle] - front[edge];
                    let share = (front[near] - front[edge]) / whole;
                    assert!(
                        whole.abs() < 6.0 || share > 0.4,
                        "{name} {word}: {share:.1} of {whole:.0} dB in 90 of {} ms",
                        front.len() * 5
                    );
                }
            }
        }
    }
}

/// The takes in “nah” come from the end of a sentence, where the voice dies
/// away. Slowed down, that took a second and 24 dB.
#[test]
fn a_long_note_does_not_fade_with_its_sentence() {
    for name in Voice::NAMES {
        let voice = Voice::named(name).expect("a voice");
        for word in ["nɑ", "si", "stˈeɪ", "ɡɔn", "hɪɹ", "lˈaɪt", "ɹˈeɪn"] {
            for long in [1.6, 3.2] {
                let (shapes, vowel) = held(voice, word, long);
                let vowel = &shapes[vowel];
                let power = |place: f32| vowel[(vowel.len() as f32 * place) as usize].power();
                let places = (4..=18).map(|i| power(i as f32 / 20.0));
                let (low, high) = places.fold((f32::MAX, f32::MIN), |(l, h), x| (l.min(x), h.max(x)));
                assert!(high - low < 7.0, "{name} {word}: {:.0} dB in {long} s", high - low);
            }
        }
    }
}

/// Reported by ear as “loses too much vocal weight”. The N of “rain” came from
/// the end of a sentence, and was 20 dB fainter than the note before it.
#[test]
fn the_last_hum_of_a_word_is_sung_too() {
    for name in Voice::NAMES {
        let voice = Voice::named(name).expect("a voice");
        for word in ["ɹˈeɪn", "hˈɪɹ", "spˈɛl", "sˈʌm", "sˈɔŋ", "fˈɔl"] {
            let (shapes, vowel) = held(voice, word, 1.6);
            let most = |frames: &[Shape]| frames.iter().map(Shape::power).fold(f32::MIN, f32::max);
            let note = most(&shapes[vowel.end - 60..vowel.end - 30]);
            let hum = most(&shapes[vowel.end + 6..vowel.end + 10]);
            assert!(note - hum < 13.0, "{name} {word} ends {:.0} dB below its note", note - hum);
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
            the < 0.5 * (cup + sit),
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
            assert!(climb > 4.0 && fall > -0.8, "{name} “{text}”: {climb:.1} {fall:.1}");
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

/// Median pitch in semitones, mean push in dB and length in seconds.
fn state(voice: &Voice, text: &str) -> (f32, f32, f32) {
    let (_, slots, shapes) = read_aloud(voice, text);
    let (from, to) = (slots[1].start / HOP, slots[slots.len() - 2].end / HOP);
    let voiced: Vec<&Shape> = shapes[from..to].iter().filter(|s| s.voiced).collect();
    let mut pitch: Vec<f32> = voiced.iter().map(|s| 12.0 * s.pitch).collect();
    pitch.sort_by(f32::total_cmp);
    let push = voiced.iter().map(|s| s.force + s.push).sum::<f32>() / voiced.len() as f32;
    (pitch[pitch.len() / 2], push, (to - from) as f32 * 0.005)
}

/// Reported by ear: “the speaker doesn't seem to change their mind or
/// emotional state as they speak”. The bounds are around the performances of
/// 28 actors that most listeners recognised.
#[test]
fn a_direction_changes_the_whole_speaker() {
    for name in Voice::NAMES {
        let voice = Voice::named(name).expect("a voice");
        let text = "I'm on my way to the meeting.";
        let plain = state(voice, text);
        let (louder, higher) = (state(voice, &text.replace('.', "!")), 0.4..1.8);
        assert!(higher.contains(&(louder.0 - plain.0)), "{name} exclaims {louder:?}, {plain:?}");
        assert!((0.8..3.0).contains(&(louder.1 - plain.1)), "{name}: {louder:?}, {plain:?}");
        for (direction, pitch, push, length) in [
            ("angry", 5.0..8.0, 10.0..16.0, 0.76..0.88),
            ("happy", 4.0..7.0, 6.0..11.0, 0.85..0.95),
            ("afraid", 5.0..8.0, 5.0..10.0, 0.9..1.0),
            ("sad", -1.0..1.0, -6.5..-3.0, 1.04..1.15),
        ] {
            let felt = state(voice, &format!("[{direction}] {text}"));
            let (up, louder, longer) = (felt.0 - plain.0, felt.1 - plain.1, felt.2 / plain.2);
            assert!(pitch.contains(&up), "{name}, {direction}: {up:.1} semitones");
            assert!(push.contains(&louder), "{name}, {direction}: {louder:.1} dB");
            assert!(length.contains(&longer), "{name}, {direction}: {longer:.2} times as long");
        }
    }
}

/// Joy and fear are both high and loud. A blind listener heard neither. The
/// actors people recognised were wide when happy and narrow when afraid, and
/// neither fell away like a plain reading.
#[test]
fn joy_is_wide_and_fear_is_narrow() {
    let texts = [
        "Maybe tomorrow it will be cold.",
        "I think I have a doctor's appointment.",
        "The airplane is almost full.",
        "It's eleven o'clock.",
        "I wonder what this is about.",
    ];
    for name in Voice::NAMES {
        let voice = Voice::named(name).expect("a voice");
        // Width and climb in semitones.
        let melody = |direction: &str, text: &str| {
            let text = format!("[{direction}] {text}");
            let shapes = read_aloud(voice, &text).2;
            let voiced = shapes.iter().filter(|s| s.voiced);
            let pitch: Vec<f32> = voiced.map(|s| 12.0 * s.pitch).collect();
            let mut sorted = pitch.clone();
            sorted.sort_by(f32::total_cmp);
            let at = |share: f32| sorted[(share * (sorted.len() - 1) as f32) as usize];
            // Along the straight line through all but the last fall.
            let body = &pitch[..pitch.len() * 7 / 8];
            let center = 0.5 * (body.len() - 1) as f32;
            let mean = body.iter().sum::<f32>() / body.len() as f32;
            let away = |i: usize| i as f32 - center;
            let tilt: f32 = body.iter().enumerate().map(|(i, x)| away(i) * (x - mean)).sum();
            let spread: f32 = (0..body.len()).map(|i| away(i).powi(2)).sum();
            (at(0.9) - at(0.1), tilt / spread * body.len() as f32)
        };
        let usual = |direction: &str| {
            let (wide, climb) = texts
                .iter()
                .map(|text| melody(direction, text))
                .fold((0.0, 0.0), |sum, one| (sum.0 + one.0, sum.1 + one.1));
            (wide / texts.len() as f32, climb / texts.len() as f32)
        };
        let (plain, happy, afraid) = (usual("plainly"), usual("happy"), usual("afraid"));
        assert!(happy.0 > 1.5 * afraid.0, "{name}: {:.1} and {:.1}", happy.0, afraid.0);
        for (feeling, climb) in [("happy", happy.1), ("afraid", afraid.1)] {
            assert!(climb > plain.1 + 1.5, "{name}, {feeling}: {climb:.1}, plain {:.1}", plain.1);
        }
    }
}

/// Reported by ear: “it almost sounds like somebody switching acting
/// directions between sentences”.
#[test]
fn a_mood_fades_into_the_next_sentence() {
    for name in Voice::NAMES {
        let voice = Voice::named(name).expect("a voice");
        let text = "[angry] Did you even try to call? [plainly] It doesn't matter to me now.";
        let (sounds, slots, shapes) = read_aloud(voice, text);
        let turn = sounds.iter().position(|s| s.punctuation == Some('?')).expect("a question");
        let start = slots[turn + 2].start / HOP;
        let force = |seconds: f32| shapes[start + (seconds / 0.005) as usize].force;
        assert!((2.5..7.0).contains(&force(0.2)), "{name}: {:.1} dB of anger", force(0.2));
        assert!(force(1.2) < 0.4 * force(0.2), "{name} stays angry, {:.1} dB", force(1.2));
    }
}

#[test]
fn a_direction_lasts_until_the_next_one() {
    let ada = Voice::named("ada").expect("a voice");
    let moods = |text: &str| -> Vec<f32> {
        let mut forces: Vec<f32> = ada.read_text(text).iter().map(|s| s.mood.force).collect();
        forces.dedup();
        forces
    };
    let force = |name: &str| Mood::read(name).expect("a direction").force;
    assert_eq!(
        moods("Well. [softly] Come in, sit down. [very angry] Now! [plainly] Thank you."),
        [0.0, force("softly"), force("very angry"), 0.0],
    );
    // A written pronunciation keeps it.
    let written = crate::transcribe("[a little sad] Come in.");
    assert_eq!(written, "[a little sad] kˈʌm ɪn.");
}

/// A reader said “to” in 30 ms where we took 90. We said “too”.
#[test]
fn to_is_weak_before_a_consonant() {
    let written = crate::transcribe("I want to go to a place to eat, and who to?");
    assert_eq!(written, "aɪ wˈɑnt tə ɡˈoʊ tu ə plˈeɪs tu ˈit, ənd hu tu?");
}

/// A listener on “the kettle was already singing when we came downstairs”: the
/// clause is rushed, and gives “when” little room.
#[test]
fn a_long_sentence_has_room_for_a_breath() {
    let breathes = |text: &str| crate::transcribe(text).contains(',');
    assert!(breathes("The kettle was already singing when we came downstairs."));
    assert!(breathes("She folded the letter twice and put it back in the drawer."));
    assert!(!breathes("Bread and butter."));
    assert!(!breathes("I know when you are lying."));
    assert!(!breathes("Tell me the truth about when."));
    let written = crate::transcribe("The kettle was already singing, when we came downstairs.");
    assert_eq!(written.matches(',').count(), 1, "one breath is enough");
}

/// Leaning on a word used to give it a peak of its own. The words after it
/// carried on as if nothing had been said.
#[test]
fn a_speaker_lets_go_after_the_word_they_lean_on() {
    for name in Voice::NAMES {
        let voice = Voice::named(name).expect("a voice");
        let part = |text: &str, words: std::ops::Range<usize>| {
            let (sounds, slots, shapes) = read_aloud(voice, text);
            let inside = |s: &Sound| words.contains(&s.word) && s.symbol != sounds[0].symbol;
            let frames = sounds
                .iter()
                .zip(&slots)
                .filter(|(sound, _)| inside(sound))
                .flat_map(|(_, slot)| slot.start / HOP..slot.end / HOP)
                .filter(|&i| shapes[i].voiced);
            let (mut pitch, mut push, mut count) = (0.0, 0.0, 0.0);
            for i in frames {
                pitch += 12.0 * shapes[i].pitch;
                push += shapes[i].push;
                count += 1.0;
            }
            (pitch / count, push / count)
        };
        let (plain, led) = (
            "My mother wanted the money for Diana.",
            "My *mother* wanted the money for Diana.",
        );
        let (before, on) = (part(plain, 2..3), part(led, 2..3));
        assert!(on.0 > before.0 + 1.5, "{name} raises the word by {:.1}", on.0 - before.0);
        assert!(on.1 > before.1 + 2.5, "{name} pushes it by {:.1} dB", on.1 - before.1);
        let (before, after) = (part(plain, 4..8), part(led, 4..8));
        assert!(after.0 < before.0 - 0.5, "{name}: {:.1} semitones", after.0 - before.0);
        assert!(after.1 < before.1 - 1.0, "{name}: {:.1} dB", after.1 - before.1);
    }
}

/// The page sends its lines to the audio thread as numbers.
#[test]
fn a_line_arrives_as_it_was_sent() {
    let ada = Voice::named("ada").expect("a voice");
    let sent = live::Line::new(ada, &ada.read_text("[breathy, loud] I *never* said that."));
    let got = live::Line::from_floats(&sent.to_floats()).expect("a line");
    let state = |line: &live::Line| -> Vec<[f32; 4]> {
        let shapes = line.spoken.shapes.iter();
        shapes.map(|s| [s.pitch, s.push, s.force, s.breath]).collect()
    };
    assert!(state(&sent).iter().any(|s| s[1] > 2.0 && s[2] > 4.0 && s[3] > 0.2));
    assert_eq!(state(&sent), state(&got));
}

/// Reported by ear: “the bridge” had an “awkward, slightly broken onset”. The
/// voice stopped in the B. Between two voiced sounds the median B, D and G of
/// both speakers is voiced all the way, and lasts 40 to 75 ms.
#[test]
fn a_voiced_stop_keeps_humming_between_vowels() {
    for name in Voice::NAMES {
        let voice = Voice::named(name).expect("a voice");
        let texts = [
            "The bridge was closed, and there was nobody on the road.",
            "I never said that he was the one who took the body.",
            "They began to dig in the garden behind a big old building.",
            "Maybe it will be a better day to go.",
            "He had a rubber band around the baby's ladder.",
        ];
        let (mut shares, mut lengths) = (Vec::new(), Vec::new());
        for text in texts {
            let (sounds, slots, shapes) = read_aloud(voice, text);
            let kind = |i: usize| context::class(voice.names(&sounds[i..=i]).next().unwrap());
            for i in 1..sounds.len() - 1 {
                let stop = kind(i) == context::Class::VoicedStop;
                if stop && kind(i - 1).sonorant() && kind(i + 1).sonorant() {
                    let frames = slots[i].start / HOP..slots[i].end / HOP;
                    let voiced = frames.clone().filter(|&k| shapes[k].voiced).count();
                    shares.push(voiced as f32 / frames.len() as f32);
                    lengths.push(5.0 * frames.len() as f32);
                }
            }
        }
        shares.sort_by(f32::total_cmp);
        lengths.sort_by(f32::total_cmp);
        let quarter = shares[shares.len() / 4];
        assert!(quarter > 0.9, "{name}: a quarter of them hums for {quarter:.2} or less");
        let long = lengths[lengths.len() * 9 / 10];
        assert!(long <= 110.0, "{name}: one in ten lasts {long} ms or more");
    }
}

/// Reported by ear: “standing” came out as “s … anding”. English has several
/// kinds of T, and the one after an S has no puff of air. In the recordings of
/// four speakers it has 4 to 15 dB less than one that starts a stressed word. Ten
/// words of each are a small sample, so ask for half of the smallest.
#[test]
fn a_t_after_an_s_has_no_puff() {
    let level = |shape: &Shape| {
        let bands = &shape.spectrum[2..60];
        let power: f32 = bands.iter().map(|level| 10f32.powf(level / 10.0)).sum();
        10.0 * (power / bands.len() as f32).log10()
    };
    // All the air between the closure and the voice, next to the vowel, in dB.
    let puff = |voice: &Voice, word: &str| {
        let text = format!("I think they saw the {word} again.");
        let (sounds, slots, shapes) = read_aloud(voice, &text);
        let t = voice.sound("t");
        let at = sounds.iter().position(|s| Some(s.symbol) == t).expect("a T");
        let vowel = (slots[at + 1].start + slots[at + 1].end) / 2 / HOP;
        let from = slots[at].start / HOP;
        let last = (from..vowel).rev().find(|&k| !shapes[k].voiced).unwrap_or(from);
        let closed = (from..=last)
            .min_by(|&a, &b| level(&shapes[a]).total_cmp(&level(&shapes[b])))
            .unwrap_or(from);
        let air = |shape: &Shape| 10f32.powf((level(shape) - level(&shapes[vowel])) / 10.0);
        10.0 * shapes[closed..=last].iter().map(air).sum::<f32>().log10()
    };
    for name in Voice::NAMES {
        let voice = Voice::named(name).expect("a voice");
        let mean = |words: [&str; 10]| words.iter().map(|word| puff(voice, word)).sum::<f32>() / 10.0;
        let after_s = mean([
            "store", "stall", "steam", "stick", "stool", "stone", "steak", "star", "stamp", "stand",
        ]);
        let first = mean([
            "tore", "tall", "team", "tick", "tool", "tone", "take", "tar", "tan", "town",
        ]);
        assert!(first - after_s > 2.0, "{name}: {after_s:.1} dB after S, {first:.1} dB without");
    }
}

/// Reported by ear: “crowded syllables, with ‘do’ arriving too quickly”. A
/// speaker slows down where a thought ends, even if nobody pauses.
#[test]
fn a_thought_ends_slowly() {
    for name in Voice::NAMES {
        let voice = Voice::named(name).expect("a voice");
        let vowel = |text: &str, word: usize| {
            let (sounds, slots, _) = read_aloud(voice, text);
            let inside = |s: &Sound| s.word == word && s.stress >= 0;
            let at = sounds.iter().position(inside).expect("a vowel");
            (slots[at].end - slots[at].start) as f32
        };
        // The same word where a thought ends, and where it goes on.
        let ends = vowel("She sat down and cried.", 3)
            + vowel("We went home when it rained.", 3)
            + vowel("I will go if you want.", 3)
            + vowel("What did you do with the key?", 4);
        let goes_on = vowel("She put down the book.", 3)
            + vowel("We have home cooking there.", 3)
            + vowel("I will go back there.", 3)
            + vowel("What did you do that for?", 4);
        let slower = ends / goes_on;
        assert!(slower > 1.12, "{name} takes {slower:.2} times as long");
    }
}

/// Reported by ear: “can't find the other half”. The speaker that the voice
/// learned from had swallowed the “I” in front of it.
#[test]
fn the_first_word_is_said() {
    for name in Voice::NAMES {
        let voice = Voice::named(name).expect("a voice");
        let texts = [
            "I can't find the other half of this puzzle.",
            "I think we should ask someone who knows.",
            "I forgot my keys again.",
            "It got so quiet that I could hear the snow.",
            "I had faith in them.",
        ];
        for text in texts {
            let (_, slots, shapes) = read_aloud(voice, text);
            let level = |shape: &Shape| shape.spectrum[3..40].iter().sum::<f32>() / 37.0;
            let mut voiced: Vec<f32> = shapes.iter().filter(|s| s.voiced).map(level).collect();
            voiced.sort_by(f32::total_cmp);
            let strong = voiced[voiced.len() * 4 / 5];
            let word = &shapes[slots[1].start / HOP..slots[1].end / HOP];
            let said = word.iter().filter(|s| s.voiced && level(s) > strong - 12.0).count();
            assert!(said >= 6, "{name} “{text}”: {} ms", 5 * said);
        }
    }
}

/// Reported by ear as “a sharp tick” inside “suppose you”. The reader had
/// stopped after the Z, and the silence was filed as a part of it. Only a stop
/// can wait behind closed lips.
#[test]
fn no_sound_hides_a_pause() {
    for name in Voice::NAMES {
        let bank = &Voice::named(name).expect("a voice").0;
        let power = |frame: usize, take: &bank::Take| {
            bank.at(frame as f32, take.start, take.start + take.frames).power()
        };
        let mut levels: Vec<f32> = bank.takes.iter().map(|take| power(take.anchor, take)).collect();
        levels.sort_by(f32::total_cmp);
        let loud = levels[levels.len() * 9 / 10];
        for take in &bank.takes {
            let sound = bank.names[usize::from(take.symbol)].as_str();
            if matches!(sound, "pau" | "p" | "t" | "k" | "b" | "d" | "g" | "ch" | "jh") {
                continue;
            }
            let quiet = (take.start..take.start + take.frames).map(|k| power(k, take) < loud - 36.0);
            let longest = quiet.fold((0, 0), |(run, most), quiet| {
                let run = if quiet { run + 1 } else { 0 };
                (run, most.max(run))
            });
            let ms = 5 * longest.1;
            assert!(ms < 170, "{name}: silent for {ms} ms inside “{sound}”");
        }
    }
}
