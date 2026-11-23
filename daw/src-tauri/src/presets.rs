//! Renders every sound the DAW's sound browser offers through the real
//! engine: the instrument presets and the sounds of new tracks
//! (daw/src/presets.json), and the rows of the drum view
//! (daw/src/drumLanes.json). The frontend imports the same files, so a sound
//! added there is checked here.

use serde::Deserialize;

#[derive(Deserialize)]
struct Preset {
    category: String,
    name: String,
    expression: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Library {
    instruments: Vec<Preset>,
    new_track_instruments: Vec<String>,
    starter_kit: Vec<StarterPad>,
    gm_kit: Vec<GmPad>,
}

/// A pad of the kit the "GM drum kit" entry makes: the built-in kit's drum
/// on its row, as song text.
#[derive(Deserialize)]
struct GmPad {
    pitch: u8,
    name: String,
    sound: String,
}

/// A pad of the kit the "Drum kit" entry makes, the preset it plays, and
/// its level in dB.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct StarterPad {
    pitch: u8,
    name: String,
    preset: String,
    #[serde(default)]
    level_db: f64,
}

#[derive(Deserialize)]
struct DrumLane {
    pitch: u8,
    name: String,
}

fn library() -> Library {
    serde_json::from_str(include_str!("../../src/presets.json")).expect("read presets.json")
}

/// A held note plays this many seconds.
const NOTE_SECONDS: f64 = 1.0;
/// Every preset's loudness sits this close to `TARGET_LUFS`.
const TARGET_LUFS: f64 = -22.0;
const WINDOW_DB: f64 = 2.0;
/// No preset peaks above this on a single note.
const MAX_PEAK_DBFS: f64 = -3.0;
/// The sound falls 60 dB below its peak within this many seconds after the
/// note ends.
const MAX_TAIL_SECONDS: f64 = 6.0;

/// What one rendered note measures.
struct Note {
    /// The loudest 400 ms of the render (BS.1770 momentary loudness).
    loudness_lufs: f64,
    peak_dbfs: f64,
    /// Seconds from the end of the note until the sound stays 60 dB below
    /// its peak.
    tail_seconds: f64,
    /// Seconds from the end of the render back to its last sound above that
    /// level. Zero would mean the render cut the tail off.
    quiet_end_seconds: f64,
}

/// Renders `instrument` playing `notes` (pitch names, played together) for
/// one held second at velocity 0.8. At 60 BPM a quarter note lasts a second.
fn render_note(instrument: &str, notes: &[&str]) -> Result<Note, String> {
    let chord = if notes.len() == 1 { notes[0].to_string() } else { format!("[{}]", notes.join(" ")) };
    let lace = format!(
        "ctx tempo = 60\nctx time = 4/4\n\n\
         synth s_1 {{\n  out = {instrument}\n}}\n\n\
         pattern p_1 = {{\n  {chord}:4(velocity: 0.8)\n}}\n\n\
         track t_1 {{\n  s_1 plays p_1\n}}\n\n\
         section main {{\n  t_1:4bars\n}}\n\n\
         song preset {{\n  ctx tempo = 60\n  ctx time = 4/4\n  structure {{ main }}\n}}\n\n\
         play(preset)\n"
    );
    let config = lovelace::RenderConfig {
        sample_rate: 44_100.0,
        duration_seconds: 8.0,
        channels: 2,
        rng_seed: Some(lovelace::DEFAULT_RNG_SEED),
    };
    let samples = lovelace::render_to_samples(&lace, &config).map_err(|e| e.to_string())?;
    let mut meter = crate::loudness::LoudnessMeter::new(2, 44_100, true);
    meter.push(&samples);
    let peak = crate::loudness::sample_peak(&samples);
    let floor = peak * 10f64.powf(-60.0 / 20.0);
    let frames = samples.len() / 2;
    let last_loud = (0..frames)
        .rev()
        .find(|&frame| samples[frame * 2].abs().max(samples[frame * 2 + 1].abs()) as f64 > floor)
        .unwrap_or(0);
    Ok(Note {
        loudness_lufs: meter.max_momentary(),
        peak_dbfs: crate::loudness::amplitude_to_db(peak),
        tail_seconds: last_loud as f64 / 44_100.0 - NOTE_SECONDS,
        quiet_end_seconds: (frames - last_loud) as f64 / 44_100.0,
    })
}

