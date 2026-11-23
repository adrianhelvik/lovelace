//! A user drags an effect control while the song plays. These helpers play a
//! song through the live path in real time, with no sound device, and apply
//! the drag the way the app does. The measures compare the output with a
//! bounce of the song before and after the drag.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::*;
use crate::mixdown::tests::{session, track};
use crate::session::{AutoPoint, EffectSpec, Session};

pub const RATE: f64 = crate::audio::SAMPLE_RATE as f64;
/// Frames per device buffer, as a common Core Audio setting gives.
pub const DEVICE_FRAMES: usize = 512;
/// Two outputs differ at a frame when a sample differs by more than this.
pub const DIFFERS: f32 = 0.01;

/// Where the dragged effect sits.
#[derive(Clone, Copy, Debug)]
pub enum Place {
    Track,
    Bus,
    Master,
}

fn lpf(cutoff: f64) -> EffectSpec {
    serde_json::from_value(serde_json::json!({ "kind": "lpf", "params": [cutoff, 0.2] })).unwrap()
}

/// One saw note held for eight bars at 120 BPM, through a low-pass at
/// `place`.
pub fn steady_saw(place: Place) -> Session {
    let notes = serde_json::json!([{ "pitch": 45, "start_beats": 0.0, "length_beats": 32.0, "velocity": 0.8 }]);
    let mut t = track(1, "saw(@pitch)", notes);
    t.clips[0].length_bars = 8.0;
    let mut s = session(vec![t]);
    match place {
        Place::Track => s.tracks[0].effects = vec![lpf(1000.0)],
        Place::Bus => {
            s.buses = serde_json::from_value(serde_json::json!([{ "id": 3, "name": "filtered", "inputs": [1] }])).unwrap();
            s.buses[0].effects = vec![lpf(1000.0)];
        }
        Place::Master => s.master_effects = vec![lpf(1000.0)],
    }
    s
}

/// The effect a drag moves, and which of its numbers.
#[derive(Clone, Copy)]
pub struct Control {
    pub effect: fn(&mut Session) -> &mut EffectSpec,
    pub param: usize,
}

impl Control {
    pub fn saw_cutoff(place: Place) -> Self {
        let effect: fn(&mut Session) -> &mut EffectSpec = match place {
            Place::Track => |s| &mut s.tracks[0].effects[0],
            Place::Bus => |s| &mut s.buses[0].effects[0],
            Place::Master => |s| &mut s.master_effects[0],
        };
        Self { effect, param: 0 }
    }

    pub fn set(&self, s: &mut Session, value: f64) {
        (self.effect)(s).params[self.param] = value;
    }

    /// The same sweep as an automation curve from `from` to `to` seconds.
    pub fn curve(&self, s: &mut Session, from: f64, to: f64, values: &[f64]) {
        let beats = |secs: f64| secs * s.bpm / 60.0;
        let points = vec![
            AutoPoint { beat: beats(from), value: values[0], curve: Default::default() },
            AutoPoint { beat: beats(to), value: *values.last().unwrap(), curve: Default::default() },
        ];
        (self.effect)(s).param_automation.insert(self.param, points);
    }
}

/// `count` values from `from` to `to`, evenly spaced in pitch.
pub fn sweep(from: f64, to: f64, count: usize) -> Vec<f64> {
    (1..=count).map(|i| from * (to / from).powf(i as f64 / count as f64)).collect()
}

/// How the edits of a drag reach the engine.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Delivery {
    /// Every change is handed to the engine as it happens, as a new song.
    EachChange,
    /// Every change is sent with the mixer settings, as the app sends a
    /// moved control while playing (`AudioEngine::set_mix`).
    WithTheMix,
    /// One swap of the song 200 ms after the last change, as the app sends
    /// the last edit of a burst.
    AfterTheDrag,
}

/// What one played drag gave.
pub struct Played {
    pub out: Vec<f32>,
    /// The frame the listener heard when each change was handed over.
    pub edits: Vec<u64>,
    pub underruns: usize,
    /// Wall time of each hand-over, on the caller's thread.
    pub hand_over: Vec<Duration>,
    /// Stem renders started during the drag, and the most that ran at once.
    pub renders: usize,
    pub most_renders_at_once: usize,
    /// Wall time from the last change until no render ran any more.
    pub renders_done_after: Option<Duration>,
}

/// How the playback keeps time.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Clock {
    /// Each device buffer waits for its time, as a sound card asks for it.
    /// Background renders race the playhead as they do in the app.
    RealTime,
    /// Buffers follow each other at once, and each change arrives at its
    /// frame of the song. The result is the same on every run.
    Frames,
}

/// Play `song` for `total` seconds in real time. From `start`, `values`
/// reach `control` over `span` seconds.
pub fn play_drag(song: &Session, control: Control, values: &[f64], start: f64, span: f64, total: f64, delivery: Delivery) -> Played {
    play_drag_with(song, control, values, start, span, total, delivery, Clock::RealTime)
}

#[allow(clippy::too_many_arguments)]
pub fn play_drag_with(
    song: &Session,
    control: Control,
    values: &[f64],
    start: f64,
    span: f64,
    total: f64,
    delivery: Delivery,
    clock: Clock,
) -> Played {
    // When each hand-over is due, in seconds of song time, and the song then.
    let timed: Vec<(f64, f64)> = match delivery {
        Delivery::EachChange | Delivery::WithTheMix => values
            .iter()
            .enumerate()
            .map(|(i, v)| (start + span * i as f64 / (values.len() - 1).max(1) as f64, *v))
            .collect(),
        Delivery::AfterTheDrag => vec![(start + span + 0.2, *values.last().unwrap())],
    };
    let mut current = song.clone();
    let due = timed
        .into_iter()
        .map(|(at, value)| {
            control.set(&mut current, value);
            (at, current.clone())
        })
        .collect();
    play_edits(song, due, total, delivery, clock)
}

/// Play `song` for `total` seconds. At each `(seconds, session)` of `due`,
/// the session reaches the player by `delivery`.
pub fn play_edits(song: &Session, due: Vec<(f64, Session)>, total: f64, delivery: Delivery, clock: Clock) -> Played {
    let base = std::env::temp_dir();
    let running = Arc::new(AtomicUsize::new(0));
    let most = Arc::new(AtomicUsize::new(0));
    let started = Arc::new(AtomicUsize::new(0));
    // Renders handed to a thread and not finished yet.
    let pending = Arc::new(AtomicUsize::new(0));
    let handles = Arc::new(Mutex::new(Vec::new()));
    let mut spawn = {
        let (running, most, started, pending, handles) = (running.clone(), most.clone(), started.clone(), pending.clone(), handles.clone());
        move |job: Box<dyn FnOnce() + Send>| {
            started.fetch_add(1, Ordering::Relaxed);
            pending.fetch_add(1, Ordering::AcqRel);
            let (running, most, pending) = (running.clone(), most.clone(), pending.clone());
            let h = std::thread::spawn(move || {
                let now = running.fetch_add(1, Ordering::AcqRel) + 1;
                most.fetch_max(now, Ordering::AcqRel);
                job();
                running.fetch_sub(1, Ordering::AcqRel);
                pending.fetch_sub(1, Ordering::AcqRel);
            });
            handles.lock().unwrap().push(h);
        }
    };
    let report: Report = Arc::new(|e| panic!("{e}"));

    let mut cache = SongCache::default();
    let mut player = LivePlayer::new();
    let load = cache.prepare(song, false, &base, false, &mut spawn, report.clone()).expect("prepare");
    let stems = load.stems.clone();
    player.load(load, &mut drop);
    while !stems.iter().all(|s| s.is_complete()) {
        std::thread::sleep(Duration::from_millis(1));
    }
    started.store(0, Ordering::Relaxed);
    most.store(0, Ordering::Relaxed);

    let mut played = Played {
        out: Vec::with_capacity((total * RATE) as usize * 2),
        edits: Vec::new(),
        underruns: 0,
        hand_over: Vec::new(),
        renders: 0,
        most_renders_at_once: 0,
        renders_done_after: None,
    };
    let mut buf = vec![0.0f32; DEVICE_FRAMES * 2];
    let mut next = 0;
    let begin = Instant::now();
    let mut last_edit_at = None;
    let mut later_stems = Vec::new();
    while played.out.len() < (total * RATE) as usize * 2 {
        let at = Duration::from_secs_f64(played.out.len() as f64 / 2.0 / RATE);
        let now = match clock {
            Clock::RealTime => {
                if let Some(wait) = at.checked_sub(begin.elapsed()) {
                    std::thread::sleep(wait);
                }
                begin.elapsed().as_secs_f64()
            }
            Clock::Frames => at.as_secs_f64(),
        };
        while next < due.len() && now >= due[next].0 {
            let current = &due[next].1;
            let t = Instant::now();
            match delivery {
                Delivery::WithTheMix => {
                    let view = crate::mixdown::MixView::of(current);
                    let update = cache.set_mix(&view, &base, &mut spawn, report.clone()).expect("set the mix");
                    player.set_mix(&mut MixSettings { strips: update.strips, master: update.master });
                    player.glide_effects(update.mixer_number, &update.glides);
                    if let Some(load) = update.load {
                        later_stems.extend(load.stems.iter().cloned());
                        player.load(load, &mut drop);
                    }
                }
                Delivery::EachChange | Delivery::AfterTheDrag => {
                    let load = cache.prepare(current, false, &base, true, &mut spawn, report.clone()).expect("prepare");
                    later_stems.extend(load.stems.iter().cloned());
                    player.load(load, &mut drop);
                }
            }
            // On the frame clock no frame passes while a render runs, so a
            // stem started here is ready at the next frame.
            if clock == Clock::Frames {
                while pending.load(Ordering::Acquire) > 0 {
                    std::thread::sleep(Duration::from_millis(1));
                }
            }
            played.hand_over.push(t.elapsed());
            played.edits.push(player.position());
            next += 1;
            if next == due.len() {
                last_edit_at = Some(Instant::now());
            }
        }
        if played.renders_done_after.is_none() && next == due.len() && running.load(Ordering::Acquire) == 0 {
            played.renders_done_after = last_edit_at.map(|t| t.elapsed());
        }
        if player.render(&mut buf, None, &mut drop).underrun {
            played.underruns += 1;
        }
        played.out.extend_from_slice(&buf);
    }
    played.out.truncate((total * RATE) as usize * 2);
    played.renders = started.load(Ordering::Relaxed);
    played.most_renders_at_once = most.load(Ordering::Relaxed);
    for stem in stems.iter().chain(&later_stems) {
        stem.cancel();
    }
    drop(cache);
    for h in handles.lock().unwrap().drain(..) {
        let _ = h.join();
    }
    played
}

