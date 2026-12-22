//! One clock for the score, preview selections, shot timing and expressions.
//! The musical clock is continuous across cuts. Each shot keeps its local $t.

use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{anyhow, bail, Result};
use lovelace::audio::beat_map::BeatMap;
use lovelace::audition::{Passage, Position};
use lovelace::video::{VideoAudioBundle, VideoSection};
use strok_core::animate::{
    AudioFrameSignals, TempoPoint, TimeContext, TimeValue, TimelineClock, Transition,
};
use strok_core::dsl_parse::{parse_timeline_header, TimelineHeader};

use super::{load_audio_bundle, AnimateOptions};

pub(super) struct Soundtrack {
    pub path: Option<PathBuf>,
    pub bundle: Option<Arc<VideoAudioBundle>>,
    map: BeatMap,
    beats_per_bar: f64,
    pub timeline_clock: Arc<TimelineClock>,
}

impl Soundtrack {
    pub fn load(
        path: Option<PathBuf>,
        fps: f64,
        bpm: Option<f64>,
        opts: &AnimateOptions,
    ) -> Result<Self> {
        let path = opts.audio.clone().or(path);
        let bundle = match path.as_deref() {
            Some(file) => match &opts.audio_cache {
                Some(cache) => cache.load(file, fps, bpm)?,
                None => load_audio_bundle(file, fps, bpm)?,
            },
            None => None,
        };
        let (map, beats_per_bar) = if let Some(audio) = &bundle {
            (audio.beat_map(), audio.beats_per_bar)
        } else if let Some(bpm) = bpm {
            (BeatMap::new(44_100.0, bpm, &[]), 4.0)
        } else if let Some((map, beats_per_bar)) =
            opts.host_clock.as_ref().filter(|_| path.is_none())
        {
            if !beats_per_bar.is_finite() || *beats_per_bar <= 0.0 {
                bail!("host beats per bar must be greater than 0");
            }
            (map.clone(), *beats_per_bar)
        } else {
            (BeatMap::new(44_100.0, 120.0, &[]), 4.0)
        };
        let mut timeline_clock = match bpm {
            Some(bpm) => TimelineClock {
                beats_per_bar: 4.0,
                points: vec![TempoPoint {
                    beat: 0.0,
                    seconds: 0.0,
                    bpm,
                }],
                sections: Vec::new(),
            },
            None => clock_from_map(&map, beats_per_bar),
        };
        if let Some(bundle) = &bundle {
            let sections = bundle.sections.iter();
            timeline_clock.sections = sections.map(|s| (s.name.clone(), s.start_s)).collect();
        }
        Ok(Self {
            path,
            bundle,
            map,
            beats_per_bar,
            timeline_clock: Arc::new(timeline_clock),
        })
    }

    pub fn for_timeline(
        header: Option<&TimelineHeader>,
        file: Option<&Path>,
        fps: f64,
        opts: &AnimateOptions,
    ) -> Result<Self> {
        let base_dir = file
            .and_then(Path::parent)
            .unwrap_or_else(|| Path::new("."));
        let audio = header
            .and_then(|h| h.audio.as_ref())
            .map(|rel| base_dir.join(rel));
        Self::load(audio, fps, header.and_then(|h| h.bpm), opts)
    }

    pub fn score_clock(&self) -> TimelineClock {
        clock_from_map(&self.map, self.beats_per_bar)
    }

    pub fn timeline_context(&self, t: f64, duration: f64, fps: f64) -> TimeContext {
        TimeContext::at_seconds(t, duration, fps)
            .with_audio(self.signals_at(t))
            .with_timeline_clock(Arc::clone(&self.timeline_clock))
    }

    /// The time inside a shot that begins at `start`. Beats and the sections of
    /// the score are counted from there.
    pub fn shot_context(&self, start: f64, t: f64, duration: f64, fps: f64) -> TimeContext {
        let mut clock = TimelineClock::clone(&self.timeline_clock);
        let first = clock.beat_at(start);
        for point in &mut clock.points {
            point.beat -= first;
            point.seconds -= start;
        }
        for (_, begins) in &mut clock.sections {
            *begins -= start;
        }
        TimeContext::at_seconds(t, duration, fps)
            .with_audio(self.signals_at(start + t))
            .with_timeline_clock(Arc::new(clock))
    }

