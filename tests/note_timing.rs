//! When notes start and stop inside a block, and when a song's render ends.

use lovelace::audio::scheduler::{MusicalEvent, NoteExpression, ScheduledEvent};
use lovelace::audio::voice::{VoiceId, Waveform};
use lovelace::audio::{DrumModel, SynthVoicePool};
use lovelace::stdlib::Sine;
use lovelace::{AudioConfig, AudioEngine, Processor, RenderConfig};

const BLOCK: usize = 256;

fn engine() -> AudioEngine {
    AudioEngine::new(AudioConfig { sample_rate: 44100.0, block_size: BLOCK, channels: 2, max_voices: 16 })
}

/// A track that plays a sine voice pool.
fn sine_track(engine: &mut AudioEngine) -> u32 {
    let track = engine.register_track(vec![]);
    let template: Vec<Box<dyn Processor>> = vec![Box::new(Sine::new(440.0))];
    let pool = SynthVoicePool::new(&template, 8, BLOCK, 44100.0).unwrap();
    engine.set_track_synth_voices(track, pool);
    track
}

fn note_on(engine: &mut AudioEngine, track: u32, at: u64, drum: Option<DrumModel>) -> VoiceId {
    let voice = VoiceId::new();
    engine.schedule_event(ScheduledEvent {
        time_samples: at,
        event: MusicalEvent::NoteOn {
            pitch: 69,
            velocity: 1.0,
            voice,
            waveform: Waveform::Sine,
            adsr: Some((0.0, 0.01, 1.0, 0.002)),
            track_id: Some(track),
            pitch_env: None,
            drum,
            pan: None,
            expression: NoteExpression::default(),
        },
    });
    voice
}

fn note_off(engine: &mut AudioEngine, track: u32, voice: VoiceId, at: u64) {
    engine.schedule_event(ScheduledEvent {
        time_samples: at,
        event: MusicalEvent::NoteOff { voice, pitch: 69, track_id: Some(track) },
    });
}

/// The left channel of `blocks` processed blocks.
fn run(engine: &mut AudioEngine, blocks: usize) -> Vec<f32> {
    let mut out = Vec::new();
    let mut block = vec![0.0f32; 2 * BLOCK];
    for _ in 0..blocks {
        engine.process(&mut block);
        out.extend(block.iter().step_by(2));
    }
    out
}

fn first_sound(samples: &[f32]) -> Option<usize> {
    samples.iter().position(|v| v.abs() > 1e-7)
}

fn last_sound(samples: &[f32]) -> Option<usize> {
    samples.iter().rposition(|v| v.abs() > 1e-7)
}

// ── Synth notes start and stop at their own sample ──────────────────────────

#[test]
fn a_synth_note_starts_at_its_sample_inside_the_block() {
    for at in [1u64, 128, 255, 300] {
        let mut engine = engine();
        let track = sine_track(&mut engine);
        note_on(&mut engine, track, at, None);
        let samples = run(&mut engine, 3);
        let first = first_sound(&samples).expect("the note must sound");
        assert!(
            first >= at as usize && first <= at as usize + 1,
            "a note scheduled at sample {at} must start there, it started at {first}"
        );
    }
}

#[test]
fn a_synth_note_that_starts_and_stops_inside_one_block_sounds_for_its_length() {
    let mut engine = engine();
    let track = sine_track(&mut engine);
    let voice = note_on(&mut engine, track, 128, None);
    note_off(&mut engine, track, voice, 200);
    let samples = run(&mut engine, 2);
    let first = first_sound(&samples).expect("the short note must sound");
    let last = last_sound(&samples).unwrap();
    assert!(first >= 128 && first <= 129, "the note must start at sample 128, it started at {first}");
    // The release lasts 0.002 s, 88 samples.
    assert!(
        last >= 200 && last <= 200 + 100,
        "the note must end its release about 88 samples after sample 200, it ended at {last}"
    );
}

#[test]
fn a_synth_note_off_releases_at_its_sample() {
    let mut engine = engine();
    let track = sine_track(&mut engine);
    let voice = note_on(&mut engine, track, 0, None);
    note_off(&mut engine, track, voice, 3 * BLOCK as u64 + 200);
    let samples = run(&mut engine, 6);
    let last = last_sound(&samples).unwrap();
    let off = 3 * BLOCK + 200;
    assert!(last >= off && last <= off + 100, "the release must start at sample {off}, the sound ended at {last}");
}