/// The notes a preset is measured on: a low C for a bass, a C minor chord
/// for a pad, and middle C for everything else.
fn notes_for(category: &str) -> &'static [&'static str] {
    match category {
        "Bass" => &["C2"],
        "Pad" => &["C4", "D#4", "G4"],
        _ => &["C4"],
    }
}

/// Every way `note` falls short of a usable preset, one line each.
fn problems(note: &Note, loudness_window: bool) -> Vec<String> {
    let mut out = Vec::new();
    if !note.peak_dbfs.is_finite() || note.peak_dbfs < -60.0 {
        out.push(format!("is silent (peak {:.1} dBFS)", note.peak_dbfs));
        return out;
    }
    if loudness_window && (note.loudness_lufs - TARGET_LUFS).abs() > WINDOW_DB {
        out.push(format!("measures {:.1} LUFS, want {TARGET_LUFS} ± {WINDOW_DB}", note.loudness_lufs));
    }
    if note.peak_dbfs > MAX_PEAK_DBFS {
        out.push(format!("peaks at {:.1} dBFS, want at most {MAX_PEAK_DBFS}", note.peak_dbfs));
    }
    if note.tail_seconds > MAX_TAIL_SECONDS {
        out.push(format!("rings {:.1} s after the note, want at most {MAX_TAIL_SECONDS} s", note.tail_seconds));
    }
    if note.quiet_end_seconds < 0.5 {
        out.push("is still sounding when the render ends".into());
    }
    out
}

/// Renders each `(label, instrument, notes)` on its own thread, in order.
fn render_all(sounds: &[(String, &str, &[&str])]) -> Vec<(String, Result<Note, String>)> {
    std::thread::scope(|scope| {
        let handles: Vec<_> = sounds
            .iter()
            .map(|(label, expression, notes)| {
                (label.clone(), scope.spawn(move || render_note(expression, notes)))
            })
            .collect();
        handles.into_iter().map(|(label, handle)| (label, handle.join().expect("render thread"))).collect()
    })
}

#[test]
fn every_preset_builds_and_plays_one_note_at_the_shared_level() {
    let library = library();
    let mut failures = Vec::new();
    let sounds = library
        .instruments
        .iter()
        .map(|preset| (format!("{} ({})", preset.name, preset.category), preset.expression.as_str(), notes_for(&preset.category)))
        .chain(library.new_track_instruments.iter().enumerate().map(|(i, expression)| {
            (format!("new track sound {}", i + 1), expression.as_str(), notes_for(""))
        }));
    let sounds: Vec<_> = sounds.collect();
    let mut drum_peaks = Vec::new();
    for ((label, expression, _), (_, result)) in sounds.iter().zip(render_all(&sounds)) {
        match result {
            Err(error) => failures.push(format!("{label}: does not build: {error}")),
            Ok(note) => {
                // A drum hit is short, so its loudness over 400 ms says little
                // about how loud it sounds. Drum voices are levelled by peak,
                // as the rows of the drum view are.
                let drum = is_drum_voice(expression);
                if drum {
                    drum_peaks.push((label.clone(), note.peak_dbfs));
                }
                failures.extend(problems(&note, !drum).into_iter().map(|p| format!("{label} {p}")));
            }
        }
    }
    let loudest = drum_peaks.iter().map(|(_, p)| *p).fold(f64::NEG_INFINITY, f64::max);
    for (label, peak) in &drum_peaks {
        if loudest - peak > 3.0 {
            failures.push(format!("{label} peaks {:.1} dB below the loudest drum, want within 3 dB", loudest - peak));
        }
    }
    assert!(failures.is_empty(), "{} problems:\n{}", failures.len(), failures.join("\n"));
}