/// Bounce `song` and keep its first `frames` frames.
pub fn bounce(song: &Session, frames: usize) -> Vec<f32> {
    let mut out = crate::mixdown::render_mix(song, &std::env::temp_dir(), None).expect("bounce");
    out.resize(frames * 2, 0.0);
    out
}

pub fn frame_differs(a: &[f32], b: &[f32], frame: usize) -> bool {
    (a[2 * frame] - b[2 * frame]).abs() > DIFFERS || (a[2 * frame + 1] - b[2 * frame + 1]).abs() > DIFFERS
}

/// The largest step from one frame to the next, in `from..to`.
pub fn largest_step(x: &[f32], from: usize, to: usize) -> f32 {
    (from.max(1)..to).flat_map(|i| (0..2).map(move |c| (x[2 * i + c] - x[2 * (i - 1) + c]).abs())).fold(0.0, f32::max)
}

/// The largest change of slope, in `from..to`. A click is a corner, so it
/// stands out here even where the sound itself has large steps.
pub fn largest_corner(x: &[f32], from: usize, to: usize) -> f32 {
    (from.max(2)..to)
        .flat_map(|i| (0..2).map(move |c| (x[2 * i + c] - 2.0 * x[2 * (i - 1) + c] + x[2 * (i - 2) + c]).abs()))
        .fold(0.0, f32::max)
}

pub fn ms(frames: u64) -> f64 {
    frames as f64 / RATE * 1000.0
}

/// What a played drag measured against the bounces before and after it.
#[derive(Debug)]
pub struct Measured {
    /// From the first change until the output first differs from the song
    /// with no edit.
    pub first_heard_ms: Option<f64>,
    /// From the last change until the output stays equal to a bounce with
    /// the final value.
    pub settled_ms: Option<f64>,
    /// 10 ms windows after the output first changed in which it equals the
    /// song with no edit again, while the same sweep as an automation curve
    /// sounds different there.
    pub back_to_old: usize,
    /// 256-frame windows that are silent where the song is not.
    pub silent_windows: usize,
    pub underruns: usize,
    pub step: f32,
    pub corner: f32,
}

pub fn measure(played: &Played, before: &[f32], after: &[f32], ideal: &[f32], drag_end: usize) -> Measured {
    let out = &played.out;
    let frames = out.len() / 2;
    let first = played.edits[0] as usize;
    let last = *played.edits.last().unwrap() as usize;
    let first_diff = (first..frames).find(|&i| frame_differs(out, before, i));
    let settled = (last..frames).rev().find(|&i| frame_differs(out, after, i)).map(|i| i + 1);
    let settled_ms = match settled {
        Some(i) if i >= frames - DEVICE_FRAMES * 4 => None,
        Some(i) => Some(ms((i - last) as u64)),
        None => Some(0.0),
    };
    let drag = drag_end.max(first + 1);
    let window = (RATE / 100.0) as usize;
    let back_to_old = match first_diff {
        Some(from) => (from / window + 1..frames / window)
            .filter(|w| {
                let range = w * window..(w + 1) * window;
                let same_as_old = range.clone().all(|i| !frame_differs(out, before, i));
                let moved = range.clone().any(|i| frame_differs(ideal, before, i));
                same_as_old && moved
            })
            .count(),
        None => 0,
    };
    let silent_windows = (0..frames / 256)
        .filter(|w| {
            let peak = |x: &[f32]| x[w * 512..(w + 1) * 512].iter().fold(0.0f32, |m, v| m.max(v.abs()));
            peak(out) < 1e-4 && peak(before) > 0.05
        })
        .count();
    let end = frames.min(drag + (RATE as usize));
    Measured {
        first_heard_ms: first_diff.map(|i| ms((i - first) as u64)),
        settled_ms,
        back_to_old,
        silent_windows,
        underruns: played.underruns,
        step: largest_step(out, first, end),
        corner: largest_corner(out, first, end),
    }
}

/// The song with no edit, with the final value, and with the same sweep as
/// an automation curve, bounced.
pub struct References {
    pub before: Vec<f32>,
    pub after: Vec<f32>,
    pub ideal: Vec<f32>,
}

pub fn references(song: &Session, control: Control, values: &[f64], start: f64, span: f64, frames: usize) -> References {
    let mut last = song.clone();
    control.set(&mut last, *values.last().unwrap());
    let mut automated = song.clone();
    control.curve(&mut automated, start, start + span.max(1e-3), values);
    References { before: bounce(song, frames), after: bounce(&last, frames), ideal: bounce(&automated, frames) }
}

/// When an edit handed over at frame `edit` is first heard, and when the
/// output has settled on `after`, in ms from the edit. A frame hears the
/// edit when it has moved at least half way from `before` toward `after`.
/// `None` for "heard" when the output never does. `None` for "settled" when
/// the output is still off `after` in the last 50 ms.
pub fn heard_and_settled(out: &[f32], before: &[f32], after: &[f32], edit: usize) -> (Option<f64>, Option<f64>) {
    let frames = out.len().min(before.len()).min(after.len()) / 2;
    let apart = |i: usize, c: usize| (after[2 * i + c] - before[2 * i + c]).abs();
    let heard = (edit..frames)
        .find(|&i| (0..2).any(|c| apart(i, c) > 1e-3 && (out[2 * i + c] - before[2 * i + c]).abs() > 0.5 * apart(i, c)))
        .map(|i| ms((i - edit) as u64));
    let off = |i: usize| (0..2).any(|c| (out[2 * i + c] - after[2 * i + c]).abs() > 1e-3);
    let settled = match (edit..frames).rev().find(|&i| off(i)) {
        None => Some(0.0),
        Some(i) if i + (RATE / 20.0) as usize >= frames => None,
        Some(i) => Some(ms((i + 1 - edit) as u64)),
    };
    (heard, settled)
}

/// Whether two renders differ anywhere after frame `from`.
pub fn differ_after(a: &[f32], b: &[f32], from: usize) -> bool {
    a.iter().zip(b).skip(from * 2).any(|(x, y)| (x - y).abs() > 1e-3)
}

/// The effect catalogue of the app.
pub fn catalogue() -> Vec<serde_json::Value> {
    serde_json::from_str(include_str!("../../../src/effectCatalog.json")).expect("effectCatalog.json is valid")
}

/// One value of one catalogue effect, moved from `from` to `to`.
#[derive(Clone, Debug)]
pub struct CatalogueMove {
    pub kind: String,
    pub index: usize,
    pub name: String,
    /// Every number of the effect before the move.
    pub params: Vec<f64>,
    pub to: f64,
}