// ── A later hat cuts an earlier one at its own sample ───────────────────────

/// The left channel of two blocks with hats at `hits` on one track.
fn hats(hits: &[u64]) -> Vec<f32> {
    let mut engine = engine();
    let track = engine.register_track(vec![]);
    for &at in hits {
        note_on(&mut engine, track, at, Some(DrumModel::hat(0.5)));
    }
    run(&mut engine, 2)
}

fn largest_difference(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| (x - y).abs()).fold(0.0, f32::max)
}

#[test]
fn a_hat_choked_later_in_the_same_block_plays_until_then_and_then_stops() {
    let first = hats(&[16]);
    let second = hats(&[200]);
    let both = hats(&[16, 200]);
    assert_eq!(first_sound(&both).map(|i| i >= 16 && i <= 17), Some(true), "the first hat must start at 16");
    assert!(
        largest_difference(&both[..200], &first[..200]) < 1e-6,
        "before the second hit the first hat must play as it does alone"
    );
    // The choke fades the first hat within a few milliseconds, and its voice
    // ends. The open hat alone would ring on.
    let voices_after = |hits: &[u64]| {
        let mut engine = engine();
        let track = engine.register_track(vec![]);
        for &at in hits {
            note_on(&mut engine, track, at, Some(DrumModel::hat(0.5)));
        }
        run(&mut engine, 4);
        engine.voices.active_count()
    };
    assert_eq!(voices_after(&[16]), 1, "an open hat alone must still ring after four blocks");
    assert_eq!(voices_after(&[16, 200]), 1, "the second hat must have choked the first, so one voice is left");
    assert!(second.iter().any(|v| v.abs() > 0.01), "the second hat must sound");
}

#[test]
fn a_third_hat_does_not_move_the_choke_of_the_first() {
    let two = hats(&[16, 100]);
    let three = hats(&[16, 100, 200]);
    let difference = largest_difference(&two[..200], &three[..200]);
    assert!(difference < 1e-6, "before the third hit the two renders must be the same, difference {difference}");
}

// ── Notes inside one block, many events, stolen voices, repeated notes ──────

fn engine_with_voices(max_voices: usize) -> AudioEngine {
    AudioEngine::new(AudioConfig { sample_rate: 44100.0, block_size: BLOCK, channels: 2, max_voices })
}

/// A note at `pitch` with no attack and no release.
fn sharp_note_on(engine: &mut AudioEngine, track: u32, at: u64, pitch: u8, drum: Option<DrumModel>) -> VoiceId {
    let voice = VoiceId::new();
    engine.schedule_event(ScheduledEvent {
        time_samples: at,
        event: MusicalEvent::NoteOn {
            pitch,
            velocity: 1.0,
            voice,
            waveform: Waveform::Sine,
            adsr: Some((0.0, 0.0, 1.0, 0.0)),
            track_id: Some(track),
            pitch_env: None,
            drum,
            pan: None,
            expression: NoteExpression::default(),
        },
    });
    voice
}

fn sharp_note_off(engine: &mut AudioEngine, track: u32, at: u64, pitch: u8, voice: VoiceId) {
    engine.schedule_event(ScheduledEvent {
        time_samples: at,
        event: MusicalEvent::NoteOff { voice, pitch, track_id: Some(track) },
    });
}

#[test]
fn a_note_that_ends_inside_its_first_block_reaches_the_master() {
    let mut engine = engine();
    let track = sine_track(&mut engine);
    let voice = sharp_note_on(&mut engine, track, 16, 69, None);
    sharp_note_off(&mut engine, track, 40, 69, voice);
    let samples = run(&mut engine, 2);
    let first = first_sound(&samples).expect("the short note must sound");
    let last = last_sound(&samples).unwrap();
    assert!(first >= 16 && first <= 17, "the note must start at 16, it started at {first}");
    assert!(last >= 38 && last <= 41, "the note must end at 40 with no release, it ended at {last}");
}

#[test]
fn every_event_of_a_crowded_block_keeps_its_sample() {
    let mut engine = engine();
    let track = sine_track(&mut engine);
    for _ in 0..300 {
        sharp_note_off(&mut engine, track, 0, 60, VoiceId::new());
    }
    sharp_note_on(&mut engine, track, 200, 69, None);
    let samples = run(&mut engine, 1);
    let first = first_sound(&samples).expect("the note must sound");
    assert!(first >= 200 && first <= 201, "the note at 200 must start there behind 300 other events, it started at {first}");
}