/// Whether a sound is one of the language's drum voices, like `kick(0.72)`.
fn is_drum_voice(expression: &str) -> bool {
    // A layered drum, such as `mix(kick(0.9), noise() -> …)`, counts by its
    // first layer.
    let expression = expression.trim_start();
    let expression = expression.strip_prefix("mix(").unwrap_or(expression).trim_start();
    ["kick(", "snare(", "clap(", "hat(", "tom(", "crash(", "ride("].iter().any(|voice| expression.starts_with(voice))
}

#[test]
fn every_drum_view_row_plays_a_kit_voice() {
    let lanes: Vec<DrumLane> =
        serde_json::from_str(include_str!("../../src/drumLanes.json")).expect("read drumLanes.json");
    let mut failures = Vec::new();
    let mut peaks = Vec::new();
    for lane in &lanes {
        let pitch = lovelace_pitch_name(lane.pitch);
        match render_note("drum_kit()", &[pitch.as_str()]) {
            Err(error) => failures.push(format!("{}: does not build: {error}", lane.name)),
            Ok(note) => {
                // A drum hit is short, so its loudness over 400 ms says little
                // about how loud it sounds. The kit levels its voices by peak.
                failures.extend(problems(&note, false).into_iter().map(|p| format!("{} {p}", lane.name)));
                peaks.push((lane.name.as_str(), note.peak_dbfs));
            }
        }
    }
    let loudest = peaks.iter().map(|(_, p)| *p).fold(f64::NEG_INFINITY, f64::max);
    for (name, peak) in &peaks {
        if loudest - peak > 3.0 {
            failures.push(format!("{name} peaks {:.1} dB below the loudest row, want within 3 dB", loudest - peak));
        }
    }
    assert!(failures.is_empty(), "{} problems:\n{}", failures.len(), failures.join("\n"));
}

/// The starter kit as the frontend writes it: one pad per row, with its
/// level when it has one.
fn starter_kit(library: &Library) -> String {
    let pads: Vec<String> = library
        .starter_kit
        .iter()
        .map(|pad| {
            let preset = library.instruments.iter().find(|p| p.name == pad.preset).expect("the starter kit's preset is in the library");
            let level = if pad.level_db.abs() > 1e-9 { format!(", level: {}db", pad.level_db) } else { String::new() };
            format!("  {}: pad({:?}, {}{level}),", lovelace_pitch_name(pad.pitch), pad.name, preset.expression)
        })
        .collect();
    format!("kit {{\n{}\n}}", pads.join("\n"))
}

#[test]
fn every_pad_of_the_starter_kit_plays_its_library_drum() {
    let library = library();
    let kit = starter_kit(&library);
    let mut failures = Vec::new();
    for pad in &library.starter_kit {
        match render_note(&kit, &[lovelace_pitch_name(pad.pitch).as_str()]) {
            Err(error) => failures.push(format!("{}: does not build: {error}", pad.name)),
            Ok(note) => failures.extend(problems(&note, false).into_iter().map(|p| format!("{} {p}", pad.name))),
        }
    }
    assert!(failures.is_empty(), "{} problems:\n{}", failures.len(), failures.join("\n"));
}

