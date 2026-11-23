//! Where each beat of a song falls in time.
//!
//! A song starts at `Session.bpm` and can change tempo at whole bars
//! (`Session.tempo_changes`). The render places notes through those changes,
//! so every place that turns a beat into a sample position, or a sample
//! position back into a beat, must go through this map.
//!
//! The map follows the rules of the song text's `tempo 98 at bar(8)` lines,
//! which the engine plays through its own beat map:
//! - A beat is a bar times the song's starting meter numerator. A change of
//!   meter does not change how many beats a bar has.
//! - A change takes effect at its bar rounded to a whole bar.
//! - A change at bar 0 or earlier sets the tempo the song starts with.
//! - When two changes fall on the same bar, the one listed last wins.

use crate::session::{Session, TempoChange};

/// A stretch of constant tempo. It starts at `beat`, which sounds `seconds`
/// into the song, and runs at `bpm` until the next stretch starts.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Stretch {
    beat: f64,
    seconds: f64,
    bpm: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TempoMap {
    /// Sorted by `beat`. The first stretch starts at beat 0, and there is
    /// always at least one.
    stretches: Vec<Stretch>,
}

/// A tempo the map can divide by. A tempo below 1 BPM counts as 1 BPM.
fn usable_bpm(bpm: f64) -> f64 {
    if bpm.is_finite() { bpm.max(1.0) } else { 1.0 }
}

impl TempoMap {
    /// The map of a song that starts at `bpm`, has `beats_per_bar` beats in
    /// each bar, and changes tempo at `changes`.
    pub fn new(bpm: f64, beats_per_bar: f64, changes: &[TempoChange]) -> Self {
        let beats_per_bar = if beats_per_bar.is_finite() { beats_per_bar.max(1.0) } else { 1.0 };
        let mut by_bar: Vec<(f64, f64)> = changes
            .iter()
            .filter(|change| change.bar.is_finite())
            .map(|change| (change.bar.round().max(0.0), usable_bpm(change.bpm)))
            .collect();
        // A stable sort keeps the listed order inside one bar, so the last
        // change listed for a bar is the last one applied.
        by_bar.sort_by(|a, b| a.0.total_cmp(&b.0));

        let mut stretches = vec![Stretch { beat: 0.0, seconds: 0.0, bpm: usable_bpm(bpm) }];
        for (bar, bpm) in by_bar {
            let beat = bar * beats_per_bar;
            let last = *stretches.last().expect("the map always has a stretch");
            if beat == last.beat {
                stretches.last_mut().expect("the map always has a stretch").bpm = bpm;
                continue;
            }
            let seconds = last.seconds + (beat - last.beat) * 60.0 / last.bpm;
            stretches.push(Stretch { beat, seconds, bpm });
        }
        Self { stretches }
    }

    /// The map of the song `session` holds.
    pub fn of(session: &Session) -> Self {
        Self::new(session.bpm, session.time_signature.0 as f64, &session.tempo_changes)
    }

    /// Seconds from the start of the song to `beat`. Beats before the start
    /// count as the start.
    pub fn seconds_at(&self, beat: f64) -> f64 {
        let beat = beat.max(0.0);
        let index = self.stretches.partition_point(|stretch| stretch.beat <= beat);
        let stretch = self.stretches[index.saturating_sub(1)];
        stretch.seconds + (beat - stretch.beat) * 60.0 / stretch.bpm
    }

