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
synth lead = saw(@pitch) -> lpf(1200 + @velocity * 2000, 0.4) -> adsr(0.01, 0.1, 0.7, 0.2) -> delay(0.25, 0.3, 0.3) -> reverb(0.5, 0.3, 0.3) -> comb(0.05, 0.7) -> phaser(0.5, 0.7)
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
    // Each call writes its own file, because tests that run at the same time
    // would otherwise read a file another one is still writing.
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let path = dir.join(format!("vox-{n}.wav"));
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

// ── Every effect and filter the language offers ─────────────────────────────

/// Built-in functions that do something other than build a processor when
/// called, so the sweep below does not call them.
const NOT_PROCESSORS: [&str; 12] = [
    "play", "print", "dbg", "seed", "duck", "file", "drums", "route_sample", "trigger_sample", "create_bus",
    "fade", "normalize",
];

fn quick_config(sample_rate: f64) -> lovelace::RenderConfig {
    lovelace::RenderConfig { sample_rate, duration_seconds: 1.0, channels: 2, rng_seed: Some(3) }
}

fn one_synth_song(chain: &str) -> String {
    format!(
        "synth S = {chain}\npattern p {{ C4:4 }}\ntrack t {{ S plays p }}\nsection m {{ t }}\nsong s {{ section m {{ t }} }}\nplay(s)"
    )
}

/// Every built-in function that works as a stage of a synth chain, called
/// with its smallest number of arguments, each 0.5. Each entry is the call
/// and whether it also works before the `adsr` stage, once per note.
fn every_processor_call() -> Vec<(String, bool)> {
    let vm = lovelace::VM::new().with_audio(lovelace::AudioConfig::default());
    let mut calls = Vec::new();
    for (name, min_arity) in vm.native_signatures() {
        if NOT_PROCESSORS.contains(&name.as_str()) {
            continue;
        }
        let call = format!("{name}({})", vec!["0.5"; min_arity].join(", "));
        let builds = |chain: String| lovelace::prepare_audio_engine(&one_synth_song(&chain), &quick_config(44100.0)).is_ok();
        if builds(format!("saw(@pitch) -> adsr(0.01, 0.1, 0.7, 0.1) -> {call}")) {
            let per_note = builds(format!("saw(@pitch) -> {call} -> adsr(0.01, 0.1, 0.7, 0.1)"));
            calls.push((call, per_note));
        }
    }
    calls
}

#[test]
fn the_sweep_finds_the_effects_and_filters_of_the_language() {
    let calls = every_processor_call();
    let names: Vec<&str> = calls.iter().map(|(call, _)| call.split('(').next().unwrap()).collect();
    for expected in ["lpf", "hpf", "bpf", "ladder", "comb", "phaser", "flanger", "chorus", "reverb", "delay", "compress", "limit", "eq", "drive", "bitcrush", "width", "mono_below", "multiband", "clip"] {
        assert!(names.contains(&expected), "the sweep must find `{expected}`, it found {names:?}");
    }
}

/// A song with one track per processor call. Each call runs per note where
/// it can and once more on the track after the `adsr`.
fn every_processor_song(calls: &[(String, bool)]) -> String {
    let mut source = String::new();
    let mut section = Vec::new();
    for (i, (call, per_note)) in calls.iter().enumerate() {
        let before = if *per_note { format!(" -> {call}") } else { String::new() };
        source.push_str(&format!("synth s{i} = saw(@pitch){before} -> adsr(0.01, 0.05, 0.7, 0.05) -> {call}\n"));
        source.push_str(&format!("track t{i} {{ s{i} plays p }}\n"));
        section.push(format!("t{i}:1bars"));
    }
    format!(
        "pattern p {{ C4:8 >> E4:8 >> G4:8 >> C5:8 }}\n{source}section main {{ {} }}\nsong s {{ ctx tempo = 120; structure {{ main }} }}\nplay(s)\n",
        section.join(" + ")
    )
}