/// Renders `instrument` playing one bar of `pattern` four times at 120 BPM,
/// and returns its integrated loudness and its sample peak.
fn render_bars(instrument: &str, pattern: &str) -> Result<(f64, f64), String> {
    let lace = format!(
        "ctx tempo = 120\nctx time = 4/4\n\n\
         synth s_1 {{\n  out = {instrument}\n}}\n\n\
         pattern p_1 = {{\n  {pattern}\n}}\n\n\
         track t_1 {{\n  s_1 plays p_1\n}}\n\n\
         section main {{\n  t_1:4bars\n}}\n\n\
         song beat {{\n  ctx tempo = 120\n  ctx time = 4/4\n  structure {{ main }}\n}}\n\n\
         play(beat)\n"
    );
    let config = lovelace::RenderConfig { sample_rate: 44_100.0, duration_seconds: 8.0, channels: 2, rng_seed: Some(lovelace::DEFAULT_RNG_SEED) };
    let samples = lovelace::render_to_samples(&lace, &config).map_err(|e| e.to_string())?;
    let loudness = crate::loudness::integrated_loudness(&samples, 2, 44_100);
    Ok((loudness, crate::loudness::amplitude_to_db(crate::loudness::sample_peak(&samples))))
}

/// A first beat on the starter kit plays about as loud as a first bassline
/// on a library bass, and leaves room below full scale.
#[test]
fn a_first_beat_on_the_starter_kit_sits_with_a_first_bassline() {
    let library = library();
    // Kick on every beat, snare on two and four, closed hat on every eighth.
    let beat = "[C2 F#2]:8 >> F#2:8 >> [C2 D2 F#2]:8 >> F#2:8 >> [C2 F#2]:8 >> F#2:8 >> [C2 D2 F#2]:8 >> F#2:8";
    let bass = library.instruments.iter().find(|p| p.name == "Saw Bass").expect("the library has Saw Bass");
    let line = "C2:8 >> C2:8 >> C3:8 >> C2:8 >> D#2:8 >> C2:8 >> G2:8 >> A#1:8";
    let (beat_lufs, beat_peak) = render_bars(&starter_kit(&library), beat).expect("the beat renders");
    let (bass_lufs, _) = render_bars(&bass.expression, line).expect("the bassline renders");
    println!("beat {beat_lufs:.1} LUFS, peak {beat_peak:.1} dBFS · bassline {bass_lufs:.1} LUFS");
    assert!((beat_lufs - bass_lufs).abs() <= 2.0, "the beat measures {beat_lufs:.1} LUFS and the bassline {bass_lufs:.1} LUFS, want within 2 dB");
    assert!(beat_peak <= -1.0, "the beat peaks at {beat_peak:.1} dBFS, want at most -1 dBFS");
}

/// The pattern name of a MIDI pitch, with sharps: 36 is C2.
fn lovelace_pitch_name(pitch: u8) -> String {
    const NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
    format!("{}{}", NAMES[pitch as usize % 12], pitch as i32 / 12 - 1)
}

/// Renders `instrument` playing one bar of `pattern` at 120 BPM and returns
/// the samples.
fn render_samples(instrument: &str, pattern: &str) -> Vec<f32> {
    let lace = format!(
        "ctx tempo = 120\nctx time = 4/4\n\n\
         synth s_1 {{\n  out = {instrument}\n}}\n\n\
         pattern p_1 = {{\n  {pattern}\n}}\n\n\
         track t_1 {{\n  s_1 plays p_1\n}}\n\n\
         section main {{\n  t_1:1bars\n}}\n\n\
         song beat {{\n  ctx tempo = 120\n  ctx time = 4/4\n  structure {{ main }}\n}}\n\n\
         play(beat)\n"
    );
    let config = lovelace::RenderConfig { sample_rate: 44_100.0, duration_seconds: 3.0, channels: 2, rng_seed: Some(lovelace::DEFAULT_RNG_SEED) };
    lovelace::render_to_samples(&lace, &config).unwrap_or_else(|e| panic!("{instrument} does not render: {e}"))
}

/// How often the left lane of `samples` (stereo) crosses zero. A higher
/// pitch or a brighter noise crosses more often.
fn crossings(samples: &[f32]) -> f64 {
    let left: Vec<f32> = samples.iter().step_by(2).copied().collect();
    left.windows(2).filter(|w| (w[0] >= 0.0) != (w[1] >= 0.0)).count().max(1) as f64
}

