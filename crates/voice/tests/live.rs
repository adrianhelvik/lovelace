//! The instrument as a performer meets it.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use lovelace_voice::live::{Line, Player};
use lovelace_voice::{band_hz, Voice, HOP, LAG, LATENCY, SAMPLE_RATE};

thread_local!(static COUNT: Cell<usize> = const { Cell::new(0) });

struct Counting;

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let _ = COUNT.try_with(|count| count.set(count.get() + 1));
        System.alloc(layout)
    }
    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        System.dealloc(pointer, layout);
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

const RATE: usize = SAMPLE_RATE as usize;

fn ada() -> &'static Voice {
    Voice::named("ada").unwrap()
}

fn player(text: &str) -> Player {
    let mut player = Player::new(ada());
    player.load(Line::new(ada(), &ada().read_text(text)));
    player
}

fn run(player: &mut Player, seconds: f32) -> Vec<f32> {
    let mut audio = vec![0.0; (seconds * RATE as f32) as usize];
    for block in audio.chunks_mut(128) {
        player.render(block);
    }
    audio
}

fn rms(audio: &[f32]) -> f32 {
    (audio.iter().map(|x| x * x).sum::<f32>() / audio.len() as f32).sqrt()
}

/// Pitch by the best repeat of the wave near `near` Hz.
fn pitch(audio: &[f32], near: f32) -> f32 {
    pitch_within(audio, near, 1.3)
}

/// Speech moves by more than an octave, so ask how far to look.
fn pitch_within(audio: &[f32], near: f32, reach: f32) -> f32 {
    let lag = |hz: f32| RATE as f32 / hz;
    let score = |lag: usize| {
        let (a, b) = (&audio[..audio.len() - lag], &audio[lag..]);
        let dot: f32 = a.iter().zip(b).map(|(x, y)| x * y).sum();
        dot / (rms(a) * rms(b) * a.len() as f32)
    };
    let range = lag(near * reach) as usize..lag(near / reach) as usize;
    let top = range.clone().map(score).fold(f32::MIN, f32::max);
    // Two cycles repeat as well as one. The first peak is the pitch.
    let best = range
        .clone()
        .find(|&i| score(i) > 0.93 * top && score(i) >= score(i - 1) && score(i) >= score(i + 1))
        .unwrap_or(range.start);
    let (l, c, r) = (score(best - 1), score(best), score(best + 1));
    RATE as f32 / (best as f32 + 0.5 * (l - r) / (l - 2.0 * c + r))
}

fn cents(a: f32, b: f32) -> f32 {
    1200.0 * (a / b).log2()
}

#[test]
fn text_becomes_syllables() {
    for (text, count) in [
        ("hello", 2),
        ("Amazing grace, how sweet the sound", 8),
        ("singing", 2),
        ("I am 42.", 5),
        ("/ˈlʌv.leɪs/", 2),
        ("Skjærgård", 2),
        ("", 0),
        ("?!", 0),
    ] {
        let line = Line::new(ada(), &ada().read_text(text));
        assert_eq!(line.sung.beats.len(), count, "{text}");
        for beat in &line.sung.beats {
            assert!(beat.start <= beat.hold && beat.hold < beat.end, "{text}");
            assert!(line.sung.shapes[beat.hold / 120].voiced, "{text}");
        }
    }
}

#[test]
fn words_are_found_built_or_guessed() {
    let say = |text: &str| {
        let sounds = ada().read_text(text);
        ada().names(&sounds).collect::<Vec<_>>().join(" ")
    };
    assert_eq!(say("cat"), "k ae t");
    assert_eq!(say("the cat's hat"), "dh ax k ae t s hh ae t");
    assert_eq!(say("vibecoding"), "v ay b k ow d ih ng");
    assert_eq!(say("/ðə kˈæt/"), "dh ax k ae t");
    assert_eq!(say("Yes, no."), "y eh s pau n ow");
    assert_eq!(say("21"), "t w eh n t iy w ah n");
    assert_eq!(say("blorf"), "b l ao r f");
    assert_eq!(say("zate"), "z ey t");
    // These rhyme, whatever a dictionary says.
    assert_eq!(say("here near"), "hh ih r n ih r");
}

#[test]
fn a_spoken_line_sounds_and_ends() {
    let mut player = player("Leave the window open.");
    player.speak(false);
    let audio = run(&mut player, 1.2);
    assert!(rms(&audio) > 0.01);
    run(&mut player, 1.5);
    assert!(!player.active());
    assert!(rms(&run(&mut player, 0.2)) < 1e-4);
}