#[test]
fn every_effect_and_filter_runs_without_allocating() {
    let calls = every_processor_call();
    let source = every_processor_song(&calls);
    for sample_rate in [44100.0, 48000.0] {
        let mut engine = lovelace::prepare_audio_engine(&source, &quick_config(sample_rate)).expect("the song must build");
        let mut block = vec![0.0f32; 2 * engine.config.block_size];
        let blocks = (1.0 * sample_rate / engine.config.block_size as f64) as usize;
        let ((), allocations, frees) = count(|| {
            for _ in 0..blocks {
                engine.process(&mut block);
            }
        });
        assert_eq!(
            (allocations, frees),
            (0, 0),
            "at {sample_rate} Hz, {} effect tracks allocated {allocations} times and freed {frees} times",
            calls.len()
        );
    }
}

#[test]
fn stages_with_several_inputs_run_without_allocating() {
    let synths = [
        "mix(saw(@pitch), sine(@pitch * 2)) -> adsr(0.01, 0.05, 0.7, 0.05)",
        "band_merge(saw(@pitch), sine(@pitch), triangle(@pitch)) -> adsr(0.01, 0.05, 0.7, 0.05)",
        "{ let b = band_split(saw(@pitch), 300, 3000)\n band_merge(b[0], b[1], b[2]) } -> adsr(0.01, 0.05, 0.7, 0.05)",
        "saw(@pitch) -> lpf_mod(600, mix(sine(3hz), sine(5hz)), 400, 0.3) -> adsr(0.01, 0.05, 0.7, 0.05)",
        "saw(@pitch) -> adsr(0.01, 0.05, 0.7, 0.05) -> lpf_mod(600, mix(sine(3hz), sine(5hz) -> amp(0.5)), 400, 0.3)",
        "fm(sine(@pitch), mix(sine(@pitch * 2), sine(@pitch * 3)) -> amp(0.5), 200) -> adsr(0.01, 0.05, 0.7, 0.05)",
        "wavetable_mod(@pitch, mix(sine(2hz), sine(3hz)), 0.5) -> adsr(0.01, 0.05, 0.7, 0.05)",
        "mix(sine(@pitch), supersaw(@pitch, 7, 25, 0.8)) -> adsr(0.01, 0.05, 0.7, 0.05)",
        "{ let s = saw(@pitch)\n s + s - sine(@pitch * 2) * @velocity + noise() * -12db } -> lpf(2000) -> adsr(0.01, 0.05, 0.7, 0.05)",
        "{ let s = saw(@pitch)\n let a = mix(s -> amp(0.5), s -> amp(0.5))\n mix(a -> amp(0.5), a -> lpf(800)) } -> adsr(0.01, 0.05, 0.7, 0.05)",
        "{ let f = saw(@pitch) -> adsr(0.01, 0.05, 0.7, 0.05) -> delay(0.1, 0.4, 0.5)\n mix(f -> amp(0.5), f -> lpf(900)) }",
        "supersaw(@pitch, 7, 25, 0.8) -> adsr(0.01, 0.05, 0.7, 0.05) -> side(hpf(300, slope: 24) -> compress(-20, 2)) -> mid(limit(-6db))",
        "saw(@pitch) -> adsr(0.01, 0.05, 0.7, 0.05) -> mid(lpf(900) -> mix(sine(1hz) -> amp(0), sine(2hz) -> amp(0)))",
        "saw(@pitch) -> adsr(0.01, 0.05, 0.7, 0.05) -> compress(-20, 2, detector: \"rms\", detector_hpf: 100, mix: 0.5, auto_makeup: true) -> multiband([200, 2000]) -> clip(-3, 0.5) -> lpf(2000, slope: 48)",
    ];
    let mut source = String::new();
    let mut section = Vec::new();
    for (i, synth) in synths.iter().enumerate() {
        source.push_str(&format!("synth s{i} = {synth}\ntrack t{i} {{ s{i} plays p }}\n"));
        section.push(format!("t{i}:1bars"));
    }
    let source = format!(
        "pattern p {{ [C4 E4 G4]:8 >> [D4 F4 A4]:8 >> C5:8 >> G4:8 }}\n{source}section main {{ {} }}\nsong s {{ ctx tempo = 120; structure {{ main }} }}\nplay(s)\n",
        section.join(" + ")
    );
    let mut engine = lovelace::prepare_audio_engine(&source, &quick_config(44100.0)).expect("the song must build");
    let mut block = vec![0.0f32; 2 * engine.config.block_size];
    let blocks = (1.0 * 44100.0 / engine.config.block_size as f64) as usize;
    let ((), allocations, frees) = count(|| {
        for _ in 0..blocks {
            engine.process(&mut block);
        }
    });
    assert_eq!((allocations, frees), (0, 0), "the tracks allocated {allocations} times and freed {frees} times");
}

