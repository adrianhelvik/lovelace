//! Where each beat of a song sounds, in a song that changes tempo.
//!
//! A song starts at one tempo, and `tempo 98 at bar(8)` lines change it at
//! later beats. The map turns a beat of the song into the seconds and the
//! sample frame where it sounds, and a frame back into a beat. Tracks run
//! across a change, so every note, curve and track length goes through it.
//!
//! The map follows the rules of the DAW's own tempo map:
//! - A change at beat 0 sets the tempo the song starts with.
//! - When two changes fall on the same beat, the one listed last wins.
//! - Each stretch starts at the frame its start rounds to. Inside a stretch, a
//!   beat lands on the frame its offset from the stretch's start truncates
//!   to, as a section at one tempo places its notes.

/// A stretch of one tempo. It starts at `beat`, which sounds `seconds` into
/// the song, on frame `frame`.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Stretch {
    beat: f64,
    seconds: f64,
    frame: u64,
    bpm: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BeatMap {
    sample_rate: f64,
    /// Sorted by `beat`. The first stretch starts at beat 0, and there is
    /// always at least one.
    stretches: Vec<Stretch>,
}

/// A tempo the map can divide by. A tempo below 1 BPM counts as 1 BPM.
fn usable_bpm(bpm: f64) -> f64 {
    if bpm.is_finite() { bpm.max(1.0) } else { 1.0 }
}

impl BeatMap {
    /// The map of a song that starts at `bpm` and changes to each
    /// `(beat, bpm)` of `changes`, at `sample_rate` frames a second.
    pub fn new(sample_rate: f64, bpm: f64, changes: &[(f64, f64)]) -> Self {
        let mut by_beat: Vec<(f64, f64)> =
            changes.iter().filter(|(beat, _)| beat.is_finite()).map(|&(beat, bpm)| (beat.max(0.0), usable_bpm(bpm))).collect();
        // A stable sort keeps the listed order inside one beat.
        by_beat.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut stretches = vec![Stretch { beat: 0.0, seconds: 0.0, frame: 0, bpm: usable_bpm(bpm) }];
        for (beat, bpm) in by_beat {
            let last = *stretches.last().expect("the map always has a stretch");
            if beat == last.beat {
                stretches.last_mut().expect("the map always has a stretch").bpm = bpm;
                continue;
            }
            let length = (beat - last.beat) * 60.0 / last.bpm;
            let frame = last.frame + (length * sample_rate).round() as u64;
            stretches.push(Stretch { beat, seconds: last.seconds + length, frame, bpm });
        }
        Self { sample_rate, stretches }
    }

    fn stretch_at_beat(&self, beat: f64) -> Stretch {
        let index = self.stretches.partition_point(|s| s.beat <= beat);
        self.stretches[index.saturating_sub(1)]
    }

    /// Seconds from the start of the song to `beat`. Beats before the start
    /// count as the start.
    pub fn seconds_at(&self, beat: f64) -> f64 {
        let beat = beat.max(0.0);
        let stretch = self.stretch_at_beat(beat);
        stretch.seconds + (beat - stretch.beat) * 60.0 / stretch.bpm
    }

    /// Tempo and continuous beat at a soundtrack timestamp. Keep the fractional
    /// frame so a video renderer can sample between two audio samples.
    pub fn at_seconds(&self, seconds: f64) -> (f64, f64) {
        let seconds = seconds.max(0.0);
        let index = self.stretches.partition_point(|s| s.seconds <= seconds);
        let stretch = self.stretches[index.saturating_sub(1)];
        let beat = stretch.beat + (seconds - stretch.seconds) * stretch.bpm / 60.0;
        (stretch.bpm, beat)
    }

    /// The frame where `beat` sounds.
    pub fn frame_at(&self, beat: f64) -> u64 {
        let beat = beat.max(0.0);
        let stretch = self.stretch_at_beat(beat);
        stretch.frame + ((beat - stretch.beat) * 60.0 / stretch.bpm * self.sample_rate) as u64
    }

    /// The beat that sounds on `frame`.
    pub fn beat_at_frame(&self, frame: u64) -> f64 {
        let index = self.stretches.partition_point(|s| s.frame <= frame);
        let stretch = self.stretches[index.saturating_sub(1)];
        stretch.beat + (frame - stretch.frame) as f64 / self.sample_rate * stretch.bpm / 60.0
    }

    /// The frame `beats` after the beat that sounds on `frame`.
    pub fn frame_after(&self, frame: u64, beats: f64) -> u64 {
        self.frame_at(self.beat_at_frame(frame) + beats)
    }

    /// Each stretch as `(start beat, start frame, BPM)`, in time order.
    pub fn starts(&self) -> impl Iterator<Item = (f64, u64, f64)> + '_ {
        self.stretches.iter().map(|s| (s.beat, s.frame, s.bpm))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_song_without_changes_keeps_one_tempo() {
        let map = BeatMap::new(1000.0, 120.0, &[]);
        assert_eq!(map.seconds_at(8.0), 4.0);
        assert_eq!(map.frame_at(1.0), 500);
        assert_eq!(map.beat_at_frame(250), 0.5);
    }

    #[test]
    fn a_beat_after_a_change_counts_at_the_new_tempo() {
        // Four beats at 120 BPM take 2 seconds, then 60 BPM gives a second a beat.
        let map = BeatMap::new(1000.0, 120.0, &[(4.0, 60.0)]);
        assert_eq!(map.seconds_at(4.0), 2.0);
        assert_eq!(map.seconds_at(6.0), 4.0);
        assert_eq!(map.frame_at(6.0), 4000);
        assert_eq!(map.beat_at_frame(3000), 5.0);
        assert_eq!(map.frame_after(1000, 4.0), 4000);
    }

    #[test]
    fn the_last_of_two_changes_on_one_beat_wins_and_a_change_at_0_sets_the_start() {
        let map = BeatMap::new(1000.0, 120.0, &[(0.0, 60.0), (4.0, 90.0), (4.0, 120.0)]);
        assert_eq!(map.seconds_at(4.0), 4.0);
        assert_eq!(map.seconds_at(6.0), 5.0);
    }
}