#[test]
fn a_drum_hit_that_takes_the_only_voice_keeps_the_earlier_hit_before_it() {
    let mut engine = engine_with_voices(1);
    let track = engine.register_track(vec![]);
    sharp_note_on(&mut engine, track, 16, 36, Some(DrumModel::kick(0.5)));
    sharp_note_on(&mut engine, track, 200, 36, Some(DrumModel::kick(0.5)));
    let samples = run(&mut engine, 1);
    let before = samples[..200].iter().fold(0.0f32, |p, v| p.max(v.abs()));
    assert_eq!(first_sound(&samples).map(|i| i >= 16 && i <= 17), Some(true), "the first kick must start at 16");
    assert!(before > 0.01, "the first kick must sound until the second takes its voice, peak {before}");
}

#[test]
fn a_note_off_releases_only_its_own_note_when_the_pitch_repeats() {
    // Two notes of one pitch overlap: the second starts before the first
    // ends. The first note's end must not stop the second.
    let mut engine = engine();
    let track = sine_track(&mut engine);
    let first = sharp_note_on(&mut engine, track, 0, 69, None);
    let second = sharp_note_on(&mut engine, track, 100, 69, None);
    sharp_note_off(&mut engine, track, 200, 69, first);
    sharp_note_off(&mut engine, track, 900, 69, second);
    let samples = run(&mut engine, 4);
    let held = samples[300..800].iter().fold(0.0f32, |p, v| p.max(v.abs()));
    let last = last_sound(&samples).unwrap();
    assert!(held > 0.05, "the second note must keep sounding after the first note ends, peak {held}");
    assert!(last >= 898 && last <= 901, "the second note must end at its own note-off at 900, it ended at {last}");
}

#[test]
fn a_repeated_note_on_a_track_without_a_voice_pool_releases_only_its_own_note() {
    let mut engine = engine();
    let track = engine.register_track(vec![]);
    let first = sharp_note_on(&mut engine, track, 0, 69, None);
    let second = sharp_note_on(&mut engine, track, 100, 69, None);
    sharp_note_off(&mut engine, track, 200, 69, first);
    sharp_note_off(&mut engine, track, 900, 69, second);
    let samples = run(&mut engine, 4);
    let held = samples[300..800].iter().fold(0.0f32, |p, v| p.max(v.abs()));
    assert!(held > 0.05, "the second note must keep sounding after the first note ends, peak {held}");
}

#[test]
fn a_repeated_note_in_a_song_keeps_sounding_until_its_own_end() {
    // The first C4 lasts a second. The second C4 starts half a second in and
    // also lasts a second, so it ends at 1.5 s.
    let mut engine = lovelace::prepare_audio_engine(
        "synth S = sine(@pitch) -> adsr(0.001, 0.01, 1, 0.01)\n\
         pattern p { C4:4 }\n\
         track t { S plays p }\n\
         section m { t }\n\
         song s { section m { t } }\n\
         play(s)",
        &RenderConfig { sample_rate: 44100.0, duration_seconds: 2.0, channels: 2, rng_seed: Some(1) },
    )
    .expect("prepare");
    engine.clear_timeline();
    let track = engine.tracks.iter().find(|t| t.voice_node.is_some()).expect("a synth track").track_id;
    let _ = engine.schedule_note_full(60, 1.0, 0, 44100, Waveform::Sine, None, Some(track), None, None);
    let _ = engine.schedule_note_full(60, 1.0, 22050, 44100, Waveform::Sine, None, Some(track), None, None);
    let samples = run(&mut engine, 70000 / BLOCK + 1);
    let held = samples[46000..64000].iter().fold(0.0f32, |p, v| p.max(v.abs()));
    assert!(held > 0.05, "the second C4 must still sound after the first C4 ends, peak {held}");
}

// ── Named modulation is read at the frame where it is heard ─────────────────