// ── Crowded blocks, note expressions and parameter events ───────────────────

fn sine_engine() -> (lovelace::AudioEngine, u32) {
    use lovelace::audio::SynthVoicePool;
    use lovelace::Processor;
    let mut engine = lovelace::AudioEngine::new(lovelace::AudioConfig {
        sample_rate: 44100.0,
        block_size: 256,
        channels: 2,
        max_voices: 16,
    });
    let track = engine.register_track(vec![]);
    let template: Vec<Box<dyn Processor>> = vec![Box::new(lovelace::stdlib::Sine::new(440.0))];
    engine.set_track_synth_voices(track, SynthVoicePool::new(&template, 2, 256, 44100.0).unwrap());
    (engine, track)
}

#[test]
fn a_block_with_thousands_of_events_allocates_nothing() {
    use lovelace::audio::scheduler::{MusicalEvent, ScheduledEvent};
    use lovelace::audio::voice::Waveform;
    let (mut engine, track) = sine_engine();
    for i in 0..1500u64 {
        let _ = engine.schedule_note_full(60 + (i % 12) as u8, 0.5, 256 + i % 200, 100, Waveform::Sine, None, Some(track), None, None);
    }
    for _ in 0..1500 {
        engine.schedule_event(ScheduledEvent { time_samples: 600, event: MusicalEvent::SectionStart { id: 1 } });
    }
    let mut block = vec![0.0f32; 512];
    let ((), allocations, frees) = count(|| {
        for _ in 0..5 {
            engine.process(&mut block);
        }
    });
    assert_eq!((allocations, frees), (0, 0), "crowded blocks allocated {allocations} times and freed {frees} times");
}

#[test]
fn notes_with_expression_points_and_parameter_events_free_nothing() {
    use lovelace::audio::graph::GainNode;
    use lovelace::audio::scheduler::{MusicalEvent, NoteExpression, NoteExpressionPoint, NoteExpressionRange, ScheduledEvent};
    use lovelace::audio::voice::Waveform;
    let (mut engine, track) = sine_engine();
    let gain = engine.graph.add_node(Box::new(GainNode::new(1.0)));
    for n in 0..8u64 {
        let points = vec![
            NoteExpressionPoint { position: 0.0, value: 0.0 },
            NoteExpressionPoint { position: 1.0, value: 1.0 },
        ];
        let expression = NoteExpression {
            bend: Some(NoteExpressionRange::default().with_points(points)),
            ..Default::default()
        };
        // Two voices play eight notes, so every note after the second reuses
        // a voice and replaces its expression.
        engine.schedule_note_expressive(69, 1.0, n * 300, 200, Waveform::Sine, Some((0.0, 0.0, 1.0, 0.0)), Some(track), None, None, expression);
        engine.schedule_event(ScheduledEvent {
            time_samples: n * 300 + 50,
            event: MusicalEvent::ParamChange { node_id: gain.0, param: "gain".into(), value: 0.5 },
        });
    }
    let mut block = vec![0.0f32; 512];
    let ((), allocations, frees) = count(|| {
        for _ in 0..13 {
            engine.process(&mut block);
        }
    });
    assert_eq!((allocations, frees), (0, 0), "expressions and parameter events allocated {allocations} times and freed {frees} times");
}

fn expression_with_points() -> lovelace::audio::scheduler::NoteExpression {
    use lovelace::audio::scheduler::{NoteExpression, NoteExpressionPoint, NoteExpressionRange};
    let points = vec![
        NoteExpressionPoint { position: 0.0, value: 0.0 },
        NoteExpressionPoint { position: 1.0, value: 1.0 },
    ];
    NoteExpression { bend: Some(NoteExpressionRange::default().with_points(points)), ..Default::default() }
}

