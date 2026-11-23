//! Mix and master analysis: measurements over rendered audio, the checks the
//! mixing and mastering books describe, and the range of advice they give.
//!
//! Everything here is a pure function over interleaved sample buffers, so it
//! can be tested on signals with known answers (see [`signals`]). Rendering a
//! song is the caller's job: the engine's command line renders `.lace` files,
//! and the DAW renders a session the way the app plays it.
//!
//! The report has numbers for the few decisions that have a number (loudness,
//! true peak, loudness range, crest factor, phase correlation, headroom, duck
//! depth). For the rest it runs the books' procedures: it compares the mix
//! with a reference track, folds it to mono, and shows which part sits in
//! which frequency range. It never scores taste. Each [`findings::Finding`]
//! gives the advice as the range the sources give, with the source, and says
//! what the check cannot judge.
//!
//! The JSON form of [`Report`] is described field by field in
//! `docs/analysis-report.md`.
//!
//! Modules:
//! - [`loudness`]: loudness and true peak after ITU-R BS.1770-4, loudness
//!   range after EBU Tech 3342.
//! - [`spectrum`]: long-term spectrum, bands, tilt, resonances.
//! - [`level`]: peaks, crest factor, DC offset, clipping, silence, noise floor.
//! - [`stereo`]: correlation, side and mid, mono fold-down, balance, low end.
//! - [`time`]: the same over time, per bar or per window, and per section.
//! - [`stems`]: per-stem levels, masking candidates, low end, ducking.
//! - [`reference`]: the mix against a loudness-matched reference.
//! - [`profiles`]: delivery targets, read from `profiles.json`.
//! - [`findings`]: the checks.
//! - [`text`]: the short report for a person.

pub mod cli;
pub mod findings;
pub mod gain;
pub mod level;
pub mod loudness;
pub mod profiles;
pub mod reference;
pub mod signals;
pub mod spectrum;
pub mod stems;
pub mod stereo;
pub mod text;
pub mod time;

use serde::{Deserialize, Serialize};

pub use findings::{Finding, Level};
pub use profiles::Profile;

/// Version of the JSON report. It changes when a field is renamed, removed
/// or changes meaning. New fields do not change it.
pub const SCHEMA_VERSION: u32 = 1;

/// A view of interleaved audio. One or two channels are analysed. With more
/// than two, the first two are taken as left and right.
#[derive(Clone, Copy, Debug)]
pub struct Audio<'a> {
    pub samples: &'a [f32],
    pub channels: usize,
    pub sample_rate: u32,
}

impl<'a> Audio<'a> {
    pub fn new(samples: &'a [f32], channels: usize, sample_rate: u32) -> Self {
        Self { samples, channels: channels.max(1), sample_rate: sample_rate.max(1) }
    }

    pub fn frames(&self) -> usize {
        self.samples.len() / self.channels
    }

    /// True with two or more channels.
    pub fn is_stereo(&self) -> bool {
        self.channels >= 2
    }

    /// Left and right of frame `i`. A mono buffer gives the same value twice.
    #[inline]
    pub fn frame(&self, i: usize) -> (f32, f32) {
        let at = i * self.channels;
        let l = self.samples[at];
        let r = if self.channels >= 2 { self.samples[at + 1] } else { l };
        (l, r)
    }

    pub fn duration_s(&self) -> f64 {
        self.frames() as f64 / self.sample_rate as f64
    }

    /// The frames from `start` to `end`, as a view of the same buffer.
    pub fn slice(&self, start: usize, end: usize) -> Audio<'a> {
        let end = end.min(self.frames());
        let start = start.min(end);
        Audio { samples: &self.samples[start * self.channels..end * self.channels], ..*self }
    }

    /// Interleaved stereo (two channels) of the first two channels, or of
    /// the one channel twice.
    pub fn to_stereo(&self) -> Vec<f32> {
        (0..self.frames()).flat_map(|i| {
            let (l, r) = self.frame(i);
            [l, r]
        }).collect()
    }
}

/// One of the seven named frequency ranges.
#[derive(Clone, Copy, Debug, Serialize, PartialEq)]
pub struct NamedRange {
    pub name: &'static str,
    pub low_hz: f64,
    pub high_hz: f64,
}