/// The level of `samples` (stereo) in 50 ms steps, in dB.
fn loudness_over_time(samples: &[f32]) -> Vec<f64> {
    samples
        .chunks(2 * 2205)
        .map(|chunk| {
            let power = chunk.iter().map(|v| f64::from(*v) * f64::from(*v)).sum::<f64>() / chunk.len() as f64;
            10.0 * power.max(1e-20).log10()
        })
        .collect()
}

/// The kit of pads the "GM drum kit" entry makes sounds the same as
/// `drum_kit()`, row by row, so a track turned from one into the other keeps
/// its sound.
#[test]
fn the_gm_kit_of_pads_sounds_like_the_built_in_drum_kit() {
    let library = library();
    let pads: Vec<String> = library
        .gm_kit
        .iter()
        .map(|pad| format!("  {}: pad({:?}, {}),", lovelace_pitch_name(pad.pitch), pad.name, pad.sound))
        .collect();
    let kit = format!("kit {{\n{}\n}}", pads.join("\n"));
    let lanes: Vec<DrumLane> =
        serde_json::from_str(include_str!("../../src/drumLanes.json")).expect("read drumLanes.json");
    assert_eq!(
        library.gm_kit.iter().map(|pad| pad.pitch).collect::<Vec<_>>(),
        lanes.iter().map(|lane| lane.pitch).collect::<Vec<_>>(),
        "the GM kit has a pad on each row of the drum view"
    );
    // The drums that use noise draw it from another seed in a kit of pads,
    // so the samples differ. What a listener hears is the same: each hit
    // has the same loudness over time.
    let mut failures = Vec::new();
    for pad in &library.gm_kit {
        let note = lovelace_pitch_name(pad.pitch);
        let pattern = format!("{note}:4 >> {note}:4 >> {note}:4 >> {note}:4");
        let built_in_samples = render_samples("drum_kit()", &pattern);
        let pad_samples = render_samples(&kit, &pattern);
        let (bright_built_in, bright_pads) = (crossings(&built_in_samples), crossings(&pad_samples));
        if (bright_pads / bright_built_in - 1.0).abs() > 0.1 {
            failures.push(format!("{}: the pads cross zero {bright_pads:.0} times and drum_kit() {bright_built_in:.0} times", pad.name));
        }
        let built_in = loudness_over_time(&built_in_samples);
        let pads = loudness_over_time(&pad_samples);
        let loudest = built_in.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        if loudest < -60.0 {
            failures.push(format!("{}: drum_kit() is silent on {note}", pad.name));
            continue;
        }
        // One hit is half a second: ten steps. The built-in kit draws new
        // noise for each hit, so its own hits differ a little. The pads may
        // differ from it by as much, and no more.
        let hits = |levels: &[f64]| levels.chunks(10).take(4).map(<[f64]>::to_vec).collect::<Vec<_>>();
        let apart = |a: &[f64], b: &[f64]| a.iter().zip(b).filter(|(x, _)| **x > loudest - 30.0).map(|(x, y)| (x - y).abs()).fold(0.0, f64::max);
        let own = hits(&built_in);
        let spread = own.iter().map(|hit| apart(&own[0], hit)).fold(0.0, f64::max);
        let worst = hits(&pads).iter().zip(&own).map(|(p, b)| apart(b, p)).fold(0.0, f64::max);
        if built_in.len() != pads.len() || worst > spread + 1.0 {
            failures.push(format!("{}: the pads differ from drum_kit() by up to {worst:.2} dB, its own hits by {spread:.2} dB", pad.name));
        }
    }
    assert!(failures.is_empty(), "{} problems:\n{}", failures.len(), failures.join("\n"));
}