/// An engine with one track whose pool has `voices` sine voices.
fn sine_engine_with(voices: usize) -> (lovelace::AudioEngine, u32) {
    use lovelace::audio::SynthVoicePool;
    use lovelace::Processor;
    let mut engine = lovelace::AudioEngine::new(lovelace::AudioConfig {
        sample_rate: 44100.0,
        block_size: 256,
        channels: 2,
        max_voices: 64,
    });
    let track = engine.register_track(vec![]);
    let template: Vec<Box<dyn Processor>> = vec![Box::new(lovelace::stdlib::Sine::new(440.0))];
    engine.set_track_synth_voices(track, SynthVoicePool::new(&template, voices, 256, 44100.0).unwrap());
    (engine, track)
}

#[test]
fn scheduled_notes_and_a_live_note_in_one_block_allocate_nothing() {
    use lovelace::audio::voice::Waveform;
    let (mut engine, track) = sine_engine_with(8);
    for _ in 0..32 {
        let _ = engine.schedule_note_full(69, 0.5, 16, 32, Waveform::Sine, None, Some(track), None, None);
    }
    let template = engine.note_template_for_track(Some(track)).expect("a template");
    let _live = engine.note_on_now(72, 0.8, 0.0, template);
    let mut block = vec![0.0f32; 512];
    let ((), allocations, frees) = count(|| engine.process(&mut block));
    assert_eq!((allocations, frees), (0, 0), "the block allocated {allocations} times and freed {frees} times");
}

#[test]
fn stealing_drum_voices_allocates_nothing() {
    use lovelace::audio::scheduler::{MusicalEvent, NoteExpression, ScheduledEvent};
    use lovelace::audio::voice::{VoiceId, Waveform};
    use lovelace::audio::DrumModel;
    let mut engine = lovelace::AudioEngine::new(lovelace::AudioConfig {
        sample_rate: 44100.0,
        block_size: 256,
        channels: 2,
        max_voices: 64,
    });
    let tracks = [engine.register_track(vec![]), engine.register_track(vec![])];
    let hit = |engine: &mut lovelace::AudioEngine, track: u32, at: u64| {
        engine.schedule_event(ScheduledEvent {
            time_samples: at,
            event: MusicalEvent::NoteOn {
                pitch: 36,
                velocity: 1.0,
                voice: VoiceId::new(),
                waveform: Waveform::Sine,
                adsr: None,
                track_id: Some(track),
                pitch_env: None,
                drum: Some(DrumModel::kick(0.5)),
                pan: None,
                expression: NoteExpression::default(),
            },
        });
    };
    // 64 hits fill every voice. Later hits on both tracks steal them, some
    // voices twice in one block.
    for i in 0..64u64 {
        hit(&mut engine, tracks[(i % 2) as usize], i);
    }
    for i in 0..40u64 {
        hit(&mut engine, tracks[(i % 2) as usize], 256 + 128 + i);
        hit(&mut engine, tracks[(i % 2) as usize], 256 + 200 + i);
    }
    let mut block = vec![0.0f32; 512];
    let ((), allocations, frees) = count(|| {
        for _ in 0..3 {
            engine.process(&mut block);
        }
    });
    assert_eq!((allocations, frees), (0, 0), "stealing allocated {allocations} times and freed {frees} times");
}

#[test]
fn clearing_the_timeline_leaves_nothing_for_the_audio_thread_to_free() {
    use lovelace::audio::voice::Waveform;
    let (mut engine, track) = sine_engine_with(1);
    let envelope = Some((0.0, 0.0, 1.0, 0.0));
    engine.schedule_note_expressive(69, 1.0, 0, 100, Waveform::Sine, envelope, Some(track), None, None, expression_with_points());
    let mut block = vec![0.0f32; 512];
    engine.process(&mut block);
    engine.clear_timeline();
    let now = engine.time_samples;
    engine.schedule_note_expressive(70, 1.0, now + 10, 100, Waveform::Sine, envelope, Some(track), None, None, expression_with_points());
    let ((), allocations, frees) = count(|| {
        for _ in 0..2 {
            engine.process(&mut block);
        }
    });
    assert_eq!((allocations, frees), (0, 0), "reusing the voice allocated {allocations} times and freed {frees} times");
}