/// The seven named ranges, with their edges in hertz:
///
/// | range     | from   | to     |
/// |-----------|--------|--------|
/// | sub       | 20     | 60     |
/// | bass      | 60     | 250    |
/// | low mids  | 250    | 500    |
/// | mids      | 500    | 2000   |
/// | high mids | 2000   | 4000   |
/// | presence  | 4000   | 6000   |
/// | air       | 6000   | 20000  |
///
/// These are the edges in common engineering use. The books do not agree on
/// one split (iZotope's Tonal Balance Control, for one, uses four bands:
/// 20-250, 250-2k, 2k-8k, 8k-20k Hz).
pub const RANGES: [NamedRange; 7] = [
    NamedRange { name: "sub", low_hz: 20.0, high_hz: 60.0 },
    NamedRange { name: "bass", low_hz: 60.0, high_hz: 250.0 },
    NamedRange { name: "low mids", low_hz: 250.0, high_hz: 500.0 },
    NamedRange { name: "mids", low_hz: 500.0, high_hz: 2000.0 },
    NamedRange { name: "high mids", low_hz: 2000.0, high_hz: 4000.0 },
    NamedRange { name: "presence", low_hz: 4000.0, high_hz: 6000.0 },
    NamedRange { name: "air", low_hz: 6000.0, high_hz: 20000.0 },
];

/// Power to dB: `10 · log10(power)`. Zero is minus infinity.
pub fn power_db(power: f64) -> f64 {
    if power > 0.0 {
        10.0 * power.log10()
    } else {
        f64::NEG_INFINITY
    }
}

/// Amplitude to dB: `20 · log10(amplitude)`. Zero is minus infinity.
pub fn amplitude_db(amplitude: f64) -> f64 {
    loudness::amplitude_to_db(amplitude)
}

/// `Some(value)` rounded to two decimals for a finite value, `None` for an
/// infinite one. JSON has no infinity, so silence is `null`.
pub(crate) fn finite2(value: f64) -> Option<f64> {
    value.is_finite().then(|| spectrum::round2(value))
}

/// How the report cuts the song into stretches of time.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TimeGrid {
    /// One stretch per bar. `bar_starts_s` holds the start of every bar in
    /// seconds. The last bar ends at the next start, or at the end of the
    /// audio.
    Bars { bar_starts_s: Vec<f64> },
    /// Stretches of `seconds` each, from the start.
    Windows { seconds: f64 },
}

impl TimeGrid {
    /// Bars at a constant tempo, from the start.
    pub fn constant_tempo(bpm: f64, beats_per_bar: f64, duration_s: f64) -> Self {
        let bar = beats_per_bar * 60.0 / bpm.max(1.0);
        let count = (duration_s / bar).ceil().max(1.0) as usize;
        Self::Bars { bar_starts_s: (0..count).map(|i| i as f64 * bar).collect() }
    }
}

impl Default for TimeGrid {
    /// Windows of 3 s, the length of EBU short-term loudness.
    fn default() -> Self {
        Self::Windows { seconds: 3.0 }
    }
}

/// A named stretch of the song, such as a verse or a drop.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct SectionSpan {
    pub name: String,
    pub start_s: f64,
    pub end_s: f64,
}

/// Where a gain-reduction series was read.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum GainStage {
    /// The master chain.
    Master,
    /// A bus.
    Bus,
    /// One track.
    Track,
}

/// What kind of processor made a gain-reduction series.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum GainProcessor {
    Compressor,
    Limiter,
    /// A multiband compressor, measured as one processor (its largest band).
    Multiband,
    /// A clipper, which shaves peaks instead of turning the level down.
    Clipper,
}

/// The gain reduction of one compressor or limiter over time, as a caller
/// that can read it from the engine passes it in.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct GainReductionSeries {
    /// A label for the person reading the report, such as "master limiter".
    pub name: String,
    pub stage: GainStage,
    pub processor: GainProcessor,
    /// The track the processor sits on, for a track stage, as the caller's id.
    #[serde(default)]
    pub track_id: Option<u64>,
    /// Time between two values, in milliseconds.
    pub hop_ms: f64,
    /// Gain reduction in dB, one value per hop from the start of the song:
    /// the mean over the hop. Positive numbers: 3.0 means the processor
    /// turns the level down by 3 dB. A negative value is read as its size.
    pub values_db: Vec<f32>,
    /// The largest reduction within each hop, in dB, as long as `values_db`.
    /// A clipper cuts a few samples of a hit, so its hop mean is far under
    /// its largest cut. Empty when the caller has only the means.
    #[serde(default)]
    pub peak_values_db: Vec<f32>,
}