    pub fn timeline_duration(&self, header: Option<&TimelineHeader>) -> Option<f64> {
        header.map(|header| self.timeline_clock.seconds(header.duration))
    }

    pub fn sections(&self) -> &[VideoSection] {
        self.bundle.as_ref().map_or(&[], |b| &b.sections)
    }

    pub fn seconds(&self, position: Position) -> f64 {
        position.seconds(&self.map, self.beats_per_bar)
    }

    pub fn seconds_at(&self, position: Position) -> f64 {
        position.seconds(&self.map, self.beats_per_bar)
    }

    pub fn selection(&self, passage: &Passage, duration: f64) -> Result<Range<f64>> {
        let mut span = passage
            .resolve(&self.map, self.beats_per_bar, self.sections())
            .map_err(|e| anyhow!(e))?;
        if span.start >= duration || span.end > duration + 1e-6 {
            bail!(
                "passage {:.3}s..{:.3}s is outside the {:.3}s animation",
                span.start,
                span.end,
                duration
            );
        }
        span.end = span.end.min(duration);
        Ok(span)
    }

    /// Advance by a musical duration from an arbitrary point in the score.
    /// For an overlap ending at a cut, count backwards from that cut.
    fn offset(&self, t: f64, amount: TimeValue, direction: f64) -> f64 {
        let beats = match amount {
            TimeValue::Seconds(s) => return t + s * direction,
            TimeValue::Beats(b) => b,
            TimeValue::Bars(n) => n * self.beats_per_bar,
        };
        let (_, beat) = self.map.at_seconds(t);
        self.map.seconds_at(beat + beats * direction)
    }

    pub fn end(&self, start: f64, duration: TimeValue) -> f64 {
        self.offset(start, duration, 1.0)
    }

    pub fn overlap(&self, cut: f64, transition: &Transition) -> f64 {
        match *transition {
            Transition::Cut | Transition::Fade { .. } => 0.0,
            Transition::Crossfade { duration }
            | Transition::WipeLeft { duration }
            | Transition::WipeRight { duration } => cut - self.offset(cut, duration, -1.0),
        }
    }

    pub fn signals_at(&self, t: f64) -> Option<Arc<AudioFrameSignals>> {
        let (bpm, beat) = self.map.at_seconds(t);
        let mut signals = AudioFrameSignals {
            bpm,
            beat,
            bar: beat / self.beats_per_bar,
            beat_phase: beat.rem_euclid(1.0),
            ..Default::default()
        };
        if let Some(f) = self.bundle.as_ref().and_then(|b| b.sample_at(t)) {
            signals.rms = f.rms;
            signals.peak = f.peak;
            signals.bass = f.bass;
            signals.mid = f.mid;
            signals.high = f.high;
            signals.onset = f.onset;
            signals.stems = f.stems;
        }
        Some(Arc::new(signals))
    }

    pub fn musical_tag(&self, t: f64) -> Option<String> {
        self.bundle.as_ref()?;
        let (_, beat) = self.map.at_seconds(t);
        let bar = (beat / self.beats_per_bar).floor() as u64 + 1;
        let within = beat.rem_euclid(self.beats_per_bar).floor() as u64 + 1;
        Some(format!("B{bar}.{within}"))
    }
}

fn clock_from_map(map: &BeatMap, beats_per_bar: f64) -> TimelineClock {
    TimelineClock {
        beats_per_bar,
        points: map
            .starts()
            .map(|(beat, _, bpm)| TempoPoint {
                beat,
                seconds: map.seconds_at(beat),
                bpm,
            })
            .collect(),
        sections: Vec::new(),
    }
}

/// Resolve a standalone frame using the same clock as an animation export.
pub fn frame_time(source: &str, file: Option<&Path>, position: Position) -> Result<TimeContext> {
    let header = parse_timeline_header(source)?;
    let fps = header
        .as_ref()
        .and_then(|header| header.fps)
        .unwrap_or(30.0);
    let track = Soundtrack::for_timeline(header.as_ref(), file, fps, &AnimateOptions::default())?;
    let t = track.seconds(position);
    let duration = track.timeline_duration(header.as_ref()).unwrap_or(0.0);
    Ok(track.timeline_context(t, duration, fps))
}