#[test]
fn finished_notes_hand_their_expressions_back_to_be_freed() {
    use lovelace::audio::voice::Waveform;
    let (mut engine, track) = sine_engine_with(1);
    let envelope = Some((0.0, 0.0, 1.0, 0.0));
    let mut points = Vec::new();
    let mut block = vec![0.0f32; 512];
    for n in 0..200 {
        let expression = expression_with_points();
        points.push(expression.bend.as_ref().unwrap().points.clone());
        let now = engine.time_samples;
        engine.schedule_note_expressive(60 + (n % 12) as u8, 1.0, now, 100, Waveform::Sine, envelope, Some(track), None, None, expression);
        engine.process(&mut block);
        engine.collect_retired();
    }
    // The last note's expression is still in the voice. Every earlier one
    // must have been handed back and freed, so only this test holds it.
    let held = points[..points.len() - 1].iter().filter(|p| std::sync::Arc::strong_count(p) > 1).count();
    assert_eq!(held, 0, "{held} finished notes still have their expression points held by the engine");
}

#[test]
fn the_room_for_events_follows_what_is_pending() {
    use lovelace::audio::scheduler::{MusicalEvent, ScheduledEvent};
    let (mut engine, _) = sine_engine_with(1);
    let mut block = vec![0.0f32; 512];
    for _ in 0..2000 {
        engine.schedule_event(ScheduledEvent { time_samples: 0, event: MusicalEvent::SectionStart { id: 1 } });
        engine.process(&mut block);
    }
    let most = engine.scheduler().most_events_per_block();
    assert!(most <= 2, "one pending event at a time must not count as {most} events per block");
}

#[test]
fn clearing_a_timeline_with_pending_expressive_notes_frees_nothing_there() {
    use lovelace::audio::voice::Waveform;
    let (mut engine, track) = sine_engine_with(4);
    for n in 0..10u64 {
        engine.schedule_note_expressive(69, 1.0, 10_000 + n * 300, 200, Waveform::Sine, None, Some(track), None, None, expression_with_points());
    }
    let ((), _, frees) = count(|| engine.clear_timeline());
    assert_eq!(frees, 0, "clearing the timeline freed {frees} times on the calling thread, which may be the audio thread");
    assert!(engine.collect_retired() >= 10, "the dropped notes' expressions must be handed back for freeing");
}

// ── Audio clips, stopping, and what an engine frees when it is dropped ─────

/// A song with a half-second stereo clip that runs through two inserts.
fn clip_song() -> String {
    format!(
        "sample v = file(\"{}\") |> lpf(800) |> delay(0.2, 0.3, 0.5)\n\
         song s {{ section m {{ v at beat(0) }} }}\n\
         play(s)\n",
        sample_file().display()
    )
}

#[test]
fn clearing_or_stopping_audio_clips_mid_play_frees_nothing_on_the_calling_thread() {
    for clear in [true, false] {
        let config = lovelace::RenderConfig { sample_rate: 44100.0, duration_seconds: 2.0, channels: 2, rng_seed: Some(3) };
        let mut engine = lovelace::prepare_audio_engine(&clip_song(), &config).expect("the song must build");
        assert!(engine.prepared_oneshot_count() > 0, "the song must have a clip");
        let mut block = vec![0.0f32; 512];
        for _ in 0..4 {
            engine.process(&mut block);
        }
        let ((), allocations, frees) = count(|| {
            if clear {
                engine.clear_timeline();
            } else {
                engine.stop_all_now();
            }
            for _ in 0..4 {
                engine.process(&mut block);
            }
        });
        let what = if clear { "clearing the timeline" } else { "stopping" };
        assert_eq!((allocations, frees), (0, 0), "{what} mid-clip allocated {allocations} times and freed {frees} times");
        if clear {
            assert!(engine.collect_retired() >= 1, "the cleared clip must be handed back for freeing");
        }
    }
}