/// For every value of every effect of the catalogue, a move that changes the
/// sound: from the catalogue default to a value well inside the range. An
/// equalizer band is switched on with a 6 dB gain, so its other values can be
/// heard. A delay's time is moved with its note length at 0, where the time
/// is in seconds.
pub fn catalogue_moves() -> Vec<CatalogueMove> {
    let mut moves = Vec::new();
    for effect in catalogue() {
        let kind = effect["kind"].as_str().unwrap().to_string();
        let specs = effect["params"].as_array().unwrap();
        let mut base: Vec<f64> = specs.iter().map(|p| p["default"].as_f64().unwrap()).collect();
        for (i, p) in specs.iter().enumerate() {
            let name = p["name"].as_str().unwrap();
            let tone = matches!(kind.as_str(), "equalizer" | "eq" | "eq_peak") && name.contains("gain");
            if tone || (kind == "tilt" && name == "amount") {
                base[i] = 6.0;
            }
            if kind == "equalizer" && name.ends_with(" on") {
                base[i] = 1.0;
            }
        }
        for (index, p) in specs.iter().enumerate() {
            let (min, max) = (p["min"].as_f64().unwrap(), p["max"].as_f64().unwrap());
            let step = p["step"].as_f64().unwrap_or(0.0);
            let mut params = base.clone();
            if kind == "delay" && index == 0 {
                params[crate::session::DELAY_NOTE_LENGTH] = 0.0;
            }
            let from = params[index];
            let raw = if from < (min + max) / 2.0 { max - (max - min) * 0.25 } else { min + (max - min) * 0.25 };
            let mut to = if step > 0.0 { min + ((raw - min) / step).round() * step } else { raw };
            if to == from {
                to = if from == max { min } else { max };
            }
            // A filter's slope is 12, 24 or 48 dB per octave.
            if p["name"].as_str().unwrap().contains("slope") {
                to = if from == 24.0 { 48.0 } else { 24.0 };
            }
            let name = p["name"].as_str().unwrap().to_string();
            moves.push(CatalogueMove { kind: kind.clone(), index, name, params, to });
        }
    }
    moves
}

/// Loud, wide saw plucks on every eighth note for eight bars at 120 BPM,
/// each held until the next, so filters, dynamics, stereo and time effects
/// all have something to work on. The notes never overlap, so the track plays as one voice
/// lane. `effects` are the track's effects.
pub fn plucked_saw(effects: Vec<EffectSpec>) -> Session {
    let notes: Vec<serde_json::Value> = (0..64)
        .map(|i| {
            let pitch = if i % 2 == 0 { 45 } else { 57 };
            serde_json::json!({ "pitch": pitch, "start_beats": i as f64 * 0.5, "length_beats": 0.45, "velocity": 0.8 })
        })
        .collect();
    let mut t = track(1, "supersaw(@pitch, 5, 18, 0.8) -> adsr(0.004, 0.08, 0.5, 0.02) -> amp(3)", serde_json::Value::Array(notes));
    t.clips[0].length_bars = 8.0;
    t.effects = effects;
    session(vec![t])
}

/// A kick on every beat and a held saw through a low-pass, for two
/// bars. A duck from the kick lowers the saw.
pub fn ducked_song() -> Session {
    let hits: Vec<serde_json::Value> = (0..8)
        .map(|b| serde_json::json!({ "pitch": 36, "start_beats": b as f64, "length_beats": 0.25, "velocity": 0.9 }))
        .collect();
    let mut kick = track(1, "sine(@pitch) -> adsr(0.001, 0.1, 0.0, 0.05)", serde_json::Value::Array(hits));
    kick.clips[0].length_bars = 2.0;
    kick.effects = vec![lpf(3000.0)];
    let mut saw = track(2, "saw(@pitch)", serde_json::json!([{ "pitch": 45, "start_beats": 0.0, "length_beats": 32.0, "velocity": 0.8 }]));
    saw.clips[0].length_bars = 8.0;
    saw.effects = vec![lpf(1000.0)];
    let mut s = session(vec![kick, saw]);
    s.ducks = serde_json::from_value(serde_json::json!([
        { "trigger": "t_1", "target": "t_2", "amount_db": -9.0, "attack_ms": 5.0, "release_ms": 120.0 }
    ]))
    .unwrap();
    s
}

/// A held three-note saw chord through a low-pass, for eight bars.
pub fn chord_song() -> Session {
    let notes: Vec<serde_json::Value> = [45, 52, 57]
        .iter()
        .map(|p| serde_json::json!({ "pitch": p, "start_beats": 0.0, "length_beats": 32.0, "velocity": 0.6 }))
        .collect();
    let mut t = track(1, "saw(@pitch)", serde_json::Value::Array(notes));
    t.clips[0].length_bars = 8.0;
    t.effects = vec![lpf(1000.0)];
    session(vec![t])
}

/// [`steady_saw`] on a track, with the tempo falling to 90 BPM at bar 1.
pub fn tempo_song() -> Session {
    let mut s = steady_saw(Place::Track);
    s.tempo_changes = vec![crate::session::TempoChange { bar: 1.0, bpm: 90.0, time_signature: None }];
    s
}

/// The effect at `index` of the track with `id`, for a [`Control`].
pub fn track_effect(id: u32, index: usize) -> fn(&mut Session) -> &mut EffectSpec {
    match (id, index) {
        (1, 0) => |s| &mut s.tracks.iter_mut().find(|t| t.id == 1).unwrap().effects[0],
        (2, 0) => |s| &mut s.tracks.iter_mut().find(|t| t.id == 2).unwrap().effects[0],
        (3, 0) => |s| &mut s.tracks.iter_mut().find(|t| t.id == 3).unwrap().effects[0],
        _ => unreachable!("no such test control"),
    }
}

#[cfg(test)]
mod bar {
    //! A moved effect control is heard within about 30 ms, with no click,
    //! no gap and no repeat, at any speed, and the last value wins.

    use super::*;

    /// Within this, a change is heard at once.
    const HEARD_MS: f64 = 30.0;

    struct Drag {
        song: Session,
        control: Control,
        values: Vec<f64>,
        start: f64,
        span: f64,
        total: f64,
    }

    impl Drag {
        fn play(&self) -> (Played, References) {
            let frames = (self.total * RATE) as usize;
            let refs = references(&self.song, self.control, &self.values, self.start, self.span, frames);
            let played = play_drag_with(&self.song, self.control, &self.values, self.start, self.span, self.total, Delivery::WithTheMix, Clock::Frames);
            (played, refs)
        }

        fn drag_end(&self) -> usize {
            ((self.start + self.span) * RATE) as usize
        }
    }

    fn jump(place: Place) -> Drag {
        Drag { song: steady_saw(place), control: Control::saw_cutoff(place), values: vec![4000.0], start: 2.0, span: 0.0, total: 3.0 }
    }

    /// Sixty changes in a second, as a hand on a mouse gives.
    fn sweep_at(place: Place, changes: usize) -> Drag {
        Drag { song: steady_saw(place), control: Control::saw_cutoff(place), values: sweep(1000.0, 4000.0, changes), start: 2.0, span: 1.0, total: 4.0 }
    }

    fn assert_heard_at_once(place: Place) {
        let drag = jump(place);
        let (played, refs) = drag.play();
        let m = measure(&played, &refs.before, &refs.after, &refs.ideal, drag.drag_end());
        let heard = m.first_heard_ms.expect("the change is heard");
        assert!(heard <= HEARD_MS, "{place:?}: the change is heard after {heard} ms");
        let settled = m.settled_ms.expect("the output reaches the final value");
        assert!(settled <= HEARD_MS + 20.0, "{place:?}: the output reaches the final value after {settled} ms");
    }

    /// The drag is as smooth as the same sweep written as an automation
    /// curve, never goes silent, never goes back to the old sound, and ends
    /// on the sound of the last value.
    fn assert_smooth(place: Place, changes: usize) {
        let drag = sweep_at(place, changes);
        let (played, refs) = drag.play();
        let m = measure(&played, &refs.before, &refs.after, &refs.ideal, drag.drag_end());
        let (from, to) = ((drag.start * RATE) as usize, drag.drag_end() + RATE as usize / 2);
        let (curve_step, curve_corner) = (largest_step(&refs.ideal, from, to), largest_corner(&refs.ideal, from, to));
        assert!(m.step <= curve_step * 1.1, "{place:?}, {changes} changes: largest step {} against {curve_step} for the curve", m.step);
        assert!(m.corner <= curve_corner * 1.1, "{place:?}, {changes} changes: largest corner {} against {curve_corner} for the curve", m.corner);
        assert_eq!((m.underruns, m.silent_windows), (0, 0), "{place:?}, {changes} changes: the output goes silent");
        assert_eq!(m.back_to_old, 0, "{place:?}, {changes} changes: the output goes back to the old sound");
        let settled = m.settled_ms.expect("the output reaches the final value");
        assert!(settled <= HEARD_MS + 20.0, "{place:?}, {changes} changes: the last value is heard after {settled} ms");
        let tail = drag.drag_end() + (RATE * 0.1) as usize;
        let off = (tail..played.out.len() / 2)
            .flat_map(|i| (0..2).map(move |c| 2 * i + c))
            .map(|i| (played.out[i] - refs.after[i]).abs())
            .fold(0.0f32, f32::max);
        assert!(off < 1e-3, "{place:?}, {changes} changes: after the drag, the output is {off} off a render with the last value");
    }