#[test]
fn a_note_starts_at_once_holds_in_tune_and_lets_go() {
    let mut player = player("rain");
    player.touch().vibrato = 0.0;
    for hz in [196.0, 330.0, 523.25] {
        player.note_on(hz);
        let start = run(&mut player, 0.25);
        assert!(rms(&start[RATE / 8..]) > 0.01);
        run(&mut player, 0.5);
        for _ in 0..4 {
            let held = run(&mut player, 1.0);
            assert!(rms(&held) > 0.02);
            let error = cents(pitch(&held[..4096], hz), hz);
            assert!(error.abs() < 25.0, "{hz} Hz is off by {error} cents");
        }
        player.note_off();
        run(&mut player, 1.0);
        assert!(!player.active());
    }
}

#[test]
fn each_note_takes_the_next_syllable() {
    let mut player = player("Leave the window open");
    let mut places = Vec::new();
    for _ in 0..7 {
        player.note_on(220.0);
        run(&mut player, 0.6);
        places.push(player.progress());
        player.note_off();
        run(&mut player, 0.1);
    }
    assert!(places[..6].windows(2).all(|w| w[0] < w[1]), "{places:?}");
    assert!((places[6] - places[0]).abs() < 0.01, "{places:?}");
}

#[test]
fn speech_can_slow_stop_and_run_backwards() {
    let mut player = player("Leave the window open");
    player.speak(false);
    run(&mut player, 0.3);
    player.touch().pace = 0.0;
    run(&mut player, 0.2);
    let place = player.progress();
    let held = run(&mut player, 2.0);
    assert_eq!(player.progress(), place);
    assert!(rms(&held[RATE..]) > 0.01);
    player.touch().pace = -1.0;
    run(&mut player, 0.2);
    assert!(player.progress() < place);
}

#[test]
fn an_open_mouth_and_a_closed_one_differ() {
    let mut player = player("");
    // Opening the jaw moves the first resonance from near 350 to 800 Hz.
    let openness = |player: &Player| {
        let level = |hz: f32| {
            let band = band_hz().position(|f| f >= hz).unwrap();
            player.shape().spectrum[band]
        };
        level(800.0) - level(350.0)
    };
    player.note_on(200.0);
    player.mouth(0.0, 0.0);
    run(&mut player, 0.4);
    let closed = openness(&player);
    player.mouth(0.8, 1.0);
    let audio = run(&mut player, 0.4);
    assert!(rms(&audio) > 0.01);
    assert!(openness(&player) > closed + 20.0);
}

/// The largest jump between samples, against the usual one before and after.
/// A click shows up as a jump far beyond the ones each cycle makes.
#[test]
fn hands_can_jump_without_a_click() {
    let mut player = player("Leave the window open");
    player.touch().vibrato = 0.0;
    player.note_on(220.0);
    run(&mut player, 1.0);
    let jump = |audio: &[f32]| {
        audio.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max)
    };
    let mut before = jump(&run(&mut player, 0.5));
    for change in [
        (|p: &mut Player| p.touch().colour.jaw = 1.0) as fn(&mut Player),
        |p| p.touch().colour.breath = 0.6,
        |p| p.touch().colour.jaw = -1.0,
        |p| p.slide(330.0),
        |p| p.mouth(0.2, 0.6),
        |p| p.stop(),
    ] {
        change(&mut player);
        let moved = jump(&run(&mut player, 0.3));
        run(&mut player, 0.2);
        let after = jump(&run(&mut player, 0.5));
        let usual = before.max(after);
        assert!(moved < 2.0 * usual, "{moved} against {usual}");
        before = after;
    }
}

/// One control, one change. A colour once also moved the loudness: a breathy
/// note was 8 dB louder, a tense one 8 dB softer, and a whisper was louder
/// than the voice.
#[test]
fn a_colour_is_not_a_loudness() {
    for (name, hz) in [("ada", 262.0), ("byron", 131.0)] {
        let voice = Voice::named(name).unwrap();
        let line = Line::new(voice, &voice.read_text("/nˈoʊ/"));
        let level = |change: fn(&mut Player)| {
            let mut player = Player::new(voice);
            player.load(line.clone());
            player.touch().vibrato = 0.0;
            player.note_on(hz);
            change(&mut player);
            run(&mut player, 1.0);
            20.0 * rms(&run(&mut player, 0.5)).log10()
        };
        let plain = level(|_| ());
        for change in [
            (|p: &mut Player| p.touch().colour.jaw = 1.0) as fn(&mut Player),
            |p| p.touch().colour.lips = 1.0,
            |p| p.touch().colour.breath = 0.6,
            |p| p.touch().colour.tension = 1.0,
            |p| p.touch().colour.metal = 1.0,
            |p| p.touch().colour.density = 1.0,
            |p| p.touch().colour.twang = 1.0,
        ] {
            let moved = level(change) - plain;
            assert!(moved.abs() < 1.0, "{name} is {moved:.1} dB louder");
        }
        let whisper = level(|p| p.touch().colour.breath = 1.0) - plain;
        assert!((-12.0..-1.5).contains(&whisper), "{name} whispers {whisper:.1} dB louder");
    }
}