#[test]
fn clearing_a_clip_that_was_never_prepared_frees_nothing_there() {
    let mut engine = lovelace::AudioEngine::new(lovelace::AudioConfig::default());
    let data = std::sync::Arc::new(lovelace::audio::SampleData {
        buffer: vec![0.1; 44100],
        channels: 1,
        sample_rate: 44100,
        length_samples: 44100,
    });
    let inserts: Vec<Box<dyn lovelace::Processor>> = vec![Box::new(lovelace::stdlib::Delay::new(0.2, 0.3, 0.5))];
    engine.schedule_oneshot_with_strip(std::sync::Arc::clone(&data), 0.0, 1.0, 0.0, inserts);
    let ((), _, frees) = count(|| engine.clear_timeline());
    assert_eq!(frees, 0, "clearing an unprepared clip freed {frees} times on the calling thread");
    assert_eq!(engine.collect_retired(), 1);
    assert_eq!(std::sync::Arc::strong_count(&data), 1, "collecting must free the clip");
}

#[test]
fn dropping_an_engine_frees_what_nobody_collected() {
    use lovelace::audio::voice::Waveform;
    let (mut engine, track) = sine_engine_with(1);
    let envelope = Some((0.0, 0.0, 1.0, 0.0));
    let mut points = Vec::new();
    let mut block = vec![0.0f32; 512];
    // More notes than the ring starts with, and nobody collects.
    for n in 0..5000 {
        let expression = expression_with_points();
        points.push(expression.bend.as_ref().unwrap().points.clone());
        let now = engine.time_samples;
        engine.schedule_note_expressive(60 + (n % 12) as u8, 1.0, now, 100, Waveform::Sine, envelope, Some(track), None, None, expression);
        engine.process(&mut block);
    }
    drop(engine);
    let held = points.iter().filter(|p| std::sync::Arc::strong_count(p) > 1).count();
    assert_eq!(held, 0, "{held} expressions are still alive after the engine was dropped");
}

#[test]
fn a_replaced_voice_pool_does_not_keep_its_engine_alive() {
    use lovelace::audio::voice::Waveform;
    use lovelace::audio::{SynthVoicePool, VoicePoolNode};
    use lovelace::Processor;
    let (mut engine, track) = sine_engine_with(1);
    let envelope = Some((0.0, 0.0, 1.0, 0.0));
    let expression = expression_with_points();
    let points = expression.bend.as_ref().unwrap().points.clone();
    engine.schedule_note_expressive(69, 1.0, 0, 100, Waveform::Sine, envelope, Some(track), None, None, expression);
    let mut block = vec![0.0f32; 512];
    engine.process(&mut block);
    // The pool that holds the expression is replaced and handed back.
    let node = engine.tracks[0].voice_node.expect("a voice pool");
    let template: Vec<Box<dyn Processor>> = vec![Box::new(lovelace::stdlib::Sine::new(440.0))];
    let fresh = SynthVoicePool::new(&template, 1, 256, 44100.0).unwrap();
    engine.graph.queue_replacement(node, Box::new(VoicePoolNode::new(fresh)));
    engine.process(&mut block);
    drop(engine);
    assert_eq!(std::sync::Arc::strong_count(&points), 1, "dropping the engine must free the replaced pool and its expression");
}

#[test]
fn expressions_a_full_set_aside_buffer_cannot_take_are_counted_as_lost() {
    use lovelace::audio::voice::VoiceId;
    let (mut engine, _) = sine_engine_with(1);
    let node = engine.tracks[0].voice_node.expect("a voice pool");
    // 300 live notes between two blocks, straight on the pool: more than its
    // set-aside buffer holds.
    for _ in 0..300 {
        let processor = &mut engine.graph.get_node_mut(node).unwrap().processor;
        processor.start_note(VoiceId::new(), 69, 1.0, 0.0, None, expression_with_points());
    }
    let mut block = vec![0.0f32; 512];
    engine.process(&mut block);
    let collected = engine.collect_retired();
    let lost = engine.retire_collector().lost();
    assert!(lost > 0, "the expressions kept forever must be counted, lost is {lost}");
    // Every replaced expression is either handed back or counted. A pool of
    // one voice keeps two more for notes it cut while they fall silent, and
    // the last three notes are still in those voices.
    assert_eq!(collected + lost, 297, "{collected} handed back and {lost} counted lost, of 297 replaced");
}