    fn assert_drag_heard_at_once(name: &str, song: Session, control: Control, value: f64) {
        let drag = Drag { song, control, values: vec![value], start: 2.0, span: 0.0, total: 3.0 };
        let (played, refs) = drag.play();
        let m = measure(&played, &refs.before, &refs.after, &refs.after, drag.drag_end());
        let heard = m.first_heard_ms.unwrap_or_else(|| panic!("{name}: the change is not heard while the song plays"));
        assert!(heard <= HEARD_MS, "{name}: the change is heard after {heard} ms");
        let settled = m.settled_ms.unwrap_or_else(|| panic!("{name}: the output never reaches the final value"));
        assert!(settled <= HEARD_MS + 20.0, "{name}: the output reaches the final value after {settled} ms");
    }

    #[test]
    fn an_effect_of_a_track_a_duck_lowers_is_heard_at_once() {
        assert_drag_heard_at_once("ducked track", ducked_song(), Control { effect: track_effect(2, 0), param: 0 }, 3000.0);
    }

    #[test]
    fn an_effect_of_the_track_that_triggers_a_duck_is_heard_at_once() {
        assert_drag_heard_at_once("duck trigger", ducked_song(), Control { effect: track_effect(1, 0), param: 0 }, 60.0);
    }

    #[test]
    fn an_effect_of_a_chord_track_is_heard_at_once() {
        assert_drag_heard_at_once("chord track", chord_song(), Control { effect: track_effect(1, 0), param: 0 }, 3000.0);
    }

    #[test]
    fn an_effect_in_a_song_with_a_tempo_change_is_heard_at_once() {
        assert_drag_heard_at_once("tempo change", tempo_song(), Control { effect: track_effect(1, 0), param: 0 }, 3000.0);
    }

    fn spec(json: serde_json::Value) -> EffectSpec {
        serde_json::from_value(json).unwrap()
    }

    /// Hand `edited` to the playing `song` at 2 s as the app hands over a
    /// song edit. The edit is heard within [`HEARD_MS`] when `at_once`, and
    /// at all otherwise. The output turns no corner sharper than the song
    /// turns before or after the edit, and never stops.
    fn assert_swapped_without_a_click(name: &str, song: &Session, edited: &Session, at_once: bool) {
        assert_handed_over_without_a_click(name, song, edited, at_once, Delivery::EachChange);
    }

    fn assert_handed_over_without_a_click(name: &str, song: &Session, edited: &Session, at_once: bool, delivery: Delivery) {
        let (at, total) = (2.0, 3.0);
        let frames = (total * RATE) as usize;
        let (before, after) = (bounce(song, frames), bounce(edited, frames));
        let played = play_edits(song, vec![(at, edited.clone())], total, delivery, Clock::Frames);
        let edit = played.edits[0] as usize;
        let (heard, _) = heard_and_settled(&played.out, &before, &after, edit);
        let heard = heard.unwrap_or_else(|| panic!("{name}: the edit is not heard"));
        if at_once {
            assert!(heard <= HEARD_MS, "{name}: the edit is heard after {heard} ms");
        }
        let window = (edit - DEVICE_FRAMES, frames.min(edit + RATE as usize / 2));
        let corner = largest_corner(&played.out, window.0, window.1);
        let calm = largest_corner(&before, window.0, window.1).max(largest_corner(&after, window.0, window.1));
        assert!(corner <= calm * 1.25, "{name}: a corner of {corner}, the song turns at most {calm}");
        assert_eq!((played.underruns, measure(&played, &before, &after, &after, edit).silent_windows), (0, 0), "{name}: the output stops");
    }

    /// A pluck on every beat of the first bar through a low-pass and a long
    /// reverb, then the reverb's tail.
    fn tail_song() -> Session {
        let notes: Vec<serde_json::Value> =
            (0..4).map(|b| serde_json::json!({ "pitch": 57, "start_beats": b as f64, "length_beats": 0.5, "velocity": 0.9 })).collect();
        let mut t = track(1, "saw(@pitch) -> adsr(0.004, 0.1, 0.5, 0.05)", serde_json::Value::Array(notes));
        t.clips[0].length_bars = 2.0;
        t.effects = vec![lpf(2000.0), spec(serde_json::json!({ "kind": "reverb", "params": [0.9, 0.3, 0.6] }))];
        session(vec![t])
    }

    #[test]
    fn removing_an_effect_while_a_reverb_after_it_rings_keeps_the_tail() {
        let song = tail_song();
        let mut edited = song.clone();
        edited.tracks[0].effects.remove(0);
        let (at, total) = (2.5, 3.5);
        let frames = (total * RATE) as usize;
        let before = bounce(&song, frames);
        let played = play_edits(&song, vec![(at, edited)], total, Delivery::EachChange, Clock::Frames);
        let edit = played.edits[0] as usize;
        let tail = edit * 2..frames * 2;
        let ringing = rms(&before[tail.clone()]);
        assert!(ringing > 1e-3, "the reverb still rings when the low-pass goes: {ringing}");
        let diff: Vec<f32> = played.out[tail.clone()].iter().zip(&before[tail]).map(|(a, b)| a - b).collect();
        let off = rms(&diff) / ringing;
        assert!(off < 0.02, "the tail after the edit is {:.1} % off the tail with no edit", off * 100.0);
    }

    #[test]
    fn effects_added_removed_reordered_or_replaced_while_playing_are_heard_at_once_without_a_click() {
        let base = plucked_saw(vec![spec(serde_json::json!({ "kind": "drive", "params": [0.6, 1.0] })), lpf(2000.0)]);
        let edit = |change: &dyn Fn(&mut Session)| {
            let mut s = base.clone();
            change(&mut s);
            s
        };
        let cases: Vec<(&str, Session)> = vec![
            ("add an effect", edit(&|s| s.tracks[0].effects.push(spec(serde_json::json!({ "kind": "reverb", "params": [0.6, 0.4, 0.4] }))))),
            ("remove an effect", edit(&|s| { s.tracks[0].effects.remove(0); })),
            ("reorder two effects", edit(&|s| s.tracks[0].effects.swap(0, 1))),
            ("replace an effect", edit(&|s| s.tracks[0].effects[1] = spec(serde_json::json!({ "kind": "hpf", "params": [800.0, 0.2] })))),
            ("switch an effect off", edit(&|s| s.tracks[0].effects[0].enabled = false)),
        ];
        for (name, edited) in cases {
            assert_swapped_without_a_click(name, &base, &edited, true);
        }
    }

    /// The switch of an effect reaches the playing song with the mixer
    /// settings, as a moved control does, also for a track's last effect.
    #[test]
    fn an_effect_switched_off_or_on_is_heard_at_once_without_a_click() {
        for kind in ["lpf", "reverb", "drive"] {
            let m = catalogue_moves().into_iter().find(|m| m.kind == kind).unwrap();
            let on = plucked_saw(vec![EffectSpec { kind: m.kind.clone(), params: m.params.clone(), ..Default::default() }]);
            let mut off = on.clone();
            off.tracks[0].effects[0].enabled = false;
            assert_handed_over_without_a_click(&format!("{kind} switched off"), &on, &off, true, Delivery::WithTheMix);
            assert_handed_over_without_a_click(&format!("{kind} switched on"), &off, &on, true, Delivery::WithTheMix);
        }
    }

