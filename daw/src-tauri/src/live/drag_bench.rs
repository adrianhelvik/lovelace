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
    /// Every change is handed to the engine as it happens.
    EachChange,
    /// The app's rule for an effect edit: one swap 200 ms after the last
    /// change, and only while a loop plays.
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

/// Play `song` for `total` seconds in real time. From `start`, `values`
/// reach `control` over `span` seconds.
pub fn play_drag(song: &Session, control: Control, values: &[f64], start: f64, span: f64, total: f64, delivery: Delivery) -> Played {
    let base = std::env::temp_dir();
    let running = Arc::new(AtomicUsize::new(0));
    let most = Arc::new(AtomicUsize::new(0));
    let started = Arc::new(AtomicUsize::new(0));
    let handles = Arc::new(Mutex::new(Vec::new()));
    let mut spawn = {
        let (running, most, started, handles) = (running.clone(), most.clone(), started.clone(), handles.clone());
        move |job: Box<dyn FnOnce() + Send>| {
            started.fetch_add(1, Ordering::Relaxed);
            let (running, most) = (running.clone(), most.clone());
            let h = std::thread::spawn(move || {
                let now = running.fetch_add(1, Ordering::AcqRel) + 1;
                most.fetch_max(now, Ordering::AcqRel);
                job();
                running.fetch_sub(1, Ordering::AcqRel);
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

    // When each hand-over is due, in seconds of song time, and the value then.
    let due: Vec<(f64, f64)> = match delivery {
        Delivery::EachChange => values
            .iter()
            .enumerate()
            .map(|(i, v)| (start + span * i as f64 / (values.len() - 1).max(1) as f64, *v))
            .collect(),
        Delivery::AfterTheDrag => vec![(start + span + 0.2, *values.last().unwrap())],
    };

    let mut current = song.clone();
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
    while played.out.len() < (total * RATE) as usize * 2 {
        let at = Duration::from_secs_f64(played.out.len() as f64 / 2.0 / RATE);
        if let Some(wait) = at.checked_sub(begin.elapsed()) {
            std::thread::sleep(wait);
        }
        while next < due.len() && begin.elapsed().as_secs_f64() >= due[next].0 {
            control.set(&mut current, due[next].1);
            let t = Instant::now();
            let load = cache.prepare(&current, false, &base, true, &mut spawn, report.clone()).expect("prepare");
            player.load(load, &mut drop);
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
    for stem in stems {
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
    /// Share of the drag in which the output differs from the song with no
    /// edit.
    pub heard_during_drag: f64,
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
    let heard = (first..drag).filter(|&i| frame_differs(out, before, i)).count() as f64 / (drag - first) as f64;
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
        heard_during_drag: heard,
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