/// A curve on an effect inside a sound, as the frontend writes it in the
/// sound's text, is heard: the cutoff falls across the bar, from note to
/// note, so later notes sound darker. Without the curve they stay as bright.
#[test]
fn a_curve_on_an_effect_inside_a_sound_is_heard() {
    let lace = |body: &str| format!(
        "ctx tempo = 120\nctx time = 4/4\n\nsynth s_1 {{\n  out = {body}\n}}\n\npattern p_1 = {{\n  C3:4 >> C3:4 >> C3:4 >> C3:4\n}}\n\ntrack t_1 {{\n  s_1 plays p_1\n}}\n\nsection main {{\n  t_1:1bars\n}}\n\nsong s {{\n  ctx tempo = 120\n  ctx time = 4/4\n  structure {{ main }}\n}}\n\nplay(s)\n");
    let config = lovelace::RenderConfig { sample_rate: 44_100.0, duration_seconds: 2.0, channels: 2, rng_seed: Some(lovelace::DEFAULT_RNG_SEED) };
    // How bright a stretch of sound is: the level of its sample-to-sample
    // change against its own level. A lower cutoff gives a lower number.
    let brightness = |body: &str| -> Vec<f64> {
        let samples = lovelace::render_to_samples(&lace(body), &config).unwrap_or_else(|e| panic!("{body} does not render: {e}"));
        let left: Vec<f32> = samples.iter().step_by(2).copied().collect();
        // A quarter note is half a second. Measure the middle of each note.
        (0..4).map(|note| {
            let part = &left[note * 22_050 + 5_000..note * 22_050 + 16_000];
            let level = (part.iter().map(|v| f64::from(*v).powi(2)).sum::<f64>() / part.len() as f64).sqrt();
            let change = (part.windows(2).map(|w| f64::from(w[1] - w[0]).powi(2)).sum::<f64>() / part.len() as f64).sqrt();
            change / level.max(1e-9)
        }).collect()
    };
    let curved = brightness("saw(@pitch) /* lovelace:sound-effects */ -> lpf(line { 0: 8000, 4beats: 200 }, 0.4)");
    let steady = brightness("saw(@pitch) /* lovelace:sound-effects */ -> lpf(8000, 0.4)");
    println!("curved {curved:?} steady {steady:?}");
    assert!(curved[3] < curved[0] * 0.6, "the last note should sound darker than the first: {curved:?}");
    assert!((steady[3] / steady[0] - 1.0).abs() < 0.1, "without a curve the notes stay as bright: {steady:?}");
}

/// The basses and leads that play one note at a time, and their glide in
/// seconds.
const ONE_NOTE_AT_A_TIME: &[(&str, f64)] = &[("Saw Bass", 0.04), ("Acid Bass", 0.06), ("Reese Bass", 0.08), ("Bright Saw", 0.08), ("Hard Saw", 0.05)];

/// The pitch of the left lane of `samples` (stereo) over 20 ms from `at_s`,
/// between `low` and `high` Hz: the lag at which the wave repeats best. Also
/// how well it repeats there, 1 for a wave that repeats exactly.
fn pitch_between(samples: &[f32], at_s: f64, low: f64, high: f64) -> (f64, f64) {
    const SR: f64 = 44_100.0;
    let left: Vec<f64> = samples.iter().step_by(2).map(|v| f64::from(*v)).collect();
    let start = (at_s * SR) as usize;
    let n = (0.02 * SR) as usize;
    let score = |lag: usize| {
        let (a, b) = (&left[start..start + n], &left[start + lag..start + lag + n]);
        let dot: f64 = a.iter().zip(b).map(|(x, y)| x * y).sum();
        let norm = (a.iter().map(|x| x * x).sum::<f64>() * b.iter().map(|y| y * y).sum::<f64>()).sqrt();
        dot / norm.max(1e-12)
    };
    let lags = (SR / high).floor() as usize..=(SR / low).ceil() as usize;
    let best = lags.clone().max_by(|&a, &b| score(a).total_cmp(&score(b))).unwrap();
    // A parabola through the best lag and its neighbours finds the fraction
    // of a sample between them.
    let (before, at, after) = (score(best - 1), score(best), score(best + 1));
    let shift = 0.5 * (before - after) / (before - 2.0 * at + after);
    (SR / (best as f64 + if shift.is_finite() { shift.clamp(-0.5, 0.5) } else { 0.0 }), at)
}