    #[test]
    fn buses_sends_and_ducks_added_or_removed_while_playing_are_heard_at_once_without_a_click() {
        let mut base = plucked_saw(vec![lpf(3000.0)]);
        let mut other = track(2, "triangle(@pitch)", serde_json::json!([{ "pitch": 64, "start_beats": 0.0, "length_beats": 32.0, "velocity": 0.6 }]));
        other.clips[0].length_bars = 8.0;
        base.tracks.push(other);
        base.buses = serde_json::from_value(serde_json::json!([{ "id": 5, "name": "space", "inputs": [], "effects": [{ "kind": "lpf", "params": [1500.0, 0.2] }] }])).unwrap();
        let edit = |change: &dyn Fn(&mut Session)| {
            let mut s = base.clone();
            change(&mut s);
            s
        };
        let with_bus = edit(&|s| s.buses.push(serde_json::from_value(serde_json::json!({ "id": 6, "name": "grit", "inputs": [2], "effects": [{ "kind": "drive", "params": [0.7, 1.0] }] })).unwrap()));
        let with_send = edit(&|s| s.tracks[0].sends = serde_json::from_value(serde_json::json!([{ "bus": "space" }])).unwrap());
        let with_duck = edit(&|s| {
            s.ducks = serde_json::from_value(serde_json::json!([{ "trigger": "t_1", "target": "t_2", "amount_db": -12.0, "attack_ms": 5.0, "release_ms": 120.0 }])).unwrap()
        });
        for (name, song, edited) in [
            ("add a bus", &base, &with_bus),
            ("remove a bus", &with_bus, &base),
            ("add a send", &base, &with_send),
            ("remove a send", &with_send, &base),
            ("add a duck", &base, &with_duck),
            ("remove a duck", &with_duck, &base),
        ] {
            assert_swapped_without_a_click(name, song, edited, true);
        }
    }

    #[test]
    fn a_track_added_or_removed_while_playing_comes_in_or_goes_without_a_click() {
        let base = plucked_saw(vec![lpf(3000.0)]);
        let mut two = base.clone();
        let mut other = track(2, "triangle(@pitch)", serde_json::json!([{ "pitch": 64, "start_beats": 0.0, "length_beats": 32.0, "velocity": 0.6 }]));
        other.clips[0].length_bars = 8.0;
        two.tracks.push(other);
        assert_swapped_without_a_click("add a track", &base, &two, false);
        assert_swapped_without_a_click("remove a track", &two, &base, true);
    }

    /// An LFO effect that runs at another rate after a move plays from
    /// another phase than a render made with that rate. Its sound is the
    /// same, so it is compared by level and brightness, within 10 % (under
    /// 1 dB), which the phase alone moves over half a second.
    fn moves_an_lfo_rate(m: &CatalogueMove) -> bool {
        matches!((m.kind.as_str(), m.name.as_str()), ("chorus" | "doubler" | "tremolo" | "vibrato" | "flanger" | "phaser", "rate"))
    }

    /// How long a value takes to settle: the time a fresh render needs to
    /// forget the old value. Echoes and reverb tails take longest.
    fn settle_seconds(m: &CatalogueMove) -> f64 {
        match m.kind.as_str() {
            "delay" => 4.0,
            "reverb" => 2.5,
            "compress" => 2.0,
            _ => 1.0,
        }
    }

    fn rms(x: &[f32]) -> f64 {
        (x.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / x.len().max(1) as f64).sqrt()
    }

    /// Every value of every effect of the catalogue, moved while the song
    /// plays: the output never turns a sharper corner than the song does
    /// before or after the move, and once the old value has died away it is
    /// the sound of a render made with the new value.
    #[test]
    fn every_value_of_every_effect_moves_live_without_a_click_and_lands_on_the_new_sound() {
        let at = 1.0;
        let mut failures = Vec::new();
        for m in catalogue_moves() {
            let effect = EffectSpec { kind: m.kind.clone(), params: m.params.clone(), ..Default::default() };
            let song = plucked_saw(vec![effect]);
            let mut edited = song.clone();
            edited.tracks[0].effects[0].params[m.index] = m.to;
            let total = at + settle_seconds(&m) + 0.5;
            let frames = (total * RATE) as usize;
            let (before, after) = (bounce(&song, frames), bounce(&edited, frames));
            let played = play_edits(&song, vec![(at, edited)], total, Delivery::WithTheMix, Clock::Frames);
            let out = &played.out;
            let edit = played.edits[0] as usize;
            let label = format!("{} {} {} -> {}", m.kind, m.name, m.params[m.index], m.to);

            let window = edit.saturating_sub(DEVICE_FRAMES)..(edit + RATE as usize / 2).min(frames);
            let corner = largest_corner(out, window.start, window.end);
            let calm = largest_corner(&before, window.start, window.end).max(largest_corner(&after, window.start, window.end));
            if corner > calm * 1.25 + 1e-4 {
                failures.push(format!("{label}: a corner of {corner:.4}, the song turns at most {calm:.4}"));
            }
            if played.underruns > 0 {
                failures.push(format!("{label}: {} underruns", played.underruns));
            }

            let last = (frames - RATE as usize / 2) * 2..frames * 2;
            let (live, fresh) = (&out[last.clone()], &after[last]);
            if moves_an_lfo_rate(&m) {
                let slope = |x: &[f32]| x.chunks(2).collect::<Vec<_>>().windows(2).map(|w| (w[1][0] - w[0][0]) as f64).map(|d| d * d).sum::<f64>().sqrt();
                let (level, brightness) = (rms(live) / rms(fresh).max(1e-9), slope(live) / slope(fresh).max(1e-9));
                if (level - 1.0).abs() > 0.1 || (brightness - 1.0).abs() > 0.1 {
                    failures.push(format!("{label}: at the end, level x{level:.3} and brightness x{brightness:.3} of a fresh render"));
                }
            } else {
                let diff: Vec<f32> = live.iter().zip(fresh).map(|(a, b)| a - b).collect();
                let off = rms(&diff) / rms(fresh).max(1e-9);
                if off > 0.01 {
                    failures.push(format!("{label}: at the end, {:.1} % off a fresh render", off * 100.0));
                }
            }
        }
        assert!(failures.is_empty(), "{} of {} values:\n{}", failures.len(), catalogue_moves().len(), failures.join("\n"));
    }

    #[test]
    fn a_track_effect_change_is_heard_at_once() {
        assert_heard_at_once(Place::Track);
    }

    #[test]
    fn a_bus_effect_change_is_heard_at_once() {
        assert_heard_at_once(Place::Bus);
    }

    #[test]
    fn a_master_effect_change_is_heard_at_once() {
        assert_heard_at_once(Place::Master);
    }

    #[test]
    fn a_track_effect_drag_is_smooth_and_ends_on_the_last_value() {
        assert_smooth(Place::Track, 60);
    }

    #[test]
    fn a_bus_effect_drag_is_smooth_and_ends_on_the_last_value() {
        assert_smooth(Place::Bus, 60);
    }

    #[test]
    fn a_master_effect_drag_is_smooth_and_ends_on_the_last_value() {
        assert_smooth(Place::Master, 60);
    }

    /// A thousand changes in a second: several in one block of the mixer.
    #[test]
    fn a_drag_faster_than_the_mixer_blocks_is_smooth_and_the_last_value_wins() {
        for place in [Place::Track, Place::Bus, Place::Master] {
            assert_smooth(place, 1000);
        }
    }

    /// The demo song, seven tracks: one effect of the Arp moves.
    #[test]
    fn an_effect_of_one_track_of_the_demo_song_is_heard_at_once_without_a_click() {
        let control = Control { effect: |s| &mut s.tracks.iter_mut().find(|t| t.id == 5).unwrap().effects[0], param: 0 };
        let drag = Drag { song: crate::project::default_session(), control, values: vec![1500.0], start: 2.0, span: 0.0, total: 3.0 };
        let (played, refs) = drag.play();
        let m = measure(&played, &refs.before, &refs.after, &refs.after, drag.drag_end());
        let heard = m.first_heard_ms.expect("the change is heard");
        assert!(heard <= HEARD_MS, "the change is heard after {heard} ms");
        let (from, to) = ((drag.start * RATE) as usize, played.out.len() / 2);
        let (still, last) = (largest_corner(&refs.before, from, to), largest_corner(&refs.after, from, to));
        assert!(m.corner <= still.max(last) * 1.1, "largest corner {} against {still} before and {last} after", m.corner);
        // The Arp's delay and reverb come after the high-pass. Their echoes
        // of notes played before the change keep the old filter, as they do
        // in any mixer, so the output can sound like the old song between
        // two notes. Only gaps are counted here.
        assert_eq!((m.underruns, m.silent_windows), (0, 0));
    }