#[test]
fn a_voice_that_starts_inside_a_block_reads_modulation_at_its_own_frames() {
    use lovelace::audio::graph::{Constant, GainNode};
    use lovelace::audio::modulation::{ModulatedProcessor, Ramp, RampDuration};
    let render = |at: u64| {
        let mut engine = engine();
        let track = engine.register_track(vec![]);
        engine.register_mod_source("r", Box::new(Ramp::new(0.0, 1.0, RampDuration::Seconds(256.0 / 44100.0))));
        let template: Vec<Box<dyn Processor>> = vec![
            Box::new(Constant::new(1.0)),
            Box::new(ModulatedProcessor::new(Box::new(GainNode::new(1.0))).with_mod("gain", 0.0, "r", 1.0)),
        ];
        engine.set_track_synth_voices(track, SynthVoicePool::new(&template, 8, BLOCK, 44100.0).unwrap());
        sharp_note_on(&mut engine, track, at, 69, None);
        run(&mut engine, 3)
    };
    let early = render(0);
    let late = render(128);
    // The modulation moves in steps of 16 frames, so compare whole steps.
    for i in (144..3 * BLOCK).step_by(16) {
        assert!(
            (early[i] - late[i]).abs() < 1e-5,
            "at frame {i} a voice that started at 128 must hear the same modulation as one that started at 0: {} against {}",
            late[i],
            early[i]
        );
    }
    assert!(late[400].abs() > 0.01, "the late voice must still sound in the next blocks");
}

// ── A render ends after the last sound, including echoes still on their way ──

#[test]
fn a_full_render_keeps_a_quiet_echo_that_is_made_loud_after_the_delay() {
    let source = "synth S = sine(@pitch) -> amp(0.0005) -> adsr(0.001, 0.01, 1, 0.01) -> delay(1.5, 0, 1) -> amp(10)\n\
                  pattern p { C4:1/40 }\n\
                  track t { S plays p }\n\
                  section m { t }\n\
                  song s { section m { t } }\n\
                  play(s)";
    let config = RenderConfig { sample_rate: 44100.0, duration_seconds: 0.0, channels: 2, rng_seed: Some(1) };
    let samples = lovelace::render_to_samples(source, &config).expect("render");
    let seconds = samples.len() as f64 / 2.0 / 44100.0;
    assert!(seconds > 1.55, "the render must reach the echo at 1.5 s, it is {seconds:.2} s long");
    let echo = samples[(1.5 * 44100.0) as usize * 2..(1.56 * 44100.0) as usize * 2]
        .iter()
        .fold(0.0f32, |p, v| p.max(v.abs()));
    assert!(echo > 5e-4, "the echo at 1.5 s must be in the render, peak {echo}");
    assert_full_render_is_continuous(source);
}

/// The full render of `source` must be the start of a longer capped render,
/// frame for frame: its tail continues the song with no frame dropped.
fn assert_full_render_is_continuous(source: &str) {
    let full_config = RenderConfig { sample_rate: 44100.0, duration_seconds: 0.0, channels: 2, rng_seed: Some(1) };
    let full = lovelace::render_to_samples(source, &full_config).expect("render");
    let capped_config = RenderConfig {
        sample_rate: 44100.0,
        duration_seconds: full.len() as f64 / 2.0 / 44100.0 + 0.5,
        channels: 2,
        rng_seed: Some(1),
    };
    let capped = lovelace::render_to_samples_capped(source, &capped_config).expect("render");
    let first_echo = |x: &[f32]| x.chunks(2).skip(44100).position(|f| f[0].abs() > 1e-5).map(|i| i + 44100);
    assert_eq!(first_echo(&full), first_echo(&capped), "the echo must start at the same frame in the full render");
    let mismatch = full.iter().zip(&capped).position(|(a, b)| a != b);
    assert_eq!(mismatch.map(|i| i / 2), None, "the full render must match the capped render frame for frame");
}

#[test]
fn a_full_render_continues_through_the_song_end_without_a_seam() {
    assert_full_render_is_continuous(ECHO_SONG_TEXT);
}

const ECHO_SONG_TEXT: &str = "synth S = sine(@pitch) -> adsr(0.001, 0.01, 1, 0.01) -> delay(1.5, 0, 1)\n\
                              pattern p { C4:1/40 }\n\
                              track t { S plays p }\n\
                              section m { t }\n\
                              song s { section m { t } }\n\
                              play(s)";

// ── Stop silences everything, also notes that have not started yet ─────────

#[test]
fn a_live_note_followed_by_stop_never_sounds() {
    let mut engine = engine();
    let track = sine_track(&mut engine);
    note_on(&mut engine, track, 0, None);
    let template = engine.note_template_for_track(Some(track)).expect("a template");
    engine.clear_timeline();
    let handle = engine.note_on_now(69, 1.0, 0.0, template);
    engine.stop_all_now();
    let samples = run(&mut engine, 8);
    let late = samples[4 * BLOCK..].iter().fold(0.0f32, |p, v| p.max(v.abs()));
    assert!(late < 1e-6, "the note played before stop must not sound on, peak {late}");
    let active = engine.tracks.iter().filter_map(|t| t.voice_node).filter_map(|id| engine.graph.get_node(id)).map(|n| n.processor.active_count()).sum::<usize>();
    assert_eq!(active, 0, "no voice may stay active after stop");
    // A note-off for the stopped note changes nothing.
    engine.note_off_now(handle);
    let after = run(&mut engine, 2).iter().fold(0.0f32, |p, v| p.max(v.abs()));
    assert!(after < 1e-6, "the late note-off must not start anything, peak {after}");
}

