//! Revoice a live mono stream with the pressure-driven instrument.
//!
//! [`PreparedVoice::new`] measures the instrument on a grid of pitches,
//! vowel shapes and jet positions. Only band energies and levels survive
//! this preparation. A [`Revoicer`] follows the input with a sequence of
//! physical gestures. An optional correction pass plays a few variations
//! and estimates which small movement will bring the sound closer.
//!
//! Alternatively, [`MovementModel`] maps short windows of sound to physical
//! targets with a trained controller. Both approaches use the same stream
//! protocol and the same pressure-driven renderer.
//!
//! Each completed [`Frame`] contains both the movement and the aligned
//! synthesized sound. The [`Renderer`] has no access to the microphone,
//! a learned model or a recording. Pitch changes follow estimation.
//! Optional frication feedback uses upper-band levels from the final
//! output and can adjust the jet gain after a pitch change.
//!
//! ```no_run
//! use lovelace_vocal::synthesis::revoice::{PreparedVoice, HOP};
//!
//! // Prepare once, off the audio thread. Use a separate stream per take.
//! let instrument = PreparedVoice::new(None)?;
//! let mut stream = instrument.stream(2)?;
//! let mut audio = Vec::new();
//! for hop in [[0.0; HOP]; 100] {
//!     if let Some(frame) = stream.push(&hop, 3.0)? {
//!         audio.extend(frame.audio);
//!     }
//! }
//! while let Some(frame) = stream.finish()? {
//!     audio.extend(frame.audio);
//! }
//! assert_eq!(audio.len(), 100 * HOP);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

mod bank;
mod controls;
mod correction;
mod frication;
mod guide;
mod listener;
mod mixer;
mod projection;
mod renderer;
mod spectrum;
mod tracker;

#[cfg(test)]
mod tests;

use super::{PhysicalControlError, PhysicalProfile};
use bank::{Aspiration, Bank};
use correction::Correction;
use std::{error::Error, fmt, sync::Arc};
use tracker::Tracker;

pub use super::tract::reflex::ReflexVibrato;
pub use listener::MovementModel;
pub use renderer::{Renderer, Target};

const RATE: usize = super::SAMPLE_RATE as usize;

/// Number of mono samples per command at [`super::SAMPLE_RATE`].
pub const HOP: usize = RATE / 200;

// Keep the initial left boundary, then count in equivalent ring slots.
// This avoids converting hours of elapsed time to a 32-bit sample index.
fn local_sample(hop: usize, history: usize) -> usize {
    let local = if hop < history {
        hop
    } else {
        history + hop % history
    };
    local * HOP
}

/// One 5 ms block of mono input or output.
pub type AudioHop = [f32; HOP];

/// Alignment in samples between the beginning of the movement sequence
/// and the first synthesized sample returned by [`Revoicer`]. A primed
/// renderer produces the same signal when the first 96 samples are skipped.
pub const RESPONSE: usize = 96;

/// Select the lookahead of a revoicing stream.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Timing {
    /// Start at 70 ms of algorithmic delay and add 25 ms per correction.
    #[default]
    Standard,
    /// Start at 60 ms of algorithmic delay and add 15 ms per correction.
    ///
    /// Uses a shorter pitch decision path and correction window while
    /// retaining the full pitch window and posture lookahead.
    Responsive,
}

impl Timing {
    const fn pitch_lookahead(self) -> usize {
        match self {
            Self::Standard => 4,
            Self::Responsive => 2,
        }
    }

    const fn correction_window(self) -> usize {
        match self {
            Self::Standard => 600,
            Self::Responsive => 528,
        }
    }

    const fn derivative_lookahead(self) -> usize {
        match self {
            Self::Standard => 1,
            Self::Responsive => 0,
        }
    }
}

/// Spectral measurements of a particular instrument, shared by any number
/// of independent takes. Cloning a prepared voice shares the measurements.
#[derive(Clone)]
pub struct PreparedVoice {
    profile: Option<PhysicalProfile>,
    bank: Arc<Bank>,
    aspiration: Option<Arc<Aspiration>>,
    quiet_notes: bool,
}

impl PreparedVoice {
    /// Play the probe notes and air jets. Use `None` for the generic
    /// anatomy. This can take several seconds, especially in debug builds.
    pub fn new(profile: Option<PhysicalProfile>) -> Result<Self, String> {
        Ok(Self {
            profile,
            bank: Arc::new(Bank::new(profile)?),
            aspiration: None,
            quiet_notes: false,
        })
    }

    /// Measure diffuse breath through the available vowel and nasal
    /// postures. A take may use these postures for weak, unvoiced
    /// segments whose color fits them better than an oral jet.
    ///
    /// This plays additional probes during preparation. It takes effect
    /// for every subsequent take from this voice, including takes with
    /// frication refinement, at the same algorithmic delay.
    pub fn with_aspirated_vowels(mut self) -> Result<Self, String> {
        if self.aspiration.is_none() {
            self.aspiration = Some(Arc::new(self.bank.measure_aspiration(self.profile)?));
        }
        Ok(self)
    }

