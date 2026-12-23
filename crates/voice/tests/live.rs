//! The instrument as a performer meets it.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use lovelace_voice::live::{Line, Player};
use lovelace_voice::{band_hz, Voice, SAMPLE_RATE};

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
    let lag = |hz: f32| RATE as f32 / hz;
    let score = |lag: usize| {
        let (a, b) = (&audio[..audio.len() - lag], &audio[lag..]);
        let dot: f32 = a.iter().zip(b).map(|(x, y)| x * y).sum();
        dot / (rms(a) * rms(b) * a.len() as f32)
    };
    let best = (lag(near * 1.3) as usize..lag(near / 1.3) as usize)
        .max_by(|&a, &b| score(a).total_cmp(&score(b)))
        .unwrap();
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

/// The largest jump between samples, against the usual one. A click shows
/// up as a jump far beyond the ones each cycle makes.
#[test]
fn hands_can_jump_without_a_click() {
    let mut player = player("Leave the window open");
    player.touch().vibrato = 0.0;
    player.note_on(220.0);
    let steady = run(&mut player, 1.5);
    let jump = |audio: &[f32]| {
        audio.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max)
    };
    let usual = jump(&steady[RATE / 2..]);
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
        assert!(moved < 2.5 * usual, "{moved} against {usual}");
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
    assert_eq!(COUNT.with(Cell::get), 0);
    drop(old);
}