/// A stem: one part of the mix, rendered on its own.
#[derive(Clone, Copy, Debug)]
pub struct Stem<'a> {
    pub name: &'a str,
    /// The caller's id for the part, such as a DAW track id. It is passed
    /// through to the report so a finding can point back at the track.
    pub track_id: Option<u64>,
    pub audio: Audio<'a>,
}

/// A duck to measure: `target` is turned down when `trigger` plays.
#[derive(Clone, Copy, Debug)]
pub struct DuckInput<'a> {
    /// The name of the ducked stem, as in [`Stem::name`].
    pub target: &'a str,
    /// The name of the stem that triggers the duck.
    pub trigger: &'a str,
    /// The target rendered without the duck, the same length as the stem.
    /// With it, the depth is read as the ratio of the two, which is exact.
    /// Without it, the depth is read from the target's own level, which also
    /// moves with the music.
    pub unducked: Option<Audio<'a>>,
    /// The trigger's audio when it is not one of the stems, such as one pad
    /// of a kit. `None` reads the stem called `trigger`.
    pub trigger_audio: Option<Audio<'a>>,
    /// The id of the track the trigger belongs to, when it is not a stem.
    pub trigger_track_id: Option<u64>,
}

/// Everything the analysis reads.
#[derive(Clone, Debug)]
pub struct Input<'a> {
    pub mix: Audio<'a>,
    pub stems: Vec<Stem<'a>>,
    pub ducks: Vec<DuckInput<'a>>,
    pub reference: Option<Audio<'a>>,
    pub gain_reduction: Vec<GainReductionSeries>,
}

impl<'a> Input<'a> {
    /// The mix alone.
    pub fn mix(mix: Audio<'a>) -> Self {
        Self { mix, stems: Vec::new(), ducks: Vec::new(), reference: None, gain_reduction: Vec::new() }
    }
}

/// How to analyse.
#[derive(Clone, Debug)]
pub struct Options {
    /// The delivery target the loudness, peak and tone checks use.
    pub profile: Profile,
    /// Below this frequency the low end's width is measured. The sources do
    /// not agree on one value: secondary sources give 80 to 175 Hz.
    pub low_end_crossover_hz: f64,
    pub grid: TimeGrid,
    pub sections: Vec<SectionSpan>,
    /// How far a narrow peak must stand above the spectrum around it to be
    /// listed as a resonance, in dB.
    pub resonance_threshold_db: f64,
}

/// The default low-end crossover.
pub const DEFAULT_LOW_END_CROSSOVER_HZ: f64 = 120.0;
/// The default resonance threshold.
pub const DEFAULT_RESONANCE_THRESHOLD_DB: f64 = 10.0;

impl Default for Options {
    fn default() -> Self {
        Self {
            profile: profiles::by_id("streaming").expect("the streaming profile exists"),
            low_end_crossover_hz: DEFAULT_LOW_END_CROSSOVER_HZ,
            grid: TimeGrid::default(),
            sections: Vec::new(),
            resonance_threshold_db: DEFAULT_RESONANCE_THRESHOLD_DB,
        }
    }
}

/// What was analysed.
#[derive(Clone, Debug, Serialize)]
pub struct InputInfo {
    pub sample_rate_hz: u32,
    pub channels: usize,
    pub frames: usize,
    pub duration_s: f64,
}

/// The profile the checks used.
#[derive(Clone, Debug, Serialize)]
pub struct ProfileInfo {
    pub id: String,
    pub name: String,
}

/// The full report. See `docs/analysis-report.md`.
#[derive(Clone, Debug, Serialize)]
pub struct Report {
    pub schema_version: u32,
    pub input: InputInfo,
    pub profile: ProfileInfo,
    /// The checks, problems first, then checks, then notes.
    pub findings: Vec<Finding>,
    pub level: level::LevelReport,
    pub tone: ToneReport,
    /// `null` for a mono buffer.
    pub stereo: Option<stereo::StereoReport>,
    pub over_time: time::OverTimeReport,
    pub dynamics: level::DynamicsReport,
    pub gain_reduction: Vec<findings::GainReductionSummary>,
    /// `null` when no stems were given.
    pub stems: Option<stems::StemReport>,
    /// `null` when no reference was given.
    pub reference: Option<reference::ReferenceComparison>,
}