#[test]
fn it_allocates_nothing_while_it_sounds() {
    let mut player = player("Leave the window open");
    let next = Line::new(ada(), &ada().read_text("Did you hear that?"));
    let mut block = [0.0; 128];
    COUNT.with(|count| count.set(0));
    player.speak(true);
    (0..200).for_each(|_| player.render(&mut block));
    player.note_on(220.0);
    (0..200).for_each(|_| player.render(&mut block));
    player.mouth(0.5, 0.5);
    (0..200).for_each(|_| player.render(&mut block));
    let old = player.load(next);
    player.speak(false);
    (0..200).for_each(|_| player.render(&mut block));
    player.mirror(true);
    let heard: [f32; 128] = std::array::from_fn(|i| (i as f32 / 20.0).sin());
    for _ in 0..200 {
        player.hear(&heard);
        player.render(&mut block);
    }
    assert_eq!(COUNT.with(Cell::get), 0);
    drop(old);
}

/// Play `input` to a mirror and give back what it says, without the delay.
fn reflect(player: &mut Player, input: &[f32]) -> Vec<f32> {
    let delay = LAG + LATENCY + HOP / 2;
    let mut padded = input.to_vec();
    padded.resize(input.len() + delay, 0.0);
    let mut audio = vec![0.0; padded.len()];
    for (block, heard) in audio.chunks_mut(128).zip(padded.chunks(128)) {
        player.hear(heard);
        player.render(block);
    }
    audio.split_off(delay)
}

#[test]
fn a_mirror_copies_speech() {
    let mut speaker = player("Oh, how are you? I was away.");
    speaker.speak(false);
    let said = run(&mut speaker, 2.6);
    let mut mirror = Player::new(Voice::named("byron").unwrap());
    // The first pass teaches the ear how loud this person is.
    mirror.mirror(true);
    reflect(&mut mirror, &said);
    let copy = reflect(&mut mirror, &said);
    let level = |audio: &[f32]| 20.0 * (rms(audio) + 1e-5).log10();
    let (mut close, mut voiced, mut apart) = (0, 0, Vec::new());
    for (a, b) in said.chunks(1200).zip(copy.chunks(1200)) {
        if rms(a) > 0.04 {
            let (x, y) = (pitch_within(a, 190.0, 2.0), pitch_within(b, 190.0, 2.0));
            voiced += 1;
            close += usize::from(cents(x, y).abs() < 60.0);
            apart.push(level(a) - level(b));
        }
    }
    assert!(voiced > 12, "only {voiced} strong moments");
    assert!(close * 10 >= voiced * 9, "pitch agrees in {close} of {voiced}");
    let mean = apart.iter().sum::<f32>() / apart.len() as f32;
    let spread = (apart.iter().map(|x| (x - mean).powi(2)).sum::<f32>() / apart.len() as f32).sqrt();
    assert!(mean.abs() < 6.0 && spread < 3.0, "level is off by {mean} with a spread of {spread}");
}

/// Heard at the start of a copied file: 0.6 seconds at full scale. The ear took
/// anyone louder than its first guess for a shout. People who are settled go 8 dB
/// above their strong vowels one time in a hundred.
#[test]
fn a_mirror_answers_a_stranger_at_the_right_level() {
    let mut speaker = player("Oh, how are you? I was away.");
    speaker.speak(false);
    let said = run(&mut speaker, 2.6);
    let level = |audio: &[f32]| 20.0 * (rms(audio) + 1e-5).log10();
    for gain in [0.03, 0.3, 1.0, 3.0] {
        let person: Vec<f32> = said.iter().map(|x| x * gain).collect();
        let mut mirror = Player::new(ada());
        mirror.mirror(true);
        let first = reflect(&mut mirror, &person);
        reflect(&mut mirror, &person);
        let known = reflect(&mut mirror, &person);
        for (i, (a, b)) in first.chunks(1200).zip(known.chunks(1200)).enumerate() {
            if rms(&said[i * 1200..][..a.len()]) > 0.04 {
                let off = level(a) - level(b);
                let at = i as f32 * 0.05;
                assert!(off.abs() < 8.0, "{off:.1} dB off at {at:.2} s for a person at {gain}");
            }
        }
    }
}