    /// The beat that sounds `seconds` into the song. Times before the start
    /// count as the start. The backend reports the playhead in samples, and
    /// the page turns them into beats. This is the rule it must follow.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn beat_at(&self, seconds: f64) -> f64 {
        let seconds = seconds.max(0.0);
        let index = self.stretches.partition_point(|stretch| stretch.seconds <= seconds);
        let stretch = self.stretches[index.saturating_sub(1)];
        stretch.beat + (seconds - stretch.seconds) * stretch.bpm / 60.0
    }

    /// The frame where each tempo starts, at `sample_rate`, and its BPM.
    pub fn starts(&self, sample_rate: u32) -> Vec<(u64, f64)> {
        self.stretches.iter().map(|s| ((s.seconds * sample_rate as f64).round() as u64, s.bpm)).collect()
    }

    /// The whole sample frame where `beat` sounds, at `sample_rate`.
    pub fn frame_at(&self, beat: f64, sample_rate: u32) -> usize {
        (self.seconds_at(beat) * sample_rate as f64).round() as usize
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn change(bar: f64, bpm: f64) -> TempoChange {
        TempoChange { bar, bpm, time_signature: None }
    }

    fn close(actual: f64, expected: f64) {
        assert!((actual - expected).abs() < 1e-9, "expected {expected}, got {actual}");
    }

    #[test]
    fn a_song_without_changes_keeps_one_tempo() {
        let map = TempoMap::new(120.0, 4.0, &[]);
        close(map.seconds_at(0.0), 0.0);
        close(map.seconds_at(8.0), 4.0);
        close(map.beat_at(4.0), 8.0);
        close(map.beat_at(0.25), 0.5);
    }

    #[test]
    fn one_change_slows_the_beats_after_it() {
        // 4/4 at 120 BPM, then 60 BPM from bar 2 (beat 8, 4 seconds in).
        let map = TempoMap::new(120.0, 4.0, &[change(2.0, 60.0)]);
        close(map.seconds_at(4.0), 2.0);
        close(map.seconds_at(12.0), 8.0);
        close(map.beat_at(2.0), 4.0);
        close(map.beat_at(8.0), 12.0);
    }

    #[test]
    fn a_position_exactly_at_a_change_is_where_the_old_tempo_ends() {
        let map = TempoMap::new(120.0, 4.0, &[change(2.0, 60.0)]);
        close(map.seconds_at(8.0), 4.0);
        close(map.beat_at(4.0), 8.0);
        // Just after the change, the new tempo runs: a quarter beat is a quarter second.
        close(map.seconds_at(8.25), 4.25);
        close(map.beat_at(4.25), 8.25);
    }

    #[test]
    fn several_changes_add_up_in_order() {
        // 3/4. 90 BPM for bar 0, 180 BPM for bars 1 to 2, 60 BPM from bar 3.
        let map = TempoMap::new(90.0, 3.0, &[change(3.0, 60.0), change(1.0, 180.0)]);
        close(map.seconds_at(3.0), 2.0);
        close(map.seconds_at(9.0), 4.0);
        close(map.seconds_at(10.0), 5.0);
        close(map.beat_at(2.0), 3.0);
        close(map.beat_at(3.0), 6.0);
        close(map.beat_at(4.0), 9.0);
        close(map.beat_at(6.5), 11.5);
    }

    #[test]
    fn beats_and_seconds_convert_back_to_the_same_place() {
        let map = TempoMap::new(137.0, 4.0, &[change(1.0, 71.0), change(5.0, 200.0), change(9.0, 95.5)]);
        for step in 0..200 {
            let beat = step as f64 * 0.37;
            close(map.beat_at(map.seconds_at(beat)), beat);
        }
    }

    #[test]
    fn a_change_takes_effect_at_its_bar_rounded_like_the_render() {
        let rounded = TempoMap::new(120.0, 4.0, &[change(2.0, 60.0)]);
        let fractional = TempoMap::new(120.0, 4.0, &[change(1.6, 60.0)]);
        assert_eq!(fractional, rounded);
    }

    #[test]
    fn a_change_at_bar_zero_sets_the_starting_tempo() {
        let map = TempoMap::new(120.0, 4.0, &[change(0.0, 60.0)]);
        close(map.seconds_at(4.0), 4.0);
    }

    #[test]
    fn the_last_listed_change_for_a_bar_wins() {
        let map = TempoMap::new(120.0, 4.0, &[change(1.0, 60.0), change(1.0, 240.0)]);
        close(map.seconds_at(8.0), 2.0 + 1.0);
    }

    #[test]
    fn positions_before_the_start_count_as_the_start() {
        let map = TempoMap::new(120.0, 4.0, &[change(1.0, 60.0)]);
        close(map.seconds_at(-3.0), 0.0);
        close(map.beat_at(-1.0), 0.0);
    }

    #[test]
    fn a_tempo_of_zero_plays_as_one_beat_per_minute() {
        let map = TempoMap::new(0.0, 4.0, &[]);
        close(map.seconds_at(1.0), 60.0);
        assert!(TempoMap::new(f64::NAN, 4.0, &[]).seconds_at(1.0).is_finite());
    }

    #[test]
    fn frames_round_to_the_nearest_whole_frame() {
        let map = TempoMap::new(120.0, 4.0, &[change(2.0, 60.0)]);
        assert_eq!(map.frame_at(12.0, 44_100), 8 * 44_100);
        // At 120 BPM a beat is half a second, so 2.6 frames of time is 5.2 / 44 100 beats.
        assert_eq!(map.frame_at(5.2 / 44_100.0, 44_100), 3);
        assert_eq!(map.frame_at(4.8 / 44_100.0, 44_100), 2);
    }
}