/// The tone of the mix.
#[derive(Clone, Debug, Serialize)]
pub struct ToneReport {
    pub third_octaves: Vec<spectrum::BandLevel>,
    pub ranges: Vec<spectrum::RangeLevel>,
    /// See [`spectrum::tilt_db_per_octave`]: pink noise reads 0, white noise
    /// +3.01.
    pub tilt_db_per_octave: Option<f64>,
    /// The same slope in power per hertz: pink noise reads -3.01, white 0.
    pub tilt_per_hz_db_per_octave: Option<f64>,
    pub tilt_fit_low_hz: f64,
    pub tilt_fit_high_hz: f64,
    /// Power-weighted mean frequency from 20 Hz to 20 kHz.
    pub spectral_centroid_hz: Option<f64>,
    pub target: profiles::TargetDeviation,
    pub resonance_threshold_db: f64,
    pub resonances: Vec<spectrum::Resonance>,
}

fn tone_report(spectrum: &spectrum::Spectrum, options: &Options) -> ToneReport {
    let third_octaves = spectrum::third_octaves(spectrum);
    let tilt = spectrum::tilt_db_per_octave(&third_octaves);
    ToneReport {
        target: profiles::target_deviation(&options.profile.tonal_target, &third_octaves),
        ranges: spectrum::range_levels(spectrum),
        tilt_db_per_octave: tilt.and_then(finite2),
        tilt_per_hz_db_per_octave: tilt.and_then(|t| finite2(t - 10.0 * 2f64.log10())),
        tilt_fit_low_hz: spectrum::TILT_FIT_LOW_HZ,
        tilt_fit_high_hz: spectrum::TILT_FIT_HIGH_HZ,
        spectral_centroid_hz: spectrum.centroid_hz().and_then(finite2),
        resonance_threshold_db: options.resonance_threshold_db,
        resonances: spectrum::resonances(spectrum, options.resonance_threshold_db, 10),
        third_octaves,
    }
}

/// Analyses the mix, and the stems, ducks, reference and gain reduction when
/// they are given.
pub fn analyze(input: &Input, options: &Options) -> Report {
    let mix = input.mix;
    let (spectrum, level, stereo_report, over_time, dynamics) = std::thread::scope(|scope| {
        let spectrum = scope.spawn(|| spectrum::Spectrum::of(&mix));
        let level = scope.spawn(|| level::level_report(&mix));
        let over_time = scope.spawn(|| time::over_time(&mix, &options.grid, &options.sections));
        let dynamics = scope.spawn(|| level::dynamics_report(&mix));
        let spectrum = spectrum.join().expect("spectrum");
        let stereo_report = mix.is_stereo().then(|| stereo::stereo_report(&mix, &spectrum, options.low_end_crossover_hz));
        (
            spectrum,
            level.join().expect("level"),
            stereo_report,
            over_time.join().expect("over time"),
            dynamics.join().expect("dynamics"),
        )
    });
    let tone = tone_report(&spectrum, options);
    let stems = (!input.stems.is_empty()).then(|| stems::stem_report(&mix, &level, &input.stems, &input.ducks));
    let reference = input.reference.map(|reference| {
        reference::compare(&mix, &spectrum, &level, stereo_report.as_ref(), &dynamics, &reference, options)
    });
    let gain_reduction: Vec<_> = input.gain_reduction.iter().map(findings::summarize_gain_reduction).collect();

    let mut report = Report {
        schema_version: SCHEMA_VERSION,
        input: InputInfo {
            sample_rate_hz: mix.sample_rate,
            channels: mix.channels,
            frames: mix.frames(),
            duration_s: spectrum::round2(mix.duration_s()),
        },
        profile: ProfileInfo { id: options.profile.id.clone(), name: options.profile.name.clone() },
        findings: Vec::new(),
        level,
        tone,
        stereo: stereo_report,
        over_time,
        dynamics,
        gain_reduction,
        stems,
        reference,
    };
    report.findings = findings::check(&report, options);
    report
}
