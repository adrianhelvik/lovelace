//! `AudioEngine::process` runs in the audio callback, so after the first block
//! it must not allocate or free memory.
//!
//! This file installs a counting global allocator. It lives in its own test
//! binary so the allocator does not affect any other test.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

struct CountingAllocator;

thread_local! {
    /// True while this thread runs a counted block. Each test thread counts
    /// only its own allocations, so tests that run at the same time do not
    /// mix their counts.
    static COUNTING: Cell<bool> = const { Cell::new(false) };
    static ALLOCATIONS: Cell<usize> = const { Cell::new(0) };
    static FREES: Cell<usize> = const { Cell::new(0) };
}

fn note(counter: &'static std::thread::LocalKey<Cell<usize>>) {
    if COUNTING.try_with(Cell::get).unwrap_or(false) {
        let _ = counter.try_with(|c| c.set(c.get() + 1));
    }
}

unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        note(&ALLOCATIONS);
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        note(&FREES);
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        note(&ALLOCATIONS);
        unsafe { System.realloc(ptr, layout, size) }
    }
}

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

/// A song with every kind of processing the callback runs: synth voices with
/// per-note and summed stages, an FM synth, a sample synth, drums, a bus with
/// effects, a send, a duck and a master chain.
fn song(sample_path: &str) -> String {
    format!(
        r#"
synth lead = saw(@pitch) -> lpf(1200 + @velocity * 2000, 0.4) -> adsr(0.01, 0.1, 0.7, 0.2) -> delay(0.25, 0.3, 0.3) -> reverb(0.5, 0.3, 0.3)
synth wide = supersaw(@pitch, 7, 25, 1) -> lpf(4000) -> adsr(0.05, 0.2, 0.8, 0.3) -> chorus(0.4)
synth bell = fm(sine(@pitch), sine(@pitch * 2), 300) -> adsr(0.001, 0.3, 0.2, 0.3)
synth vox = file("{sample_path}") -> lpf(3000) -> adsr(0.01, 0.1, 1, 0.1) -> delay(0.2, 0.2, 0.3)
synth k = kick(0.8)
synth h = hat(0.3)
pattern pl = {{ C4:8 >> E4:8 >> G4:8 >> B4:8 >> C5:8 >> G4:8 >> E4:8 >> C4:8 }}
pattern pw = {{ [C3 E3 G3]:2 >> [D3 F3 A3]:2 }}
pattern pb = {{ C5:4 >> G5:4 >> E5:4 >> C6:4 }}
pattern pv = {{ C4:2 >> G4:2 }}
pattern pk = {{ C2:4 >> C2:4 >> C2:4 >> C2:4 }}
pattern ph = {{ C2:8 >> C2:8 >> C2:8 >> C2:8 >> C2:8 >> C2:8 >> C2:8 >> C2:8 }}
track tl {{ lead plays pl }}
track tw {{ wide plays pw }}
track tb {{ bell plays pb }}
track tv {{ vox plays pv }}
track tk {{ k plays pk }}
track th {{ h plays ph }}
section main {{ tl:2bars + tw:2bars + tb:2bars + tv:2bars + tk:2bars + th:2bars }}
song s {{ ctx tempo = 120; structure {{ main }} }}
bus drumbus {{
  inputs: [tk, th]
  -> compress(ratio: 3, threshold: -12db)
}}
bus pads {{
  inputs: [tw]
  -> lpf(6000)
}}
bus space {{
  inputs: []
  -> reverb(0.7, 0.3, 1.0)
}}
send(tl, space, -6db)
duck {{ trigger: drumbus  target: pads  amount: -12.0db  attack: 4.0ms  release: 150.0ms }}
master {{ mix -> compress(-12db, 3) -> limit(-1db) }}
play(s)
"#
    )
}

/// Write a short stereo WAV for the sample synth and return its path.
fn sample_file() -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("lovelace-callback-allocations-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("vox.wav");
    let frames = 22050;
    let mut samples = Vec::with_capacity(2 * frames);
    for i in 0..frames {
        let t = i as f64 / 44100.0;
        samples.push((0.4 * (2.0 * std::f64::consts::PI * 220.0 * t).sin()) as f32);
        samples.push((0.4 * (2.0 * std::f64::consts::PI * 330.0 * t).sin()) as f32);
    }
    lovelace::write_wav(&path, &samples, 44100, 2).unwrap();
    path
}

/// Allocations and frees counted while `body` runs on this thread.
fn count<T>(body: impl FnOnce() -> T) -> (T, usize, usize) {
    ALLOCATIONS.with(|c| c.set(0));
    FREES.with(|c| c.set(0));
    COUNTING.with(|c| c.set(true));
    let value = body();
    COUNTING.with(|c| c.set(false));
    (value, ALLOCATIONS.with(Cell::get), FREES.with(Cell::get))
}

/// Process five seconds of the song at `sample_rate`. Returns the
/// allocations and frees of the first block, then those of every later block.
fn callback_allocations(sample_rate: f64) -> ((usize, usize), (usize, usize)) {
    let source = song(&sample_file().display().to_string());
    let config = lovelace::RenderConfig { sample_rate, duration_seconds: 5.0, channels: 2, rng_seed: Some(3) };
    let mut engine = lovelace::prepare_audio_engine(&source, &config).expect("the song must build");
    let mut block = vec![0.0f32; 2 * engine.config.block_size];
    let ((), first_allocations, first_frees) = count(|| engine.process(&mut block));

    let blocks = (5.0 * sample_rate / engine.config.block_size as f64) as usize;
    let (peak, allocations, frees) = count(|| {
        let mut peak = 0.0f32;
        for _ in 0..blocks {
            engine.process(&mut block);
            for v in &block {
                peak = peak.max(v.abs());
            }
        }
        peak
    });
    assert!(peak > 0.05, "the song must sound at {sample_rate} Hz, peak {peak}");
    ((first_allocations, first_frees), (allocations, frees))
}

#[test]
fn processing_allocates_nothing_after_the_first_block() {
    for sample_rate in [44100.0, 48000.0] {
        let (_, (allocations, frees)) = callback_allocations(sample_rate);
        assert_eq!(
            (allocations, frees),
            (0, 0),
            "at {sample_rate} Hz, AudioEngine::process allocated {allocations} times and freed {frees} times after the first block"
        );
    }
}

#[test]
fn the_first_block_allocates_nothing_either() {
    for sample_rate in [44100.0, 48000.0] {
        let ((allocations, frees), _) = callback_allocations(sample_rate);
        assert_eq!(
            (allocations, frees),
            (0, 0),
            "at {sample_rate} Hz, the first block allocated {allocations} times and freed {frees} times"
        );
    }
}
