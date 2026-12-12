//! Pick a passage by musical position without editing the score. All positions
//! are absolute, counted from zero, just like `bar(0)` in a clip arrangement.

use std::ops::Range;
use std::path::Path;
use std::str::FromStr;

use crate::audio::beat_map::BeatMap;
use crate::{render_chunk_observed, source_to_chunk, AudioEngine, RenderConfig, RenderError};
use serde::{Deserialize, Serialize};

/// A named section resolved to wall-clock seconds and musical beats.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScoreSection {
    pub name: String,
    pub start_s: f64,
    pub end_s: f64,
    pub start_beat: f64,
    pub end_beat: f64,
    pub tempo: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Position {
    Seconds(f64),
    Beats(f64),
    Bars(f64),
}

impl FromStr for Position {
    type Err = String;

    fn from_str(raw: &str) -> Result<Self, Self::Err> {
        let s = raw.trim();
        let (number, unit): (_, fn(f64) -> Self) =
            if let Some(v) = s.strip_suffix("bars").or_else(|| s.strip_suffix("bar")) {
                (v, Self::Bars)
            } else if let Some(v) = s.strip_suffix("beats").or_else(|| s.strip_suffix("beat")) {
                (v, Self::Beats)
            } else if let Some(v) = s.strip_suffix("ms") {
                (v, |n| Self::Seconds(n / 1000.0))
            } else {
                (s.strip_suffix('s').unwrap_or(s), Self::Seconds)
            };
        number
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite() && *v >= 0.0)
            .map(unit)
            .ok_or_else(|| {
                format!("invalid position '{raw}' (expected e.g. 2bars, 3.5beats, 500ms or 1s)")
            })
    }
}

impl Position {
    pub fn seconds(self, map: &BeatMap, beats_per_bar: f64) -> f64 {
        match self {
            Self::Seconds(s) => s,
            Self::Beats(beats) => map.seconds_at(beats),
            Self::Bars(bars) => map.seconds_at(bars * beats_per_bar),
        }
    }
}

/// A half-open interval, or the first occurrence of a named song section.
#[derive(Debug, Clone, PartialEq)]
pub enum Passage {
    Range(Range<Position>),
    Section(String),
}

impl FromStr for Passage {
    type Err = String;

    fn from_str(raw: &str) -> Result<Self, Self::Err> {
        let (start, end) = raw
            .split_once("..")
            .ok_or_else(|| "expected START..END, for example 4bars..8bars".to_string())?;
        Ok(Self::Range(start.parse()?..end.parse()?))
    }
}

impl Passage {
    /// Resolve each endpoint independently. A tempo change inside a passage
    /// can make its second bar much longer than its first.
    pub fn resolve(
        &self,
        map: &BeatMap,
        beats_per_bar: f64,
        sections: &[ScoreSection],
    ) -> Result<Range<f64>, String> {
        let span = match self {
            Self::Range(range) => {
                range.start.seconds(map, beats_per_bar)..range.end.seconds(map, beats_per_bar)
            }
            Self::Section(name) => {
                let section = sections.iter().find(|s| s.name == *name).ok_or_else(|| {
                    if sections.is_empty() {
                        return "no named song sections available for --section".to_string();
                    }
                    let available = sections
                        .iter()
                        .map(|s| s.name.as_str())
                        .collect::<Vec<_>>()
                        .join(", ");
                    format!("unknown section '{name}' (available sections: {available})")
                })?;
                section.start_s..section.end_s
            }
        };
        if !span.start.is_finite()
            || !span.end.is_finite()
            || span.start < 0.0
            || span.end <= span.start
        {
            return Err("the passage must have a finite end after its start".into());
        }
        Ok(span)
    }

    pub(crate) fn frames(&self, engine: &AudioEngine) -> Result<Range<usize>, String> {
        let map = score_map(engine);
        let sections = score_sections(engine, &map);
        let span = self.resolve(&map, beats_per_bar(engine), &sections)?;
        let rate = engine.config.sample_rate;
        let frames = (span.start * rate).round() as usize..(span.end * rate).round() as usize;
        if frames.is_empty() || frames.end == usize::MAX {
            return Err("passage is outside the sample range or shorter than one sample".into());
        }
        Ok(frames)
    }
}

pub(crate) fn beats_per_bar(engine: &AudioEngine) -> f64 {
    let (numerator, denominator) = engine.time_sig;
    f64::from(numerator.max(1)) * 4.0 / f64::from(denominator.max(1))
}

/// The VM schedules either one global beat map or a sequence of sections
/// with their own tempos. Keep the scheduler's exact beat at each change.
pub(crate) fn score_map(engine: &AudioEngine) -> BeatMap {
    engine.beat_map().cloned().unwrap_or_else(|| {
        let changes = engine
            .named_sections
            .iter()
            .map(|s| (s.start_beat, s.tempo))
            .collect::<Vec<_>>();
        BeatMap::new(engine.config.sample_rate, engine.tempo, &changes)
    })
}

pub(crate) fn score_sections(engine: &AudioEngine, map: &BeatMap) -> Vec<ScoreSection> {
    let rate = engine.config.sample_rate;
    engine
        .named_sections
        .iter()
        .map(|s| ScoreSection {
            name: s.name.clone(),
            start_s: s.start_sample as f64 / rate,
            end_s: s.end_sample as f64 / rate,
            start_beat: map.beat_at_frame(s.start_sample),
            end_beat: map.beat_at_frame(s.end_sample),
            tempo: map.at_seconds(s.start_sample as f64 / rate).0,
        })
        .collect()
}

/// Temporary mixer and transport settings. Empty settings keep the score's mix.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Audition {
    pub passage: Option<Passage>,
    pub solo: Vec<String>,
    pub mute: Vec<String>,
}

impl Audition {
    /// Stream a selection. Run earlier blocks to prime filters, delays, voices
    /// and the master chain, then emit only the selected samples.
    pub fn render_file_to_blocks(
        &self,
        path: &Path,
        config: &RenderConfig,
        include_tail: bool,
        mut on_block: impl FnMut(&[f32]) -> bool,
    ) -> Result<(), RenderError> {
        let source = std::fs::read_to_string(path)?;
        let base = path.parent().map(Path::to_path_buf);
        let chunk = source_to_chunk(&source, base.clone())?;
        render_chunk_observed(
            &chunk,
            config,
            base,
            include_tail,
            self,
            &mut on_block,
            &mut |_| {},
        )
    }

    pub fn render_file(
        &self,
        path: &Path,
        config: &RenderConfig,
        include_tail: bool,
    ) -> Result<Vec<f32>, RenderError> {
        let mut samples = Vec::new();
        self.render_file_to_blocks(path, config, include_tail, |block| {
            samples.extend_from_slice(block);
            true
        })?;
        Ok(samples)
    }
}