    /// An effect added to a bus while the song plays brings a new mix
    /// program. The new mixer fades in over the old one.
    #[test]
    fn an_effect_added_while_playing_comes_in_without_a_click() {
        let song = steady_saw(Place::Bus);
        let mut added = song.clone();
        added.buses[0].effects.push(serde_json::from_value(serde_json::json!({ "kind": "drive", "params": [2.0, 1.0] })).unwrap());
        let frames = (3.0 * RATE) as usize;
        let (before, after) = (bounce(&song, frames), bounce(&added, frames));
        let (mut player, mut cache) = super::super::tests::loaded_song(&song);
        let mut out = Vec::new();
        let mut buf = vec![0.0f32; DEVICE_FRAMES * 2];
        while out.len() < frames * 2 {
            if out.len() / 2 >= 2 * RATE as usize && out.len() / 2 < 2 * RATE as usize + DEVICE_FRAMES {
                let load = cache.prepare(&added, false, &std::env::temp_dir(), true, &mut |job| job(), Arc::new(|e| panic!("{e}"))).unwrap();
                assert!(load.mixer.is_some() && load.same_strips, "a new effect brings a new mixer for the same strips");
                player.load(load, &mut drop);
            }
            assert!(!player.render(&mut buf, None, &mut drop).underrun);
            out.extend_from_slice(&buf);
        }
        out.truncate(frames * 2);
        let from = 2 * RATE as usize - DEVICE_FRAMES;
        let corner = largest_corner(&out, from, frames);
        let (old, new) = (largest_corner(&before, from, frames), largest_corner(&after, from, frames));
        assert!(corner <= old.max(new) * 1.1, "largest corner {corner} against {old} before and {new} after");
        let heard = (from..frames).find(|&i| frame_differs(&out, &before, i)).expect("the drive is heard") - 2 * RATE as usize;
        assert!(ms(heard as u64) <= HEARD_MS, "the drive is heard after {} ms", ms(heard as u64));
    }

    /// A song keeps its master block as text when the block mixes a bus by
    /// name. A low-pass on the master plays after the block's compressor. A
    /// drag of its cutoff is heard at once, and playback lands on the bounce
    /// of the edited song.
    #[test]
    fn a_drag_of_a_master_effect_after_a_kept_master_block_is_heard_at_once_and_lands_on_the_bounce() {
        let mut song = crate::lace_import::import_lace_source(crate::mixdown::tests::BUS_MASTER_SONG, None).expect("the song imports");
        song.master_effects = vec![spec(serde_json::json!({ "kind": "lpf", "params": [3000.0, 0.1] }))];
        let mut edited = song.clone();
        edited.master_effects[0].params[0] = 300.0;
        let total = 3.0;
        let frames = (total * RATE) as usize;
        let (before, after) = (bounce(&song, frames), bounce(&edited, frames));
        let played = play_edits(&song, vec![(1.0, edited)], total, Delivery::WithTheMix, Clock::Frames);
        let edit = RATE as usize;
        let early = (0..edit).find(|&i| frame_differs(&played.out, &before, i));
        assert_eq!(early, None, "before the drag, playback is the bounce of the song");
        let heard = (edit..frames).find(|&i| frame_differs(&played.out, &before, i)).expect("the drag is heard") - edit;
        assert!(ms(heard as u64) <= HEARD_MS, "the drag is heard after {} ms", ms(heard as u64));
        let settled = (2.0 * RATE) as usize;
        let off = (settled..frames).filter(|&i| frame_differs(&played.out, &after, i)).count();
        assert_eq!(off, 0, "a second after the drag, {off} frames differ from the bounce of the edited song");
    }

    /// The importer reads `master { mix -> compress(…) -> limit(…) }` into
    /// the master rack. A drag of the compressor's threshold is heard at
    /// once, and playback lands on the bounce of the edited song.
    #[test]
    fn a_drag_of_a_master_effect_of_an_imported_song_is_heard_at_once_and_lands_on_the_bounce() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/fixtures/copper_sunrise.lace");
        let song = crate::lace_import::import_lace_file(&path).expect("the fixture imports");
        assert_eq!(song.master_effects[0].kind, "compress", "the master block is in the rack");
        let mut edited = song.clone();
        edited.master_effects[0].params[0] = -30.0;
        let total = 3.0;
        let frames = (total * RATE) as usize;
        let (before, after) = (bounce(&song, frames), bounce(&edited, frames));
        let played = play_edits(&song, vec![(1.0, edited)], total, Delivery::WithTheMix, Clock::Frames);
        let edit = RATE as usize;
        let early = (0..edit).find(|&i| frame_differs(&played.out, &before, i));
        assert_eq!(early, None, "before the drag, playback is the bounce of the song as imported");
        let heard = (edit..frames).find(|&i| frame_differs(&played.out, &before, i)).expect("the drag is heard") - edit;
        // The compressor's 10 ms attack comes after the glide to the new threshold.
        assert!(ms(heard as u64) <= 2.0 * HEARD_MS, "the drag is heard after {} ms", ms(heard as u64));
        let settled = (2.0 * RATE) as usize;
        let off = (settled..frames).filter(|&i| frame_differs(&played.out, &after, i)).count();
        assert_eq!(off, 0, "a second after the drag, {off} frames differ from the bounce of the edited song");
    }

    /// A person pulls the track's fader and the master fader down, then
    /// switches an effect off 100 ms later. The effect brings a new mixer,
    /// and both faders stay where the person left them.
    #[test]
    fn faders_stay_where_they_were_moved_when_an_effect_is_switched_off_right_after() {
        let song = plucked_saw(vec![lpf(2000.0), spec(serde_json::json!({ "kind": "drive", "params": [0.6, 1.0] }))]);
        let mut faded = song.clone();
        faded.tracks[0].volume = 0.2;
        faded.master_volume = 0.5;
        let mut switched = faded.clone();
        switched.tracks[0].effects[1].enabled = false;
        let total = 3.0;
        let frames = (total * RATE) as usize;
        let after = bounce(&switched, frames);
        let played = play_edits(&song, vec![(1.0, faded), (1.1, switched)], total, Delivery::WithTheMix, Clock::Frames);
        let settled = (1.6 * RATE) as usize;
        let off = (settled..frames).filter(|&i| frame_differs(&played.out, &after, i)).count();
        let level = |x: &[f32]| rms(&x[settled * 2..]);
        assert_eq!(off, 0, "half a second after the edits, playback is {:.2} times as loud as the bounce", level(&played.out) / level(&after));
    }

    /// A person moves a low-pass from 1000 Hz to 3000 Hz and back to
    /// 1000 Hz, the value of the song last handed over. The way back is
    /// heard at once, and the song ends on 1000 Hz.
    #[test]
    fn a_knob_moved_back_to_its_value_in_the_song_is_heard_at_once() {
        let song = steady_saw(Place::Track);
        let control = Control::saw_cutoff(Place::Track);
        let mut up = song.clone();
        control.set(&mut up, 3000.0);
        let total = 3.0;
        let frames = (total * RATE) as usize;
        let (before, after) = (bounce(&up, frames), bounce(&song, frames));
        let played = play_edits(&song, vec![(1.0, up), (1.5, song.clone())], total, Delivery::WithTheMix, Clock::Frames);
        let (heard, settled) = heard_and_settled(&played.out, &before, &after, played.edits[1] as usize);
        assert!(heard.is_some_and(|ms| ms <= HEARD_MS), "the way back is heard after {heard:?} ms");
        assert!(settled.is_some(), "the song ends on the value it was moved back to");
    }

    /// A switched-off effect added to a track with two echoing delays
    /// brings a new mixer that sounds as the playing one does. While it
    /// fades in, both mixers play every echo, so the output stays the song's.
    #[test]
    fn a_new_mixer_that_sounds_the_same_changes_nothing_while_it_fades_in() {
        let song = plucked_saw(vec![
            spec(serde_json::json!({ "kind": "delay", "params": [0.3, 0.5, 0.5, 0.0] })),
            spec(serde_json::json!({ "kind": "delay", "params": [1.7, 0.4, 0.4, 0.0] })),
        ]);
        let mut edited = song.clone();
        edited.tracks[0].effects.push(spec(serde_json::json!({ "kind": "reverb", "params": [0.6, 0.4, 0.4], "enabled": false })));
        let total = 3.0;
        let frames = (total * RATE) as usize;
        let before = bounce(&song, frames);
        let played = play_edits(&song, vec![(2.0, edited)], total, Delivery::WithTheMix, Clock::Frames);
        let largest = played.out.iter().zip(&before).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
        assert!(largest < 1e-5, "the output departs from the song by {largest}");
    }

    #[test]
    fn a_replay_from_the_start_equals_the_bounce() {
        let song = steady_saw(Place::Track);
        let frames = (2.0 * RATE) as usize;
        let bounce = bounce(&song, frames);
        let (mut player, _) = super::super::tests::loaded_song(&song);
        let mut first = super::super::tests::play_frames(&mut player, 333, frames);
        player.start_at(0, &mut drop);
        let second = super::super::tests::play_frames(&mut player, 333, frames);
        first.truncate(frames * 2);
        assert_eq!(first, bounce, "the first play equals the bounce");
        assert_eq!(second, bounce, "the second play equals the bounce");
    }
}

#[cfg(test)]
mod bench {
    use super::*;