#[test]
fn a_key_gives_the_melody_to_a_mirror() {
    let mut speaker = player("Oh, how are you? I was away.");
    speaker.speak(true);
    let said = run(&mut speaker, 4.0);
    let mut mirror = Player::new(ada());
    mirror.touch().vibrato = 0.0;
    mirror.mirror(true);
    reflect(&mut mirror, &said[..RATE]);
    mirror.note_on(330.0);
    let sung = reflect(&mut mirror, &said[RATE..]);
    let mut right = 0;
    let parts: Vec<_> = sung[RATE / 2..].chunks_exact(1200).collect();
    let loudest = parts.iter().map(|x| rms(x)).fold(0.0, f32::max);
    let strong: Vec<_> = parts.iter().filter(|x| rms(x) > 0.3 * loudest).collect();
    for part in &strong {
        right += usize::from(cents(pitch(part, 330.0), 330.0).abs() < 60.0);
    }
    assert!(strong.len() > 15 && right * 10 >= strong.len() * 9, "{right} of {}", strong.len());
}

#[test]
fn a_mirror_is_silent_with_nobody_there() {
    let mut mirror = Player::new(ada());
    mirror.mirror(true);
    let copy = reflect(&mut mirror, &vec![0.0; RATE]);
    assert!(rms(&copy) < 1e-3, "{}", rms(&copy));
}

#[test]
fn a_higher_note_takes_more_breath() {
    let mut player = player("ah");
    let mut level = |hz: f32| {
        player.note_on(hz);
        run(&mut player, 0.6);
        20.0 * rms(&run(&mut player, 0.4)).log10()
    };
    // No two notes are alike, so compare a few.
    let octave = (0..4).map(|_| -level(262.0) + level(523.0)).sum::<f32>() / 4.0;
    assert!((4.0..14.0).contains(&octave), "{octave:.1} dB for an octave");
}

/// A voice that waits on a vowel sounds like a machine. Nobody knows how long
/// a note will be, so the mouth goes on ever more slowly.
#[test]
fn a_held_note_never_stands_still() {
    for (name, word) in [("ada", "ɹˈeɪn"), ("ada", "nɑ"), ("byron", "hˈɪɹ"), ("byron", "lˈaɪt")] {
        let voice = Voice::named(name).unwrap();
        let mut player = Player::new(voice);
        player.load(Line::new(voice, &voice.read_text(&format!("/{word}/"))));
        player.note_on(180.0);
        let mut mouths = Vec::new();
        for wait in [0.4, 0.4, 0.8, 1.6, 3.2] {
            run(&mut player, wait);
            mouths.push(player.shape().spectrum);
        }
        let from = |a: usize, b: usize| {
            let change = mouths[a].iter().zip(&mouths[b]).skip(4).take(40);
            change.map(|(a, b)| (a - b).abs()).sum::<f32>() / 40.0
        };
        for later in 1..mouths.len() {
            let moved = from(later - 1, later);
            assert!(moved > 0.1, "{name} {word} waits after note {later}: {moved:.2} dB");
        }
        assert!(from(0, 4) > 1.0, "{name} {word} moves by {:.1} dB", from(0, 4));
    }
}

/// The slow way through a vowel is for a note that lasts. After that, the rest
/// of the syllable takes no longer than it does in speech.
#[test]
fn a_note_ends_soon_after_the_hand_lets_go() {
    for word in ["ɹˈeɪn", "nɑ", "hˈɪɹ", "lˈaɪt", "spˈɛl", "ˈɪf"] {
        let line = Line::new(ada(), &ada().read_text(&format!("/{word}/")));
        let beat = line.spoken.beats[0];
        let spoken = (beat.end - beat.start) as f32 / RATE as f32;
        // However long it lasts, a held note waits here.
        let waits = (beat.hold - beat.start) as f32 / RATE as f32;
        for held in [0.05, 0.15, 0.3, 2.0] {
            let mut player = Player::new(ada());
            player.load(line.clone());
            player.note_on(220.0);
            run(&mut player, held);
            player.note_off();
            let mut left = 0.0;
            while player.beat().is_some() && left < 2.0 {
                run(&mut player, 0.01);
                left += 0.01;
            }
            let most = spoken - held.min(waits) + 0.05;
            assert!(left < most, "{word}: {left:.2} s after {held} s, {spoken:.2} s in speech");
        }
    }
}