#[test]
fn a_live_drum_hit_followed_by_stop_never_sounds() {
    let mut engine = engine();
    let track = engine.register_track(vec![]);
    note_on(&mut engine, track, 0, Some(DrumModel::kick(0.5)));
    let template = engine.note_template_for_track(Some(track)).expect("a template");
    engine.clear_timeline();
    let _ = engine.note_on_now(36, 1.0, 0.0, template);
    engine.stop_all_now();
    let samples = run(&mut engine, 4);
    let peak = samples.iter().fold(0.0f32, |p, v| p.max(v.abs()));
    assert!(peak < 1e-6, "the hit played before stop must not sound, peak {peak}");
}

// ── Two steals of one voice in one block ────────────────────────────────────

#[test]
fn two_hits_that_take_the_only_voice_keep_every_earlier_hit() {
    let render = |hits: &[u64]| {
        let mut engine = engine_with_voices(1);
        let track = engine.register_track(vec![]);
        for &at in hits {
            sharp_note_on(&mut engine, track, at, 36, Some(DrumModel::kick(0.5)));
        }
        run(&mut engine, 1)
    };
    let two = render(&[16, 100]);
    let three = render(&[16, 100, 200]);
    assert!(two[16..100].iter().any(|v| v.abs() > 0.01), "the first hit must sound");
    let difference = largest_difference(&two[..200], &three[..200]);
    assert!(difference < 1e-6, "a third hit at 200 must leave the first two hits before it as they were, difference {difference}");
}

const ECHO_SONG: &str = "synth S = sine(@pitch) -> adsr(0.001, 0.01, 1, 0.01) -> delay(1.5, 0, 1)\n\
                         pattern p { C4:1/40 }\n\
                         track t { S plays p }\n\
                         section m { t }\n\
                         song s { section m { t } }\n\
                         play(s)";

#[test]
fn a_full_render_waits_for_an_echo_that_comes_after_a_silent_gap() {
    let config = RenderConfig { sample_rate: 44100.0, duration_seconds: 0.0, channels: 2, rng_seed: Some(1) };
    let samples = lovelace::render_to_samples(ECHO_SONG, &config).expect("render");
    let frames = samples.len() / 2;
    assert!(frames as f64 / 44100.0 > 1.55, "the render must reach the echo at 1.5 s, it is {:.2} s long", frames as f64 / 44100.0);
    let echo = &samples[(1.5 * 44100.0) as usize * 2..(1.56 * 44100.0) as usize * 2];
    assert!(echo.iter().any(|v| v.abs() > 0.01), "the echo at 1.5 s must be in the render");
}

#[test]
fn an_engine_is_not_silent_while_an_echo_is_on_its_way() {
    let config = RenderConfig { sample_rate: 44100.0, duration_seconds: 0.0, channels: 2, rng_seed: Some(1) };
    let mut engine = lovelace::prepare_audio_engine(ECHO_SONG, &config).expect("prepare");
    let mut block = vec![0.0f32; 2 * engine.config.block_size];
    let mut heard_echo_at = None;
    let mut silent_at = None;
    for index in 0..(4.0 * 44100.0 / BLOCK as f64) as usize {
        engine.process(&mut block);
        let seconds = (index * BLOCK) as f64 / 44100.0;
        if seconds > 1.0 && heard_echo_at.is_none() && block.iter().any(|v| v.abs() > 0.01) {
            heard_echo_at = Some(seconds);
        }
        if engine.is_silent() {
            silent_at = Some(seconds);
            break;
        }
    }
    let echo = heard_echo_at.expect("the echo must sound before the engine reports silence");
    let silent = silent_at.expect("the engine must report silence after the echo");
    assert!(silent > echo, "silence at {silent:.2} s must come after the echo at {echo:.2} s");
    assert!(silent < echo + 0.5, "silence must follow soon after the echo ends, it came at {silent:.2} s");
}
