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
    engine.scheduler.schedule(ScheduledEvent {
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
    engine.scheduler.schedule(ScheduledEvent {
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

#[test]
fn a_hat_choked_later_in_the_same_block_still_plays_until_then() {
    let mut engine = engine();
    let track = engine.register_track(vec![]);
    note_on(&mut engine, track, 16, Some(DrumModel::hat(0.5)));
    note_on(&mut engine, track, 200, Some(DrumModel::hat(0.5)));
    let samples = run(&mut engine, 1);
    let before = samples[..200].iter().fold(0.0f32, |p, v| p.max(v.abs()));
    assert_eq!(first_sound(&samples).map(|i| i >= 16 && i <= 17), Some(true), "the first hat must start at 16");
    assert!(before > 0.01, "the first hat must sound until the second hit at 200, peak before it {before}");
}

// ── A render ends after the last sound, including echoes still on their way ──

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