/// Reported by ear as “bell” for “a spell” and “ray” for “rain”. The S went
/// with the “a”, and the next note cut off every last consonant.
#[test]
fn syllables_begin_where_words_do() {
    let split = |text: &str| {
        let sounds = ada().read_text(text);
        let beats = Line::new(ada(), &sounds).sung.beats;
        let says = beats.iter().map(|b| ada().names(&sounds[b.first..b.last]).collect::<Vec<_>>());
        says.map(|names| names.join(" ")).collect::<Vec<_>>().join(" | ")
    };
    assert_eq!(split("breathe a spell"), "b r iy dh | ax | s p eh l");
    assert_eq!(split("singing"), "s ih ng | ih ng");
    assert_eq!(split("she is up"), "sh iy | ih z | ah p");
    assert_eq!(split("window"), "w ih n | d ow");
    assert_eq!(split("Yes. Stay."), "y eh s | s t ey");
}

#[test]
fn every_consonant_is_sung_however_the_notes_are_played() {
    for (name, text) in [
        ("ada", "I hear the rain falling slow"),
        ("ada", "Meanwhile I'll go out to breathe a spell"),
        ("byron", "I suppose you wonder why she is coming up here"),
    ] {
        let voice = Voice::named(name).unwrap();
        let line = Line::new(voice, &voice.read_text(text));
        // Seconds between the hand that leaves and the one that lands.
        for gap in [0.0, 0.03, 0.06, 0.15] {
            let mut player = Player::new(voice);
            player.load(line.clone());
            let samples = line.sung.samples() as f32;
            let mut places = vec![0.0];
            for beat in &line.sung.beats {
                player.note_on(200.0);
                let mut late = None;
                for step in 1..=110 {
                    run(&mut player, 0.005);
                    let place = player.progress() * samples;
                    places.push(place);
                    if (beat.hold as f32..beat.coda as f32).contains(&place) {
                        late.get_or_insert(0.005 * step as f32);
                    }
                }
                let late = late.unwrap_or(f32::MAX);
                assert!(late < 0.3, "{name}: a vowel of “{text}” is {late:.2} s late");
                player.note_off();
                for _ in 0..(gap / 0.005) as usize {
                    run(&mut player, 0.005);
                    places.push(player.progress() * samples);
                }
            }
            for _ in 0..100 {
                run(&mut player, 0.005);
                places.push(player.progress() * samples);
            }
            for (i, beat) in line.sung.beats.iter().enumerate() {
                for (from, to) in [(beat.start, beat.hold), (beat.close + 1440, beat.coda)] {
                    for sound in (from..to).step_by(120).skip(1) {
                        let near = places.iter().any(|x| (x - sound as f32).abs() < 300.0);
                        assert!(near, "{name}: syllable {i} of “{text}” misses a sound, {gap} s apart");
                    }
                }
            }
        }
    }
}

/// Reported by ear as “loses substance”. “No” was 9 dB softer than “ah”: a long
/// note kept the level of the take it came from, however faintly that was said.
#[test]
fn a_melody_does_not_lose_a_word() {
    for (name, notes) in [("ada", [220.0, 330.0, 440.0]), ("byron", [110.0, 165.0, 220.0])] {
        let voice = Voice::named(name).unwrap();
        for hz in notes {
            let level = |word: &str| {
                let mut player = Player::new(voice);
                player.load(Line::new(voice, &voice.read_text(&format!("/{word}/"))));
                player.touch().vibrato = 0.0;
                player.note_on(hz);
                run(&mut player, 0.5);
                20.0 * rms(&run(&mut player, 1.0)).log10()
            };
            let ah = level("nɑ");
            for word in ["ɹˈeɪn", "lˈiv", "nˈoʊ", "lˈɛt", "ɹˈʌn", "mˈun"] {
                let less = ah - level(word);
                assert!(less < 8.0, "{name}: “{word}” at {hz} Hz is {less:.1} dB below “ah”");
            }
        }
    }
}

/// “Nothing” went to 1.5 times full scale, and a speaker stops at one.
#[test]
fn a_shout_fits_in_the_speaker() {
    let voice = Voice::named("byron").unwrap();
    let line = Line::new(voice, &voice.read_text("Nothing grows here except grass and stone."));
    for force in [0.0, 12.0] {
        let mut player = Player::new(voice);
        player.load(line.clone());
        player.touch().colour.force = force;
        player.speak(false);
        let audio = run(&mut player, 1.0);
        let peak = audio.iter().fold(0.0_f32, |most, x| most.max(x.abs()));
        assert!((0.7..1.0).contains(&peak), "{peak} at {force} dB");
    }
}