    #[allow(clippy::too_many_arguments)]
    fn report(name: &str, song: &Session, control: Control, values: &[f64], start: f64, span: f64, delivery: Delivery) {
        let total = start + span + 3.0;
        let frames = (total * RATE) as usize;
        let refs = references(song, control, values, start, span, frames);
        let played = play_drag(song, control, values, start, span, total, delivery);
        let drag_end = ((start + span) * RATE) as usize;
        let m = measure(&played, &refs.before, &refs.after, &refs.ideal, drag_end);
        let (from, to) = ((start * RATE) as usize, frames.min(drag_end + RATE as usize));
        let steps = |x: &[f32]| (largest_step(x, from, to), largest_corner(x, from, to));
        let ((still_step, still_corner), (curve_step, curve_corner)) = (steps(&refs.before), steps(&refs.ideal));
        let mean = |d: &[Duration]| d.iter().map(|d| d.as_secs_f64() * 1000.0).sum::<f64>() / d.len().max(1) as f64;
        let most = |d: &[Duration]| d.iter().map(|d| d.as_secs_f64() * 1000.0).fold(0.0, f64::max);
        eprintln!("== {name}, at {start} s, {delivery:?}, {} changes over {span} s", played.edits.len());
        eprintln!("   first change heard after   {:?} ms", m.first_heard_ms.map(|v| v.round()));
        eprintln!("   last value settled after   {:?} ms", m.settled_ms.map(|v| v.round()));
        eprintln!("   back to the old sound      {} windows of 10 ms", m.back_to_old);
        eprintln!("   silent 6 ms windows        {}   underruns {}", m.silent_windows, m.underruns);
        eprintln!("   largest step               {:.4} (no edit {:.4}, automation {:.4})", m.step, still_step, curve_step);
        eprintln!("   largest corner             {:.4} (no edit {:.4}, automation {:.4})", m.corner, still_corner, curve_corner);
        eprintln!("   hand-over per change       mean {:.2} ms, max {:.2} ms", mean(&played.hand_over), most(&played.hand_over));
        eprintln!("   stem renders started       {}, at most {} at once", played.renders, played.most_renders_at_once);
        eprintln!("   renders busy after drag    {:?}", played.renders_done_after.map(|d| (d.as_secs_f64() * 1000.0).round()));
    }

    fn fx(json: serde_json::Value) -> EffectSpec {
        serde_json::from_value(json).unwrap()
    }

    /// How long an edit takes to be heard, through the mixer settings the app
    /// sends on every edit (frame clock), and through a swap of the song
    /// (real time, stems rendering on threads). Times in ms from the edit.
    fn timed(song: &Session, edited: &Session, at: f64, total: f64, swap: bool) -> String {
        let frames = (total * RATE) as usize;
        let (before, after) = (bounce(song, frames), bounce(edited, frames));
        if !differ_after(&before, &after, (at * RATE) as usize) {
            return "no change to hear".into();
        }
        let show = |played: Played| {
            let edit = played.edits[0] as usize;
            let (heard, settled) = heard_and_settled(&played.out, &before, &after, edit);
            let corner = largest_corner(&played.out, edit, frames.min(edit + RATE as usize));
            let calm = largest_corner(&before, edit, frames.min(edit + RATE as usize))
                .max(largest_corner(&after, edit, frames.min(edit + RATE as usize)));
            let f = |v: Option<f64>| v.map_or("never".to_string(), |v| format!("{v:.0}"));
            let hand_over = played.hand_over[0].as_secs_f64() * 1000.0;
            format!("heard {:>5}  settled {:>5}  corner x{:.2}  hand-over {hand_over:.1} ms", f(heard), f(settled), corner / calm.max(1e-9))
        };
        let mix = show(play_edits(song, vec![(at, edited.clone())], total, Delivery::WithTheMix, Clock::Frames));
        if !swap {
            return format!("mix: {mix}");
        }
        let swapped = show(play_edits(song, vec![(at, edited.clone())], total, Delivery::EachChange, Clock::RealTime));
        format!("mix: {mix} | swap: {swapped}")
    }

    /// Per case of the live-edit work, how long a change takes to be heard
    /// while the song plays. "never" means it waits for the next Play.
    /// `CARGO_PROFILE_DEV_DEBUG=0 cargo test -p lovelace-daw --lib measure_live_edits -- --ignored --nocapture --test-threads=1`
    /// Set `LIVE_EDITS=1`, `2` or `3` for one part only.
    #[test]
    #[ignore]
    fn measure_live_edits() {
        let part = std::env::var("LIVE_EDITS").ok();
        let wants = |p: &str| part.as_deref().is_none_or(|w| w == p);
        if wants("1") {
            eprintln!("== 1. effects of tracks the mixer did not run");
            let cases: Vec<(&str, Session, Control, f64)> = vec![
                ("ducked track, low-pass", ducked_song(), Control { effect: track_effect(2, 0), param: 0 }, 3000.0),
                ("duck trigger track, low-pass", ducked_song(), Control { effect: track_effect(1, 0), param: 0 }, 60.0),
                ("voice-lane chord, low-pass", chord_song(), Control { effect: track_effect(1, 0), param: 0 }, 3000.0),
                ("song with a tempo change, low-pass", tempo_song(), Control { effect: track_effect(1, 0), param: 0 }, 3000.0),
                ("demo Kick, clipper ceiling", crate::project::default_session(), Control { effect: track_effect(1, 0), param: 0 }, -4.0),
                ("demo Pad, high-pass", crate::project::default_session(), Control { effect: track_effect(3, 0), param: 0 }, 800.0),
            ];
            for (name, song, control, value) in cases {
                let mut edited = song.clone();
                control.set(&mut edited, value);
                eprintln!("{name:<40} {}", timed(&song, &edited, 5.0, 7.0, true));
            }
        }
        if wants("2") {
            eprintln!("== 2. every value of every effect, moved at 2 s");
            for m in catalogue_moves() {
                let effect = EffectSpec { kind: m.kind.clone(), params: m.params.clone(), ..Default::default() };
                let song = plucked_saw(vec![effect.clone()]);
                let mut edited = song.clone();
                edited.tracks[0].effects[0].params[m.index] = m.to;
                eprintln!("{:<12} {:<26} {:>9} -> {:<9} {}", m.kind, m.name, m.params[m.index], m.to, timed(&song, &edited, 2.0, 3.5, false));
            }
            let demo = crate::project::default_session();
            let pad_dip = Control { effect: |s| &mut s.tracks.iter_mut().find(|t| t.id == 3).unwrap().effects[1], param: 0 };
            report("demo song, Pad bell frequency, sweep", &demo, pad_dip, &sweep(350.0, 1400.0, 60), 2.0, 1.0, Delivery::WithTheMix);
            for kind in ["lpf", "reverb", "drive", "width"] {
                let m = catalogue_moves().into_iter().find(|m| m.kind == kind).unwrap();
                let song = plucked_saw(vec![EffectSpec { kind: m.kind.clone(), params: m.params.clone(), ..Default::default() }]);
                let mut edited = song.clone();
                edited.tracks[0].effects[0].enabled = false;
                eprintln!("{kind:<12} {:<26} {}", "switched off", timed(&song, &edited, 2.0, 3.5, false));
            }
        }
        if wants("3") {
            eprintln!("== 3. structural edits");
            let base = plucked_saw(vec![lpf(2000.0), fx(serde_json::json!({ "kind": "reverb", "params": [0.7, 0.4, 0.4] }))]);
            let mut two = base.clone();
            let mut other = track(2, "triangle(@pitch)", serde_json::json!([{ "pitch": 64, "start_beats": 0.0, "length_beats": 32.0, "velocity": 0.6 }]));
            other.clips[0].length_bars = 8.0;
            two.tracks.push(other);
            let mut with_bus = base.clone();
            with_bus.buses = serde_json::from_value(serde_json::json!([{ "id": 4, "name": "glue", "inputs": [1], "effects": [{ "kind": "drive", "params": [0.6, 1.0] }] }])).unwrap();
            let mut with_send = base.clone();
            with_send.buses = serde_json::from_value(serde_json::json!([{ "id": 5, "name": "space", "inputs": [], "effects": [{ "kind": "reverb", "params": [0.9, 0.3, 1.0] }] }])).unwrap();
            let mut sent = with_send.clone();
            sent.tracks[0].sends = serde_json::from_value(serde_json::json!([{ "bus": "space" }])).unwrap();
            let mut ducked = two.clone();
            ducked.ducks = serde_json::from_value(serde_json::json!([
                { "trigger": "t_1", "target": "t_2", "amount_db": -12.0, "attack_ms": 5.0, "release_ms": 120.0 }
            ]))
            .unwrap();
            let edit = |song: &Session, change: &dyn Fn(&mut Session)| {
                let mut s = song.clone();
                change(&mut s);
                s
            };
            let cases: Vec<(&str, Session, Session)> = vec![
                ("add an effect", base.clone(), edit(&base, &|s| s.tracks[0].effects.push(fx(serde_json::json!({ "kind": "drive", "params": [0.6, 1.0] }))))),
                ("remove the low-pass before the reverb", base.clone(), edit(&base, &|s| { s.tracks[0].effects.remove(0); })),
                ("reorder two effects", base.clone(), edit(&base, &|s| s.tracks[0].effects.swap(0, 1))),
                ("replace the low-pass by a high-pass", base.clone(), edit(&base, &|s| s.tracks[0].effects[0] = fx(serde_json::json!({ "kind": "hpf", "params": [800.0, 0.2] })))),
                ("add a track", base.clone(), two.clone()),
                ("remove a track", two.clone(), base.clone()),
                ("add a bus", base.clone(), with_bus.clone()),
                ("remove a bus", with_bus.clone(), base.clone()),
                ("add a send", with_send.clone(), sent.clone()),
                ("remove a send", sent.clone(), with_send.clone()),
                ("add a duck", two.clone(), ducked.clone()),
                ("remove a duck", ducked.clone(), two.clone()),
            ];
            for (name, song, edited) in cases {
                eprintln!("{name:<40} {}", timed(&song, &edited, 2.0, 3.5, true));
            }
        }
    }