/// The basses and leads a musician plays as lines take one voice: a note
/// that starts while another is held cuts it, and the pitch slides there.
#[test]
fn the_basses_and_leads_play_one_note_at_a_time_and_glide_between_overlapping_notes() {
    let library = library();
    for (name, glide) in ONE_NOTE_AT_A_TIME {
        let preset = library.instruments.iter().find(|p| p.name == *name).unwrap_or_else(|| panic!("no preset {name}"));
        // A2 and E3 for a bass, A3 and E4 for a lead: the first from 0 to 1 s,
        // the second from 0.5 to 1.5 s.
        let (first, second, low, high) = if preset.category == "Bass" { ("A2", "E3", 110.0, 164.81) } else { ("A3", "E4", 220.0, 329.63) };
        let samples = render_samples(&preset.expression, &format!("{first}:1/2 >> r:1/2\n  + r:1/4 >> {second}:1/2 >> r:1/4"));
        let pitch = |at: f64| pitch_between(&samples, at, low * 0.8, high * 1.25).0;
        let middle = pitch(0.5 + glide / 2.0 - 0.01);
        let landed = pitch(0.5 + glide + 0.05);
        let (held, repeats) = pitch_between(&samples, 0.9, low * 0.8, high * 1.25);
        eprintln!("{name}: {:.1} Hz before, {middle:.1} Hz halfway through the glide, {landed:.1} Hz after it, {held:.1} Hz while both notes are held, repeating to {repeats:.3}", pitch(0.4));
        assert!((pitch(0.4) / low - 1.0).abs() < 0.015, "{name} plays {first} at first");
        assert!(middle > low * 1.08 && middle < high / 1.08, "{name} is between the notes halfway through the glide: {middle:.1} Hz");
        assert!((landed / high - 1.0).abs() < 0.015, "{name} has slid to {second} after the glide: {landed:.1} Hz");
        assert!((held / high - 1.0).abs() < 0.015 && repeats > 0.98, "{name} plays only {second} while both are held: {held:.1} Hz, repeating to {repeats:.3}");
    }
}

/// A drifting sound wanders off its pitch and back, slowly, and the same way
/// in every render.
#[test]
fn a_drifting_note_wanders_and_renders_the_same_every_time() {
    let drifting = "sine(@pitch) -> voices(drift: 15) -> adsr(0.01, 0.1, 1.0, 0.1)";
    let first = render_samples(drifting, "A4:1");
    assert_eq!(first, render_samples(drifting, "A4:1"), "two renders of a drifting note differ");
    let cents = |at: f64| 1200.0 * (pitch_between(&first, at, 400.0, 480.0).0 / 440.0).log2();
    let heard: Vec<f64> = [0.1, 0.4, 0.7, 1.0, 1.3, 1.6].iter().map(|&at| cents(at)).collect();
    eprintln!("cents from A4 over the note: {heard:?}");
    let low = heard.iter().copied().fold(f64::INFINITY, f64::min);
    let high = heard.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    assert!(high - low > 3.0, "the pitch holds still: {heard:?}");
    assert!(heard.iter().all(|c| c.abs() < 60.0), "the pitch wanders too far: {heard:?}");
    // Without drift, the same note holds its pitch.
    let still = render_samples("sine(@pitch) -> adsr(0.01, 0.1, 1.0, 0.1)", "A4:1");
    let steady: Vec<f64> = [0.1, 1.0, 1.6].iter().map(|&at| 1200.0 * (pitch_between(&still, at, 400.0, 480.0).0 / 440.0).log2()).collect();
    assert!(steady.iter().all(|c| c.abs() < 2.0), "an undrifting note moves: {steady:?}");
}