    /// Recover strongly periodic notes masked by a much louder part of the take.
    ///
    /// Recovered notes can use enough pressure and contact to sustain phonation
    /// while keeping the measured level as the gain target. This adds no probes
    /// during preparation and uses the existing lookahead for either timing.
    pub fn with_quiet_notes(mut self) -> Self {
        self.quiet_notes = true;
        self
    }

    /// Start a take with [`Timing::Standard`].
    pub fn stream(&self, corrections: usize) -> Result<Revoicer, String> {
        self.stream_with_timing(corrections, Timing::Standard)
    }

    /// Allocate the complete history for a new take with the selected timing.
    ///
    /// Pass 0 for only the measured postures or 1–3 for corrections. Each
    /// correction uses five parallel simulations of the voice.
    pub fn stream_with_timing(
        &self,
        corrections: usize,
        timing: Timing,
    ) -> Result<Revoicer, String> {
        self.begin_stream(corrections, timing, false)
    }

    /// Start a take with optional refinement of strong oral frication.
    ///
    /// Match the color and level of front-tract noise by moving the
    /// oral obstacle and calibrating the ordinary jet gain. The clock,
    /// pitch guide, and pressure-driven renderer are shared with a
    /// standard take.
    pub fn stream_with_frication(
        &self,
        corrections: usize,
        timing: Timing,
    ) -> Result<Revoicer, String> {
        self.begin_stream(corrections, timing, true)
    }

    fn begin_stream(
        &self,
        corrections: usize,
        timing: Timing,
        refine_frication: bool,
    ) -> Result<Revoicer, String> {
        if corrections > 3 {
            return Err("expected zero to three correction passes".into());
        }
        let tracker = Tracker::new(
            Arc::clone(&self.bank),
            self.aspiration.clone(),
            timing,
            self.quiet_notes,
        );
        let delay = tracker.delay() + correction::delay(timing) * corrections + 1;
        let geometry = Geometry {
            tracker,
            correction: Correction::new(self.profile, corrections, timing, refine_frication)?,
            intervals: [0.0; tracker::HISTORY],
            tick: 0,
        };
        let feedback = if refine_frication {
            Feedback::Frication
        } else {
            Feedback::None
        };
        Revoicer::new(
            Driver::Geometry(Box::new(geometry)),
            self.profile,
            delay,
            feedback,
        )
    }
}

/// A gesture and the corresponding block of synthesized samples.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Frame {
    /// Zero-based index of the input block.
    pub index: usize,
    /// A physical command with the requested pitch interval applied.
    pub target: Target,
    /// Audio on the input time axis, compensated for [`RESPONSE`].
    pub audio: AudioHop,
}

/// Input or instrument error while following a recording.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum StreamError {
    /// The input includes a nonfinite sample at the given block offset.
    NonFinite(usize),
    /// The interval must be finite and within two octaves either way.
    Interval(f32),
    /// No input can be appended after starting to drain a take.
    Finished,
    /// The learned controller produced an invalid intermediate result.
    Controller,
    /// The simulator rejected a calculated target.
    Instrument(PhysicalControlError),
}

impl fmt::Display for StreamError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NonFinite(i) => write!(f, "nonfinite input at sample {i}"),
            Self::Interval(value) => write!(
                f,
                "expected a semitone interval from -24 to 24, got {value}"
            ),
            Self::Finished => f.write_str("the take is already ending"),
            Self::Controller => f.write_str("invalid state in the movement model"),
            Self::Instrument(error) => error.fmt(f),
        }
    }
}

impl Error for StreamError {}

impl From<PhysicalControlError> for StreamError {
    fn from(error: PhysicalControlError) -> Self {
        Self::Instrument(error)
    }
}

struct Geometry {
    tracker: Tracker,
    correction: Correction,
    intervals: [f32; tracker::HISTORY],
    tick: usize,
}

impl Geometry {
    fn push(
        &mut self,
        input: AudioHop,
        semitones: f32,
    ) -> Result<Option<(Target, f32, AudioHop)>, StreamError> {
        self.intervals[self.tick % self.intervals.len()] = semitones;
        self.tick += 1;
        let Some(estimate) = self.tracker.push(input) else {
            return Ok(None);
        };
        debug_assert_eq!(estimate.index + self.tracker.delay() + 1, self.tick);
        let interval = self.intervals[estimate.index % self.intervals.len()];
        Ok(self
            .correction
            .push(estimate.row, estimate.audio, interval)?)
    }
}

enum Driver {
    Geometry(Box<Geometry>),
    Learned(Box<listener::Listener>),
}

enum Feedback {
    None,
    Frication,
    Level(mixer::Level),
}

/// A bounded-history controller and its output instrument.
///
/// Use one stream per independent performance. Pushing blocks needs no
/// additional heap allocation. The algorithmic delay excludes input and
/// output devices, queuing and the time needed to compute each block.
pub struct Revoicer {
    driver: Driver,
    renderer: Renderer,
    delay: usize,
    previous: Option<(Target, AudioHop)>,
    last_interval: f32,
    accepted: usize,
    feedback: Feedback,
    mic_tail: [f32; RESPONSE],
    emitted: usize,
    closing: bool,
}