    /// The audio callback's share of real time while the demo song plays.
    /// `CARGO_PROFILE_DEV_DEBUG=0 cargo test -p lovelace-daw --lib measure_demo_callback -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn measure_demo_callback() {
        let demo = crate::project::default_session();
        let (mut player, _) = super::super::tests::loaded_song(&demo);
        let frames = crate::mixdown::song_frames(&demo) as usize;
        let mut buf = vec![0.0f32; DEVICE_FRAMES * 2];
        let mut worst = Duration::ZERO;
        let begin = Instant::now();
        for _ in 0..frames / DEVICE_FRAMES {
            let t = Instant::now();
            player.render(&mut buf, None, &mut drop);
            worst = worst.max(t.elapsed());
        }
        let spent = begin.elapsed().as_secs_f64();
        let budget = DEVICE_FRAMES as f64 / RATE;
        eprintln!("demo callback: {:.2} % of real time, worst buffer {:.0} % of its time", spent / (frames as f64 / RATE) * 100.0, worst.as_secs_f64() / budget * 100.0);
    }

    /// Ten delays, four reverbs and a multiband compressor on five tracks
    /// and the master: a heavy state for a new mixer to take over.
    pub fn many_delays() -> Session {
        let mut tracks = Vec::new();
        for id in 1..=5u32 {
            let mut t = track(id, "saw(@pitch)", serde_json::json!([{ "pitch": 40 + id * 5, "start_beats": 0.0, "length_beats": 32.0, "velocity": 0.5 }]));
            t.clips[0].length_bars = 8.0;
            t.effects = vec![
                fx(serde_json::json!({ "kind": "delay", "params": [0.5, 0.4, 0.3, 0.0] })),
                fx(serde_json::json!({ "kind": "delay", "params": [0.75, 0.3, 0.2, 0.0] })),
            ];
            if id <= 4 {
                t.effects.push(fx(serde_json::json!({ "kind": "reverb", "params": [0.9, 0.3, 0.4] })));
            }
            tracks.push(t);
        }
        let mut s = session(tracks);
        let multiband = catalogue().into_iter().find(|e| e["kind"] == "multiband").expect("a multiband compressor");
        let params: Vec<f64> = multiband["params"].as_array().unwrap().iter().map(|p| p["default"].as_f64().unwrap()).collect();
        s.master_effects = vec![EffectSpec { kind: "multiband".into(), params, ..Default::default() }];
        s
    }

    /// The longest audio callback while a new mixer takes over from the
    /// playing one: the callback that receives it, and the ones that fade
    /// it in. Device buffers of 128 frames, which last 2.67 ms at 48 kHz.
    /// `CARGO_PROFILE_DEV_DEBUG=0 cargo test -p lovelace-daw --lib measure_swap_callback -- --ignored --nocapture --test-threads=1`
    #[test]
    #[ignore]
    fn measure_swap_callback() {
        const FRAMES: usize = 128;
        let budget_ms = FRAMES as f64 / 48_000.0 * 1000.0;
        let demo = crate::project::default_session();
        let mut demo_edit = demo.clone();
        let pad = demo_edit.tracks.iter_mut().find(|t| t.id == 3).expect("the demo's pad");
        pad.effects[0].enabled = !pad.effects[0].enabled;
        let heavy = many_delays();
        let mut heavy_edit = heavy.clone();
        heavy_edit.tracks[4].effects[1].enabled = false;
        for (name, song, edit) in [("demo song", demo, demo_edit), ("ten delays, four reverbs, a multiband", heavy, heavy_edit)] {
            let (mut player, mut cache) = super::super::tests::loaded_song(&song);
            let mut retired: Vec<Retired> = Vec::with_capacity(4096);
            let mut buf = vec![0.0f32; FRAMES * 2];
            let mut callback = |player: &mut LivePlayer, retired: &mut Vec<Retired>, load: Option<Load>| {
                let t = Instant::now();
                if let Some(load) = load {
                    player.load(load, &mut |r| retired.push(r));
                }
                player.render(&mut buf, None, &mut |r| retired.push(r));
                t.elapsed().as_secs_f64() * 1000.0
            };
            let steady = (0..(RATE as usize / FRAMES)).map(|_| callback(&mut player, &mut retired, None)).fold(0.0, f64::max);
            let mut worst = (0.0f64, 0.0f64);
            for _ in 0..5 {
                let load = cache.prepare(&edit, false, &std::env::temp_dir(), true, &mut |job| job(), Arc::new(|e| panic!("{e}"))).expect("prepare");
                assert!(load.mixer.is_some(), "{name}: the edit brings a new mixer");
                let receive = callback(&mut player, &mut retired, Some(load));
                let fade = (0..8).map(|_| callback(&mut player, &mut retired, None)).fold(0.0, f64::max);
                worst = (worst.0.max(receive), worst.1.max(fade));
                let back = cache.prepare(&song, false, &std::env::temp_dir(), true, &mut |job| job(), Arc::new(|e| panic!("{e}"))).expect("prepare");
                callback(&mut player, &mut retired, Some(back));
                for _ in 0..8 {
                    callback(&mut player, &mut retired, None);
                }
                retired.clear();
            }
            let share = |ms: f64| ms / budget_ms * 100.0;
            eprintln!("== {name}");
            eprintln!("   steady callback, longest   {:.3} ms, {:.0} % of a 128-frame buffer", steady, share(steady));
            eprintln!("   callback taking the mixer  {:.3} ms, {:.0} %", worst.0, share(worst.0));
            eprintln!("   callbacks of the fade      {:.3} ms, {:.0} %", worst.1, share(worst.1));
        }
    }

    /// `CARGO_PROFILE_DEV_DEBUG=0 cargo test -p lovelace-daw --lib measure_a_drag -- --ignored --nocapture --test-threads=1`
    #[test]
    #[ignore]
    fn measure_a_drag() {
        let sweep60 = sweep(1000.0, 4000.0, 60);
        for place in [Place::Track, Place::Bus, Place::Master] {
            let (song, control) = (steady_saw(place), Control::saw_cutoff(place));
            for start in [2.0, 12.0] {
                report(&format!("{place:?} low-pass on a saw, one jump"), &song, control, &[4000.0], start, 0.0, Delivery::EachChange);
            }
            report(&format!("{place:?} low-pass on a saw, sweep"), &song, control, &sweep60, 2.0, 1.0, Delivery::EachChange);
            report(&format!("{place:?} low-pass on a saw, sweep"), &song, control, &sweep60, 2.0, 1.0, Delivery::AfterTheDrag);
        }
        let demo = crate::project::default_session();
        eprintln!("demo song length {:.1} s", crate::mixdown::song_frames(&demo) as f64 / RATE);
        let arp_hpf = Control { effect: |s| &mut s.tracks.iter_mut().find(|t| t.id == 5).unwrap().effects[0], param: 0 };
        for start in [2.0, 20.0] {
            report("demo song, Arp high-pass, one jump", &demo, arp_hpf, &[1500.0], start, 0.0, Delivery::EachChange);
        }
        let sweep_arp = sweep(400.0, 1500.0, 60);
        for delivery in [Delivery::EachChange, Delivery::AfterTheDrag] {
            report("demo song, Arp high-pass, sweep", &demo, arp_hpf, &sweep_arp, 2.0, 1.0, delivery);
        }
    }
}