impl Revoicer {
    fn new(
        driver: Driver,
        profile: Option<PhysicalProfile>,
        delay: usize,
        feedback: Feedback,
    ) -> Result<Self, String> {
        Ok(Self {
            driver,
            renderer: Renderer::primed(profile)?,
            delay,
            previous: None,
            last_interval: 0.0,
            accepted: 0,
            feedback,
            mic_tail: [0.0; RESPONSE],
            emitted: 0,
            closing: false,
        })
    }

    /// Number of initial calls to [`Self::push`] that return no audio.
    /// The first frame is returned on the following call.
    pub fn delay_hops(&self) -> usize {
        self.delay
    }

    /// Accept 5 ms of microphone audio, clipping finite samples to ±1.
    /// The pitch interval for this input block may vary from −24 to +24
    /// semitones. The final pitch target is limited to 32–2100 Hz.
    /// Invalid input or interval leaves the stream unchanged.
    pub fn push(&mut self, input: &AudioHop, semitones: f32) -> Result<Option<Frame>, StreamError> {
        if self.closing {
            return Err(StreamError::Finished);
        }
        if !(-24.0..=24.0).contains(&semitones) {
            return Err(StreamError::Interval(semitones));
        }
        if let Some(i) = input.iter().position(|x| !x.is_finite()) {
            return Err(StreamError::NonFinite(i));
        }
        self.last_interval = semitones;
        self.accepted += 1;
        self.advance(input.map(|x| x.clamp(-1.0, 1.0)))
    }

    /// Close the input and drain one pending block. Call until `None`.
    /// The controller hears silence past the input boundary and holds the
    /// final pitch interval. Every accepted block produces exactly one frame.
    pub fn finish(&mut self) -> Result<Option<Frame>, StreamError> {
        self.closing = true;
        while self.emitted < self.accepted {
            if let Some(frame) = self.advance([0.0; HOP])? {
                return Ok(Some(frame));
            }
        }
        Ok(None)
    }

    /// The final command needed to reproduce the last [`RESPONSE`] samples.
    ///
    /// After draining a nonempty take, append this command to the captured
    /// targets. Use [`Renderer::primed`], play each for [`HOP`] samples,
    /// discard the initial [`RESPONSE`] samples and keep the input length.
    pub fn trailing_target(&self) -> Option<Target> {
        if self.closing && self.accepted == self.emitted {
            self.previous.as_ref().map(|(target, _)| *target)
        } else {
            None
        }
    }

    fn advance(&mut self, input: AudioHop) -> Result<Option<Frame>, StreamError> {
        let decision = match &mut self.driver {
            Driver::Geometry(path) => path.push(input, self.last_interval)?,
            Driver::Learned(path) => path.push(input, self.last_interval)?,
        };
        let Some((mut target, shift, microphone)) = decision else {
            return Ok(None);
        };
        // Retune only the final instrument. The corrective probes continue
        // to run at the microphone pitch. Compensate for radiated level
        // increasing with pitch at similar lung pressure.
        if shift != 0.0 {
            let ratio = (shift / 12.0).exp2();
            target.voice.pitch_hz = (target.voice.pitch_hz * ratio).clamp(32.0, 2100.0);
            target.gains[0] = (target.gains[0] * ratio.powf(-1.09)).min(128.0);
        }
        self.renderer.set_target(target)?;
        let mut raw = [0.0; HOP];
        // Compare the body to the same slice of microphone time before
        // compensating for its acoustic response below.
        let mut aligned = [0.0; HOP];
        aligned[..RESPONSE].copy_from_slice(&self.mic_tail);
        aligned[RESPONSE..].copy_from_slice(&microphone[..HOP - RESPONSE]);
        self.mic_tail.copy_from_slice(&microphone[HOP - RESPONSE..]);
        match &mut self.feedback {
            Feedback::None => self.renderer.render(&mut raw),
            Feedback::Frication => {
                let presence = frication::ease(f64::from(target.jet.strength), 0.1, 0.55)
                    * (1.0 - frication::ease(f64::from(target.voice.adduction), 0.30, 0.68));
                let level = frication::Rapid::measure(&aligned);
                target.gains[1] = self
                    .renderer
                    .render_with_frication(&mut raw, level, presence);
            }
            Feedback::Level(level) => {
                target.gains = self.renderer.render_at_level(&mut raw, &aligned, level);
            }
        }

        let Some((target, previous)) = self.previous.replace((target, raw)) else {
            return Ok(None);
        };
        let mut audio = [0.0; HOP];
        audio[..HOP - RESPONSE].copy_from_slice(&previous[RESPONSE..]);
        audio[HOP - RESPONSE..].copy_from_slice(&raw[..RESPONSE]);
        let index = self.emitted;
        self.emitted += 1;
        Ok(Some(Frame {
            index,
            target,
            audio,
        }))
    }
}
