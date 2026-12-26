//! Audio effects.
//!
//! Delay, reverb, compressor, drive, and chorus effects.

use std::f64::consts::PI;

use crate::audio::graph::{
    buffers_fit, copy_buffers, downcastable, flush_tiny, flush_tiny_f32, process_per_channel,
    process_stereo_frames, state_source, ProcessContext, Processor, MAX_CHANNELS, HOLD_LEVEL,
};
use crate::stdlib::filter::cutoff_for_rate;
use crate::stdlib::glide::Glide;

/// Feedback delay. Each channel has its own delay line, so a stereo input
/// echoes on its own sides.
pub struct Delay {
    lines: [Vec<f32>; MAX_CHANNELS],
    write_pos: [usize; MAX_CHANNELS],
    delay_samples: usize,
    delay_time: f64,
    /// The delay time in beats, for a delay that follows the tempo. Each
    /// block reads `delay_time` from it at the tempo of that block.
    beats: Option<f64>,
    feedback: f64,
    mix: f64,
    sample_rate: f64,
    /// Frames since a sample at or above [`HOLD_LEVEL`] went into a line.
    since_loud: usize,
    /// The feedback and the mix, while a hand moves them.
    glide: [Glide; 2],
}

impl Delay {
    const MAX_DELAY_SECONDS: f64 = 2.0;

    /// Create a new delay with time in seconds.
    pub fn new(time: f64, feedback: f64, mix: f64) -> Self {
        let sample_rate = 44100.0;
        // Allocate for up to MAX_DELAY_SECONDS at the initial sample rate.
        let max_samples = Self::max_delay_samples(sample_rate).max(2);
        let delay_samples = Self::clamp_delay_samples(time, sample_rate, max_samples);

        Self {
            lines: std::array::from_fn(|_| vec![0.0; max_samples]),
            write_pos: [0; MAX_CHANNELS],
            delay_samples,
            delay_time: time,
            beats: None,
            feedback: feedback.clamp(0.0, 0.99),
            mix: mix.clamp(0.0, 1.0),
            sample_rate,
            since_loud: usize::MAX,
            glide: [Glide::new(0.0); 2],
        }
    }

    /// Create a delay whose time is `beats` at the tempo of each block.
    /// `tempo` gives its time until the first block.
    pub fn in_beats(beats: f64, tempo: f64, feedback: f64, mix: f64) -> Self {
        let mut delay = Self::new(beats * 60.0 / tempo.max(1e-9), feedback, mix);
        delay.beats = Some(beats);
        delay
    }

    fn max_delay_samples(sample_rate: f64) -> usize {
        (Self::MAX_DELAY_SECONDS * sample_rate).round() as usize
    }

    fn clamp_delay_samples(delay_time: f64, sample_rate: f64, max_samples: usize) -> usize {
        let max_delay = max_samples.saturating_sub(1).max(1);
        let raw = (delay_time.max(0.0) * sample_rate) as usize;
        raw.clamp(1, max_delay)
    }

    fn rebuild_buffer_for_sample_rate(&mut self, sample_rate: f64) {
        let new_len = Self::max_delay_samples(sample_rate).max(2);
        for (line, pos) in self.lines.iter_mut().zip(self.write_pos.iter_mut()) {
            if line.len() != new_len {
                *line = vec![0.0; new_len];
                *pos = 0;
            } else if *pos >= new_len {
                *pos = 0;
            }
        }
    }

    fn recalculate_delay(&mut self) {
        self.delay_samples = Self::clamp_delay_samples(
            self.delay_time,
            self.sample_rate,
            self.lines[0].len(),
        );
    }
}

impl Processor for Delay {
    downcastable!();

    fn copy_state_from(&mut self, other: &dyn Processor) -> bool {
        let Some(other) = state_source::<Self>(other) else { return false };
        if !buffers_fit(&self.lines, &other.lines) {
            return false;
        }
        copy_buffers(&mut self.lines, &other.lines);
        self.write_pos = other.write_pos;
        self.since_loud = other.since_loud;
        true
    }

    /// The lines move over whole. `other` keeps the part of each line it
    /// reads in its next `frames` frames, so it plays on exactly until it is
    /// dropped. That copies a few thousand samples instead of two seconds.
    fn take_state_from(&mut self, other: &mut dyn Processor, frames: usize) -> bool {
        let Some(other) = crate::audio::graph::state_source_mut::<Self>(other) else { return false };
        if !buffers_fit(&self.lines, &other.lines) {
            return false;
        }
        std::mem::swap(&mut self.lines, &mut other.lines);
        let reach = other.delay_samples.min(frames);
        for ((kept, taken), &write_pos) in other.lines.iter_mut().zip(&self.lines).zip(&other.write_pos) {
            let len = taken.len();
            let from = (write_pos + len - other.delay_samples % len) % len;
            for i in 0..reach {
                let at = (from + i) % len;
                kept[at] = taken[at];
            }
        }
        self.write_pos = other.write_pos;
        self.since_loud = other.since_loud;
        true
    }

    fn process(&mut self, ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        if self.sample_rate != ctx.sample_rate {
            self.sample_rate = ctx.sample_rate;
            self.rebuild_buffer_for_sample_rate(self.sample_rate);
            self.recalculate_delay();
        }
        if let Some(beats) = self.beats {
            let time = beats * 60.0 / ctx.tempo.max(1e-9);
            if time != self.delay_time {
                self.delay_time = time;
                self.recalculate_delay();
            }
        }
        let delay_samples = self.delay_samples;
        let mut feedback = self.feedback as f32;
        let mut mix = self.mix as f32;
        let moving = self.glide.map(|g| g.is_moving());

        let channels = ctx.channels.max(1);
        let frames = output.len() / channels;
        let input = inputs.first().copied().unwrap_or(&[]);

        // Contiguous chunked fast path for steady-state (non-gliding) mono/stereo delay:
        // eliminates per-sample modulo and closure dispatch, allowing NEON auto-vectorization.
        if !moving[0]
            && !moving[1]
            && input.len() >= frames * channels
            && (channels == 1 || channels == 2)
        {
            let dry_g = 1.0 - mix;
            let wet_g = mix;
            let hold_thresh = if mix > 0.0 { HOLD_LEVEL / mix } else { f32::INFINITY };
            if channels == 2 {
                let len = self.lines[0].len();
                let mut wp0 = self.write_pos[0];
                let mut wp1 = self.write_pos[1];
                let mut since_loud = self.since_loud;
                let (l0, l1) = self.lines.split_at_mut(1);
                let line0 = &mut l0[0];
                let line1 = &mut l1[0];
                let mut f = 0;
                while f < frames {
                    let rp0 = if wp0 >= delay_samples { wp0 - delay_samples } else { len - delay_samples + wp0 };
                    let rp1 = if wp1 >= delay_samples { wp1 - delay_samples } else { len - delay_samples + wp1 };
                    let mut chunk = (frames - f)
                        .min(len - wp0)
                        .min(len - rp0)
                        .min(len - wp1)
                        .min(len - rp1);
                    if delay_samples > 0 {
                        chunk = chunk.min(delay_samples);
                    }
                    for k in 0..chunk {
                        let idx = (f + k) * 2;
                        let dry0 = input[idx];
                        let dry1 = input[idx + 1];
                        let del0 = line0[rp0 + k];
                        let del1 = line1[rp1 + k];
                        let w0 = dry0 + del0 * feedback;
                        let w1 = dry1 + del1 * feedback;
                        line0[wp0 + k] = if w0.abs() < 1e-20 { 0.0 } else { w0 };
                        line1[wp1 + k] = if w1.abs() < 1e-20 { 0.0 } else { w1 };
                        since_loud = if w0.abs().max(w1.abs()) >= hold_thresh {
                            0
                        } else {
                            since_loud.saturating_add(1)
                        };
                        output[idx] = dry0 * dry_g + del0 * wet_g;
                        output[idx + 1] = dry1 * dry_g + del1 * wet_g;
                    }
                    wp0 += chunk;
                    if wp0 == len { wp0 = 0; }
                    wp1 += chunk;
                    if wp1 == len { wp1 = 0; }
                    f += chunk;
                }
                self.write_pos[0] = wp0;
                self.write_pos[1] = wp1;
                self.since_loud = since_loud;
                return;
            } else {
                let len = self.lines[0].len();
                let mut wp = self.write_pos[0];
                let mut since_loud = self.since_loud;
                let line = &mut self.lines[0];
                let mut f = 0;
                while f < frames {
                    let rp = if wp >= delay_samples { wp - delay_samples } else { len - delay_samples + wp };
                    let mut chunk = (frames - f).min(len - wp).min(len - rp);
                    if delay_samples > 0 {
                        chunk = chunk.min(delay_samples);
                    }
                    for k in 0..chunk {
                        let dry = input[f + k];
                        let del = line[rp + k];
                        let w = dry + del * feedback;
                        line[wp + k] = if w.abs() < 1e-20 { 0.0 } else { w };
                        since_loud = if w.abs() >= hold_thresh {
                            0
                        } else {
                            since_loud.saturating_add(1)
                        };
                        output[f + k] = dry * dry_g + del * wet_g;
                    }
                    wp += chunk;
                    if wp == len { wp = 0; }
                    f += chunk;
                }
                self.write_pos[0] = wp;
                self.since_loud = since_loud;
                return;
            }
        }

        let since_loud = &mut self.since_loud;
        let glide = &mut self.glide;
        process_per_channel(ctx, inputs, output, |ch, dry| {
            if ch == 0 {
                if moving[0] {
                    feedback = glide[0].advance(1) as f32;
                }
                if moving[1] {
                    mix = glide[1].advance(1) as f32;
                }
            }
            let line = &mut self.lines[ch];
            let write_pos = &mut self.write_pos[ch];
            let read_pos = if *write_pos >= delay_samples {
                *write_pos - delay_samples
            } else {
                line.len() - delay_samples + *write_pos
            };

            let delayed = line[read_pos];

            // Write to delay buffer with feedback
            let written = flush_tiny_f32(dry + delayed * feedback);
            line[*write_pos] = written;
            *write_pos = (*write_pos + 1) % line.len();
            if ch == 0 {
                *since_loud = since_loud.saturating_add(1);
            }
            // The line holds sound while what it will play, at the wet level,
            // reaches the hold level.
            if written.abs() * mix >= HOLD_LEVEL {
                *since_loud = 0;
            }

            // Mix dry and wet
            dry * (1.0 - mix) + delayed * mix
        });
        if moving[0] {
            self.feedback = self.glide[0].value();
        }
        if moving[1] {
            self.mix = self.glide[1].value();
        }
    }

    fn prepare(&mut self, sample_rate: f64, _max_frames: usize) {
        if self.sample_rate != sample_rate {
            self.sample_rate = sample_rate;
            self.rebuild_buffer_for_sample_rate(sample_rate);
            self.recalculate_delay();
        }
    }

    /// A delay holds sound while a sample that will play above the hold
    /// level is still in a line, on its way to the output. Between two
    /// echoes the output can be silent for the whole delay time.
    fn holds_sound(&self) -> bool {
        self.since_loud <= self.delay_samples
    }

    fn set_param(&mut self, name: &str, value: f32) {
        match name {
            "time" | "delay" => {
                self.delay_time = value as f64;
                self.beats = None;
                self.recalculate_delay();
            }
            "feedback" | "fb" => {
                self.glide[0].set(0.0);
                self.feedback = (value as f64).clamp(0.0, 0.99);
            }
            "mix" | "wet" => {
                self.glide[1].set(0.0);
                self.mix = (value as f64).clamp(0.0, 1.0);
            }
            _ => {}
        }
    }

    fn glide_param(&mut self, name: &str, value: f32) {
        match name {
            "feedback" | "fb" => self.glide[0].begin(self.feedback, (value as f64).clamp(0.0, 0.99), self.sample_rate),
            "mix" | "wet" => self.glide[1].begin(self.mix, (value as f64).clamp(0.0, 1.0), self.sample_rate),
            _ => self.set_param(name, value),
        }
    }

    fn reset(&mut self) {
        for line in &mut self.lines {
            line.fill(0.0);
        }
        self.write_pos = [0; MAX_CHANNELS];
        self.since_loud = usize::MAX;
    }

    fn debug_name(&self) -> &'static str {
        "Delay"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        let mut delay = Delay::new(self.delay_time, self.feedback, self.mix);
        delay.beats = self.beats;
        Some(Box::new(delay))
    }
}

/// A Schroeder allpass on a fixed delay line. It spreads an impulse into a
/// burst of echoes without colouring the spectrum.
struct Allpass {
    buffer: Vec<f32>,
    pos: usize,
}

impl Allpass {
    fn new(len: usize) -> Self {
        Self { buffer: vec![0.0; len.max(1)], pos: 0 }
    }

    /// Whether [`Allpass::copy_from`] can take over `other`: a line of the
    /// same length.
    fn fits(&self, other: &Self) -> bool {
        self.buffer.len() == other.buffer.len()
    }

    /// Take over the contents of `other`. The lengths must fit, see
    /// [`Allpass::fits`].
    fn copy_from(&mut self, other: &Self) {
        self.buffer.copy_from_slice(&other.buffer);
        self.pos = other.pos;
    }

    #[inline]
    fn tick(&mut self, input: f32, gain: f32) -> f32 {
        let delayed = self.buffer[self.pos];
        let output = delayed - gain * input;
        self.buffer[self.pos] = flush_tiny_f32(input + gain * output);
        self.pos += 1;
        if self.pos == self.buffer.len() {
            self.pos = 0;
        }
        output
    }

    /// Process a slice in place. Within any contiguous chunk of length `<= len`,
    /// `delayed` was written before this chunk started, so reads and writes are
    /// independent and auto-vectorize cleanly.
    #[inline]
    fn process_block(&mut self, data: &mut [f32], gain: f32) {
        let len = self.buffer.len();
        let mut pos = self.pos;
        let mut done = 0;
        while done < data.len() {
            let chunk = (data.len() - done).min(len - pos);
            let buf = &mut self.buffer[pos..pos + chunk];
            let io = &mut data[done..done + chunk];
            for (slot, sample) in buf.iter_mut().zip(io.iter_mut()) {
                let x = *sample;
                let y = *slot - gain * x;
                *slot = x + gain * y;
                *sample = y;
            }
            pos += chunk;
            if pos == len {
                pos = 0;
            }
            done += chunk;
        }
        self.pos = pos;
    }

    fn clear(&mut self) {
        self.buffer.fill(0.0);
        self.pos = 0;
    }
}

/// Read `line` (power-of-two length) `delay` samples behind `write_pos`, with
/// linear interpolation and bitmask wrapping.
#[inline(always)]
fn read_fractional_pow2(line: &[f32], mask: usize, write_pos: usize, delay: f64) -> f32 {
    let cap = mask + 1;
    let pos = (write_pos + cap) as f64 - delay;
    let whole = pos as usize;
    let frac = (pos - whole as f64) as f32;
    let i0 = whole & mask;
    let i1 = (whole + 1) & mask;
    let y0 = line[i0];
    let y1 = line[i1];
    y0 + (y1 - y0) * frac
}

/// Read `line` (power-of-two length) `delay` samples behind `write_pos` (the
/// next slot to write), with cubic Hermite interpolation and bitmask wrapping.
#[inline(always)]
fn read_cubic_pow2(line: &[f32], mask: usize, write_pos: usize, delay: f64) -> f32 {
    let cap = mask + 1;
    let pos = (write_pos + cap) as f64 - delay;
    let whole = pos as usize;
    let f = (pos - whole as f64) as f32;
    let i1 = whole & mask;
    let i0 = whole.wrapping_sub(1) & mask;
    let i2 = whole.wrapping_add(1) & mask;
    let i3 = whole.wrapping_add(2) & mask;
    let (y0, y1, y2, y3) = (line[i0], line[i1], line[i2], line[i3]);
    let c1 = 0.5 * (y2 - y0);
    let c2 = y0 - 2.5 * y1 + 2.0 * y2 - 0.5 * y3;
    let c3 = 0.5 * (y3 - y0) + 1.5 * (y1 - y2);
    ((c3 * f + c2) * f + c1) * f + y1
}

/// Fast `log2(x)` for positive finite `x`, accurate to ~1e-8 (>150 dB SNR).
#[inline(always)]
fn fast_log2_f64(x: f64) -> f64 {
    let bits = x.to_bits();
    let exp = ((bits >> 52) as i64) - 1023;
    // Normalize mantissa m into [sqrt(0.5), sqrt(2)) so u = (m - 1)/(m + 1) is in [-0.1716, 0.1716].
    let mut m_bits = (bits & 0x000f_ffff_ffff_ffff) | 0x3ff0_0000_0000_0000;
    let mut e = exp as f64;
    if m_bits > 0x3ff6_a09e_667f_3bcd {
        // m > sqrt(2): halve m and increment exponent
        m_bits -= 0x0010_0000_0000_0000;
        e += 1.0;
    }
    let m = f64::from_bits(m_bits);
    let u = (m - 1.0) / (m + 1.0);
    let u2 = u * u;
    // ln(m) = 2 * u * (1 + u2/3 + u2^2/5 + u2^3/7 + u2^4/9)
    let poly = 1.0 + u2 * (1.0 / 3.0 + u2 * (1.0 / 5.0 + u2 * (1.0 / 7.0 + u2 * (1.0 / 9.0))));
    e + (2.0 * std::f64::consts::LOG2_E) * u * poly
}

/// Fast `2^x` for `x` in `[-500, 500]`, accurate to ~1e-9 (>170 dB SNR).
#[inline(always)]
fn fast_exp2_f64(x: f64) -> f64 {
    let xi = x.floor();
    let f = x - xi; // [0, 1)
    let k = xi as i64;
    // Degree-6 Taylor/minimax polynomial for 2^f on [0, 1) (max rel err < 5e-9).
    let p = 1.0
        + f * (0.6931471805599453
            + f * (0.24022650695910072
                + f * (0.05550410866482158
                    + f * (0.009618129107628477
                        + f * (0.0013333558146428443
                            + f * (0.00015403530393381608 + f * 0.00001525273380405984))))));
    let scale = f64::from_bits(((k + 1023) as u64) << 52);
    scale * p
}

/// Read `line` (power-of-two length) at `nominal_delay + offset` behind
/// `write_pos`, with cubic Hermite interpolation and bitmask wrapping.
#[inline(always)]
fn read_cubic_pow2_offset(
    line: &[f32],
    mask: usize,
    write_pos: usize,
    nominal_delay: usize,
    offset: f32,
) -> f32 {
    // Shift offset into positive range [0..64) so `as usize` truncates down.
    let shifted = offset + 32.0;
    let off_int = shifted as usize;
    let f = 1.0 - (shifted - off_int as f32);
    let whole = write_pos
        .wrapping_sub(nominal_delay)
        .wrapping_add(31)
        .wrapping_sub(off_int);
    let i1 = whole & mask;
    let (y0, y1, y2, y3) = if i1 >= 1 && i1 + 2 <= mask {
        let s = &line[i1 - 1..i1 + 3];
        (s[0], s[1], s[2], s[3])
    } else {
        let i0 = whole.wrapping_sub(1) & mask;
        let i2 = whole.wrapping_add(1) & mask;
        let i3 = whole.wrapping_add(2) & mask;
        (line[i0], line[i1], line[i2], line[i3])
    };
    let c1 = 0.5 * (y2 - y0);
    let c2 = y0 - 2.5 * y1 + 2.0 * y2 - 0.5 * y3;
    let c3 = 0.5 * (y3 - y0) + 1.5 * (y1 - y2);
    ((c3 * f + c2) * f + c1) * f + y1
}

/// Start over at the end of a ring. A division would be the slowest thing in
/// the loops that call this.
#[inline(always)]
fn wrap(index: usize, len: usize) -> usize {
    if index < len { index } else { index % len }
}

/// First-order DC blocker: a high-pass at a few hertz.
#[derive(Clone, Copy, Default)]
struct DcBlocker {
    x1: f64,
    y1: f64,
}

impl DcBlocker {
    /// The pole for a cutoff of `hz` at `sample_rate`.
    fn pole(hz: f64, sample_rate: f64) -> f64 {
        (-2.0 * PI * hz / sample_rate.max(1.0)).exp()
    }

    #[inline]
    fn tick(&mut self, x: f64, pole: f64) -> f64 {
        let y = flush_tiny(x - self.x1 + pole * self.y1);
        self.x1 = x;
        self.y1 = y;
        y
    }

    #[inline(always)]
    fn tick_fast(&mut self, x: f64, pole: f64) -> f64 {
        let y = x - self.x1 + pole * self.y1;
        self.x1 = x;
        self.y1 = y;
        y
    }
}

/// Number of delay lines in the reverb's feedback network.
const REVERB_LINES: usize = 8;

/// Stereo reverb built on a feedback delay network.
///
/// Per frame, each side goes through a predelay and four allpasses that
/// diffuse it into a dense burst. Both sides then feed eight delay lines of
/// mutually prime lengths. Each line is read with a slow sine modulation of a
/// few samples, so no mode rings at a fixed pitch. The reads use cubic
/// interpolation, which keeps the high end of a long tail. A one-pole filter after
/// each line sets how fast that line decays, with high frequencies decaying
/// faster as `damping` rises. An 8×8 Hadamard matrix mixes the filtered lines
/// back into their inputs. The matrix loses no energy, so the filters alone set
/// the decay time.
///
/// The left output sums the lines with one ±1 pattern and the right output
/// with an orthogonal one, so the two sides are decorrelated. A DC blocker
/// follows each output.
///
/// `size` sets the decay time to -60 dB, from 0.3 s at 0.1 up to 8 s at 1.0
/// on an exponential curve. Larger values stay at 8 s. Every parameter moves
/// smoothly: the delay lines keep their length and their contents, so a change
/// never clicks or clears the tail.
struct ReverbScratch {
    dif_l: [f32; 256],
    dif_r: [f32; 256],
    taps: [[f32; 256]; REVERB_LINES],
    fb: [[f32; 256]; REVERB_LINES],
}

impl Default for ReverbScratch {
    fn default() -> Self {
        Self {
            dif_l: [0.0; 256],
            dif_r: [0.0; 256],
            taps: [[0.0; 256]; REVERB_LINES],
            fb: [[0.0; 256]; REVERB_LINES],
        }
    }
}

pub struct Reverb {
    size: f64,
    damping: f64,
    mix: f64,
    diffusion: f64,
    predelay_time: f64,
    predelay_is_manual: bool,
    sample_rate: f64,

    predelay: [Vec<f32>; 2],
    predelay_pos: usize,
    /// Current predelay in samples. It follows the set value smoothly.
    predelay_now: f64,
    diffusers: [[Allpass; 4]; 2],
    /// Allpass gains in use. They follow `diffusion` smoothly.
    diffuser_gain: [f32; 2],

    lines: [Vec<f32>; REVERB_LINES],
    line_pos: [usize; REVERB_LINES],
    /// Nominal length of each line in samples.
    line_delay: [f64; REVERB_LINES],
    /// Peak modulation of each line's read position, in samples.
    mod_depth: f64,
    /// Cosine and sine of each line's modulation phase, advanced by rotation.
    mod_phase: [(f64, f64); REVERB_LINES],
    mod_step: [(f64, f64); REVERB_LINES],
    /// Precomputed rotation for a standard 256-frame block and 64-frame sub-block.
    mod_block_step: [(f64, f64); REVERB_LINES],
    mod_sub64_step: [(f64, f64); REVERB_LINES],
    /// Reusable block scratch buffers so `process` does zero per-block stack zeroing.
    scratch: Box<ReverbScratch>,

    /// Per-line one-pole filter `y = b·x + a·y'`.
    damp_a: [f64; REVERB_LINES],
    damp_b: [f64; REVERB_LINES],
    damp_state: [f64; REVERB_LINES],

    /// Decay time, damping and mix in use. They follow the set values.
    t60_now: f64,
    damping_now: f64,
    mix_now: f64,

    dc: [DcBlocker; 2],
    dc_pole: f64,

    /// Frames since the input or the wet output last rose above
    /// [`Reverb::SILENCE`]. Once the tail has been silent longer than the
    /// network's longest path, the reverb stops computing until input
    /// returns.
    quiet_frames: usize,
    /// True once non-silent input has entered since creation or the last sleep.
    /// While false, silent blocks skip the FDN and only count frames so that
    /// `mod_phase` can be fast-forwarded cleanly if sound arrives within `rest`.
    awake: bool,
    /// Frames since the input last reached [`HOLD_LEVEL`].
    since_loud: usize,
}

impl Reverb {
    /// Level under which input and output count as silence (-140 dBFS).
    const SILENCE: f32 = 1e-7;
    const PREDELAY_AUTO_MIN_SEC: f64 = 0.004;
    const PREDELAY_AUTO_MAX_SEC: f64 = 0.028;
    const PREDELAY_MAX_SEC: f64 = 0.120;
    const T60_MIN: f64 = 0.3;
    const T60_MAX: f64 = 8.0;
    /// Line lengths in samples at 44.1 kHz. At other rates they scale and
    /// move to the next prime, so they stay mutually prime.
    const LINE_BASE: [f64; REVERB_LINES] = [1031.0, 1327.0, 1523.0, 1801.0, 2039.0, 2381.0, 2713.0, 3089.0];
    const DIFFUSER_BASE: [[f64; 4]; 2] = [[210.0, 158.0, 561.0, 410.0], [227.0, 173.0, 539.0, 383.0]];
    const MOD_RATES: [f64; REVERB_LINES] = [0.43, 0.61, 0.77, 0.89, 0.53, 0.71, 0.97, 0.37];
    const MOD_DEPTH_44K: f64 = 8.0;
    const IN_GAIN: f64 = 0.3;
    const OUT_GAIN: f64 = 0.4;

    pub fn new(size: f64, damping: f64, mix: f64) -> Self {
        Self::with_sample_rate(size, damping, mix, 44100.0)
    }

    /// Set allpass diffusion (0.0..1.0).
    pub fn with_diffusion(mut self, diffusion: f64) -> Self {
        self.diffusion = diffusion.clamp(0.0, 1.0);
        self.diffuser_gain = Self::diffuser_gains(self.diffusion);
        self
    }

    /// Override predelay explicitly in seconds.
    pub fn with_predelay(mut self, predelay_sec: f64) -> Self {
        self.predelay_time = predelay_sec.clamp(0.0, Self::PREDELAY_MAX_SEC);
        self.predelay_is_manual = true;
        self.predelay_now = self.predelay_time * self.sample_rate;
        self
    }

    /// Where `size` sits on the decay curve, from 0 to 1.
    fn size_position(size: f64) -> f64 {
        ((size - 0.1) / 0.9).clamp(0.0, 1.0)
    }

    /// Decay time to -60 dB for `size`.
    fn t60_for_size(size: f64) -> f64 {
        Self::T60_MIN * (Self::T60_MAX / Self::T60_MIN).powf(Self::size_position(size))
    }

    fn default_predelay_seconds(size: f64) -> f64 {
        Self::PREDELAY_AUTO_MIN_SEC
            + Self::size_position(size) * (Self::PREDELAY_AUTO_MAX_SEC - Self::PREDELAY_AUTO_MIN_SEC)
    }

    /// The phase each line's modulation starts from, as `(cos, sin)`. The
    /// lines start evenly spread around the circle, so they never move
    /// together.
    fn starting_mod_phases() -> [(f64, f64); REVERB_LINES] {
        std::array::from_fn(|i| {
            let start = 2.0 * PI * i as f64 / REVERB_LINES as f64;
            (start.cos(), start.sin())
        })
    }

    /// Gains of the first two and the last two input allpasses.
    fn diffuser_gains(diffusion: f64) -> [f32; 2] {
        let d = diffusion.clamp(0.0, 1.0);
        [(0.45 + 0.30 * d) as f32, (0.35 + 0.25 * d) as f32]
    }

    fn is_prime(n: usize) -> bool {
        n >= 2 && (2..).take_while(|d| d * d <= n).all(|d| !n.is_multiple_of(d))
    }

    /// Line lengths for `sample_rate`: scaled, then moved up to distinct primes.
    fn line_lengths(sample_rate: f64) -> [usize; REVERB_LINES] {
        let mut lengths = [0usize; REVERB_LINES];
        for (i, base) in Self::LINE_BASE.iter().enumerate() {
            let mut n = (base * sample_rate / 44100.0).round().max(3.0) as usize;
            while !Self::is_prime(n) || lengths[..i].contains(&n) {
                n += 1;
            }
            lengths[i] = n;
        }
        lengths
    }

    fn with_sample_rate(size: f64, damping: f64, mix: f64, sample_rate: f64) -> Self {
        let size = size.clamp(0.1, 2.0);
        let damping = damping.clamp(0.0, 1.0);
        let mix = mix.clamp(0.0, 1.0);
        let predelay_time = Self::default_predelay_seconds(size);
        let mut reverb = Self {
            size,
            damping,
            mix,
            diffusion: 0.75,
            predelay_time,
            predelay_is_manual: false,
            sample_rate,
            predelay: [Vec::new(), Vec::new()],
            predelay_pos: 0,
            predelay_now: predelay_time * sample_rate,
            diffusers: std::array::from_fn(|_| std::array::from_fn(|_| Allpass::new(1))),
            diffuser_gain: Self::diffuser_gains(0.75),
            lines: std::array::from_fn(|_| Vec::new()),
            line_pos: [0; REVERB_LINES],
            line_delay: [0.0; REVERB_LINES],
            mod_depth: 0.0,
            mod_phase: [(1.0, 0.0); REVERB_LINES],
            mod_step: [(1.0, 0.0); REVERB_LINES],
            mod_block_step: [(1.0, 0.0); REVERB_LINES],
            mod_sub64_step: [(1.0, 0.0); REVERB_LINES],
            scratch: Box::new(ReverbScratch::default()),
            damp_a: [0.0; REVERB_LINES],
            damp_b: [0.0; REVERB_LINES],
            damp_state: [0.0; REVERB_LINES],
            t60_now: Self::t60_for_size(size),
            damping_now: damping,
            mix_now: mix,
            dc: [DcBlocker::default(); 2],
            dc_pole: 0.0,
            quiet_frames: 0,
            awake: false,
            since_loud: usize::MAX,
        };
        reverb.build();
        reverb
    }

    /// Allocate every buffer for the current sample rate and clear the state.
    fn build(&mut self) {
        let sr = self.sample_rate;
        let scale = sr / 44100.0;
        let predelay_len = ((Self::PREDELAY_MAX_SEC * sr).ceil() as usize + 2).next_power_of_two();
        self.predelay = [vec![0.0; predelay_len], vec![0.0; predelay_len]];
        self.predelay_pos = 0;
        self.predelay_now = self.predelay_time * sr;
        for (side, bases) in Self::DIFFUSER_BASE.iter().enumerate() {
            for (j, base) in bases.iter().enumerate() {
                self.diffusers[side][j] = Allpass::new((base * scale).round() as usize);
            }
        }
        self.mod_depth = Self::MOD_DEPTH_44K * scale;
        let lengths = Self::line_lengths(sr);
        self.mod_phase = Self::starting_mod_phases();
        for i in 0..REVERB_LINES {
            self.line_delay[i] = lengths[i] as f64;
            let cap = (lengths[i] + self.mod_depth.ceil() as usize + 4).next_power_of_two();
            self.lines[i] = vec![0.0; cap];
            self.line_pos[i] = 0;
            let w = 2.0 * PI * Self::MOD_RATES[i] / sr;
            self.mod_step[i] = (w.cos(), w.sin());
            let bw = w * 256.0;
            self.mod_block_step[i] = (bw.cos(), bw.sin());
            let sw = w * 64.0;
            self.mod_sub64_step[i] = (sw.cos(), sw.sin());
        }
        self.damp_state = [0.0; REVERB_LINES];
        self.dc = [DcBlocker::default(); 2];
        self.dc_pole = DcBlocker::pole(15.0, sr);
        self.quiet_frames = 0;
        self.awake = false;
        self.update_filters();
    }

    /// Set each line's filter from the decay time and damping in use. The DC
    /// gain of a line's filter is the gain that makes it fall 60 dB in
    /// `t60_now`. At Nyquist the filter uses a shorter decay time,
    /// `t60_now · (1 - 0.85·damping)`.
    fn update_filters(&mut self) {
        let hf_ratio = 1.0 - 0.85 * self.damping_now;
        for i in 0..REVERB_LINES {
            let seconds = self.line_delay[i] / self.sample_rate;
            let g_dc = 10f64.powf(-3.0 * seconds / self.t60_now);
            let g_ny = 10f64.powf(-3.0 * seconds / (self.t60_now * hf_ratio));
            let a = (g_dc - g_ny) / (g_dc + g_ny);
            self.damp_a[i] = a;
            self.damp_b[i] = g_dc * (1.0 - a);
        }
    }

    /// In-place fast Walsh-Hadamard transform of eight values, scaled to keep
    /// the energy.
    #[inline(always)]
    fn hadamard_f32(x: &mut [f32; REVERB_LINES]) {
        const NORM: f32 = std::f32::consts::FRAC_1_SQRT_2 * 0.5; // 1 / sqrt(8)
        let (a0, a1) = (x[0] + x[1], x[0] - x[1]);
        let (a2, a3) = (x[2] + x[3], x[2] - x[3]);
        let (a4, a5) = (x[4] + x[5], x[4] - x[5]);
        let (a6, a7) = (x[6] + x[7], x[6] - x[7]);
        let (b0, b2) = (a0 + a2, a0 - a2);
        let (b1, b3) = (a1 + a3, a1 - a3);
        let (b4, b6) = (a4 + a6, a4 - a6);
        let (b5, b7) = (a5 + a7, a5 - a7);
        x[0] = (b0 + b4) * NORM;
        x[1] = (b1 + b5) * NORM;
        x[2] = (b2 + b6) * NORM;
        x[3] = (b3 + b7) * NORM;
        x[4] = (b0 - b4) * NORM;
        x[5] = (b1 - b5) * NORM;
        x[6] = (b2 - b6) * NORM;
        x[7] = (b3 - b7) * NORM;
    }

    /// One frame of the wet signal for the input `(left, right)`.
    #[inline(always)]
    fn tick(
        &mut self,
        left: f32,
        right: f32,
        predelay_target: f64,
        predelay_k: f64,
        predelay_steady: bool,
        pd_whole: usize,
        pd_frac: f32,
        damp_a: &[f32; REVERB_LINES],
        damp_b: &[f32; REVERB_LINES],
        damp_state: &mut [f32; REVERB_LINES],
    ) -> (f32, f32) {
        // Predelay with a smoothly moving read position.
        let pd_mask = self.predelay[0].len() - 1;
        let pd_pos = self.predelay_pos;
        self.predelay[0][pd_pos] = left;
        self.predelay[1][pd_pos] = right;
        let (pre_l, pre_r) = if predelay_steady {
            let i0 = pd_pos.wrapping_sub(pd_whole) & pd_mask;
            let i1 = i0.wrapping_add(1) & pd_mask;
            let l0 = self.predelay[0][i0];
            let l1 = self.predelay[0][i1];
            let r0 = self.predelay[1][i0];
            let r1 = self.predelay[1][i1];
            (l0 + (l1 - l0) * pd_frac, r0 + (r1 - r0) * pd_frac)
        } else {
            self.predelay_now += (predelay_target - self.predelay_now) * predelay_k;
            (
                read_fractional_pow2(&self.predelay[0], pd_mask, pd_pos, self.predelay_now),
                read_fractional_pow2(&self.predelay[1], pd_mask, pd_pos, self.predelay_now),
            )
        };
        self.predelay_pos = (pd_pos + 1) & pd_mask;

        // Input diffusion.
        let [g_early, g_late] = self.diffuser_gain;
        let d0 = &mut self.diffusers[0];
        let mut dif_l = d0[0].tick(pre_l, g_early);
        dif_l = d0[1].tick(dif_l, g_early);
        dif_l = d0[2].tick(dif_l, g_late);
        dif_l = d0[3].tick(dif_l, g_late);

        let d1 = &mut self.diffusers[1];
        let mut dif_r = d1[0].tick(pre_r, g_early);
        dif_r = d1[1].tick(dif_r, g_early);
        dif_r = d1[2].tick(dif_r, g_late);
        dif_r = d1[3].tick(dif_r, g_late);

        // Read the lines at their modulated positions and apply damping filters.
        let mut taps = [0.0f32; REVERB_LINES];
        let mut feedback = [0.0f32; REVERB_LINES];
        let mod_depth = self.mod_depth as f32;
        for i in 0..REVERB_LINES {
            let (c, s) = self.mod_phase[i];
            let mask = self.lines[i].len() - 1;
            let tap = read_cubic_pow2_offset(
                &self.lines[i],
                mask,
                self.line_pos[i],
                self.line_delay[i] as usize,
                mod_depth * s as f32,
            );
            taps[i] = tap;
            let (sc, ss) = self.mod_step[i];
            self.mod_phase[i] = (c * sc - s * ss, s * sc + c * ss);
            let y = damp_b[i] * tap + damp_a[i] * damp_state[i];
            damp_state[i] = y;
            feedback[i] = y;
        }
        Self::hadamard_f32(&mut feedback);

        let (in_l, in_r) = (dif_l * Self::IN_GAIN as f32, dif_r * Self::IN_GAIN as f32);
        let in_pp = in_l + in_r;
        let in_pm = in_l - in_r;
        let in_mp = -in_l + in_r;
        let in_mm = -in_l - in_r;
        let in_vec = [in_pp, in_pm, in_pm, in_pp, in_mp, in_mm, in_mm, in_mp];

        for i in 0..REVERB_LINES {
            let line = &mut self.lines[i];
            let mask = line.len() - 1;
            let pos = self.line_pos[i];
            line[pos] = feedback[i] + in_vec[i];
            self.line_pos[i] = (pos + 1) & mask;
        }
        let out_l = ((taps[0] - taps[1]) + (taps[2] - taps[3]) + (taps[4] - taps[5]) + (taps[6] - taps[7])) as f64;
        let out_r = ((taps[0] + taps[1]) - (taps[2] + taps[3]) + (taps[4] + taps[5]) - (taps[6] + taps[7])) as f64;
        let loudest = left.abs().max(right.abs());
        self.since_loud = if loudest >= HOLD_LEVEL { 0 } else { self.since_loud.saturating_add(1) };
        let wet_l = self.dc[0].tick(out_l * Self::OUT_GAIN, self.dc_pole);
        let wet_r = self.dc[1].tick(out_r * Self::OUT_GAIN, self.dc_pole);
        (wet_l as f32, wet_r as f32)
    }
}

impl Processor for Reverb {
    downcastable!();

    fn copy_state_from(&mut self, other: &dyn Processor) -> bool {
        let Some(other) = state_source::<Self>(other) else { return false };
        let diffusers_fit = self.diffusers.iter().flatten().zip(other.diffusers.iter().flatten()).all(|(a, b)| a.fits(b));
        if !diffusers_fit || !buffers_fit(&self.predelay, &other.predelay) || !buffers_fit(&self.lines, &other.lines) {
            return false;
        }
        copy_buffers(&mut self.predelay, &other.predelay);
        self.predelay_pos = other.predelay_pos;
        for (a, b) in self.diffusers.iter_mut().flatten().zip(other.diffusers.iter().flatten()) {
            a.copy_from(b);
        }
        copy_buffers(&mut self.lines, &other.lines);
        self.line_pos = other.line_pos;
        self.mod_phase = other.mod_phase;
        self.damp_state = other.damp_state;
        self.dc = other.dc;
        self.quiet_frames = other.quiet_frames;
        self.awake = other.awake;
        // The values that glide toward this reverb's settings go on from
        // where the old reverb had them.
        self.predelay_now = other.predelay_now;
        self.diffuser_gain = other.diffuser_gain;
        self.t60_now = other.t60_now;
        self.damping_now = other.damping_now;
        self.mix_now = other.mix_now;
        self.since_loud = other.since_loud;
        true
    }

    fn process(&mut self, ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        if self.sample_rate != ctx.sample_rate {
            self.sample_rate = ctx.sample_rate;
            self.build();
        }
        let sr = self.sample_rate;
        let frames = output.len() / ctx.channels.max(1);

        // A reverb with silent input and a tail that has died away outputs
        // silence. It skips the network until input returns, and its state is
        // cleared so it restarts from rest.
        let input = inputs.first().copied().unwrap_or(&[]);
        let input_silent = input.iter().all(|v| v.abs() < Self::SILENCE);
        let rest = (Self::PREDELAY_MAX_SEC * sr) as usize + 2 * (self.line_delay[REVERB_LINES - 1] as usize);
        if input_silent && (!self.awake || self.quiet_frames > rest) {
            self.quiet_frames = self.quiet_frames.saturating_add(frames);
            output.fill(0.0);
            return;
        }
        if !self.awake {
            if self.quiet_frames > rest {
                self.mod_phase = Self::starting_mod_phases();
            } else if self.quiet_frames > 0 {
                let elapsed = self.quiet_frames as f64;
                for i in 0..REVERB_LINES {
                    let start = 2.0 * PI * i as f64 / REVERB_LINES as f64;
                    let w = 2.0 * PI * Self::MOD_RATES[i] * elapsed / sr;
                    let (s, c) = (start + w).sin_cos();
                    self.mod_phase[i] = (c, s);
                }
            }
            self.quiet_frames = 0;
            self.awake = true;
        } else if self.quiet_frames > rest {
            self.reset();
            self.awake = true;
        }

        // Decay time, damping and diffusion glide toward their set values
        // with a 50 ms time constant, one step per block.
        let t60_target = Self::t60_for_size(self.size);
        let gains = Self::diffuser_gains(self.diffusion);
        if self.t60_now != t60_target
            || self.damping_now != self.damping
            || self.diffuser_gain != gains
        {
            let glide = (-(frames as f64) / (0.05 * sr)).exp();
            self.t60_now = t60_target + (self.t60_now - t60_target) * glide;
            self.damping_now = self.damping + (self.damping_now - self.damping) * glide;
            for (now, target) in self.diffuser_gain.iter_mut().zip(gains) {
                *now = target + (*now - target) * glide as f32;
            }
            self.update_filters();
        }

        // Mix and predelay glide per sample.
        let mix_k = 1.0 - (-1.0 / (0.02 * sr)).exp();
        let predelay_k = 1.0 - (-1.0 / (0.05 * sr)).exp();
        let predelay_target = self.predelay_time * sr;
        let mix_target = self.mix;
        let predelay_steady = (predelay_target - self.predelay_now).abs() < 1e-9;
        let (pd_whole, pd_frac) = if predelay_steady {
            let cap = self.predelay[0].len();
            let pos = cap as f64 - self.predelay_now;
            let w = pos as usize;
            (cap.wrapping_sub(w), (pos - w as f64) as f32)
        } else {
            (0, 0.0)
        };
        let mix_steady = (mix_target - self.mix_now).abs() < 1e-9;
        let mix_fixed = self.mix_now as f32;
        let damp_a = self.damp_a.map(|v| v as f32);
        let damp_b = self.damp_b.map(|v| v as f32);
        let mut damp_state = self.damp_state.map(|v| v as f32);

        let ch = ctx.channels;
        if (ch == 1 || ch == 2)
            && predelay_steady
            && mix_steady
            && input.len() >= frames * ch
            && frames <= 256
            && frames < (self.line_delay[0] as usize).saturating_sub(self.mod_depth.ceil() as usize + 4)
        {
            let dry_g = 1.0 - mix_fixed;
            let wet_g = mix_fixed;
            let mut pd_pos = self.predelay_pos;
            let pd_mask = self.predelay[0].len() - 1;
            let [g_early, g_late] = self.diffuser_gain;
            let mod_depth = self.mod_depth as f32;
            let mod_step = self.mod_step;
            let mut mod_phase = self.mod_phase;
            let mut line_pos = self.line_pos;
            let line_delay = self.line_delay.map(|d| d as usize);
            let dc_pole = self.dc_pole;
            let mut dc0 = self.dc[0];
            let mut dc1 = self.dc[1];
            let mut quiet_frames = self.quiet_frames;
            let mut since_loud = self.since_loud;

            // 1. Predelay block into reusable L1 scratch arrays
            let scratch = &mut *self.scratch;
            let dif_l = &mut scratch.dif_l;
            let dif_r = &mut scratch.dif_r;
            {
                let (pd0, pd1) = self.predelay.split_at_mut(1);
                let pd_l = &mut pd0[0];
                let pd_r = &mut pd1[0];
                if ch == 2 {
                    for f in 0..frames {
                        let idx = f * 2;
                        let left = input[idx];
                        let right = input[idx + 1];
                        pd_l[pd_pos] = left;
                        pd_r[pd_pos] = right;
                        let i0 = pd_pos.wrapping_sub(pd_whole) & pd_mask;
                        let i1 = i0.wrapping_add(1) & pd_mask;
                        dif_l[f] = pd_l[i0] + (pd_l[i1] - pd_l[i0]) * pd_frac;
                        dif_r[f] = pd_r[i0] + (pd_r[i1] - pd_r[i0]) * pd_frac;
                        pd_pos = (pd_pos + 1) & pd_mask;
                    }
                } else {
                    for f in 0..frames {
                        let sample = input[f];
                        pd_l[pd_pos] = sample;
                        pd_r[pd_pos] = sample;
                        let i0 = pd_pos.wrapping_sub(pd_whole) & pd_mask;
                        let i1 = i0.wrapping_add(1) & pd_mask;
                        let pre = pd_l[i0] + (pd_l[i1] - pd_l[i0]) * pd_frac;
                        dif_l[f] = pre;
                        dif_r[f] = pre;
                        pd_pos = (pd_pos + 1) & pd_mask;
                    }
                }
            }
            self.predelay_pos = pd_pos;

            // 2. Block-wise input diffusion (vectorized per allpass stage)
            {
                let (diff0, diff1) = self.diffusers.split_at_mut(1);
                let d0 = &mut diff0[0];
                let d1 = &mut diff1[0];
                let dl = &mut dif_l[..frames];
                d0[0].process_block(dl, g_early);
                d0[1].process_block(dl, g_early);
                d0[2].process_block(dl, g_late);
                d0[3].process_block(dl, g_late);
                let dr = &mut dif_r[..frames];
                d1[0].process_block(dr, g_early);
                d1[1].process_block(dr, g_early);
                d1[2].process_block(dr, g_late);
                d1[3].process_block(dr, g_late);
            }

            // 3. Read all 8 modulated FDN lines (contiguous branchless Hermite fast
            //    path checked in O(1) via endpoints, since sin moves < 0.04 rad/block).
            let taps = &mut scratch.taps;
            let mod_block_step = self.mod_block_step;
            let mod_sub64_step = self.mod_sub64_step;
            for i in 0..REVERB_LINES {
                let line = &self.lines[i];
                let cap = line.len();
                let mask = cap - 1;
                let nominal = line_delay[i];
                let pos0 = line_pos[i];
                let (c0, s0) = mod_phase[i];
                let (bc, bs) = if frames == 256 {
                    mod_block_step[i]
                } else {
                    let bw = 2.0 * PI * Self::MOD_RATES[i] * (frames as f64) / sr;
                    (bw.cos(), bw.sin())
                };
                let c_end = c0 * bc - s0 * bs;
                let s_end = s0 * bc + c0 * bs;
                mod_phase[i] = (c_end, s_end);

                let (sc_f64, ss_f64) = mod_step[i];
                let sc = sc_f64 as f32;
                let ss = ss_f64 as f32;
                // Process in 64-sample sub-blocks: reduces integer-boundary crossings
                // 4x and lets `s(f)` be linearized to <6e-5 samples (>110 dB SNR),
                // removing the loop-carried phasor dependency so Hermite cubics
                // auto-vectorize in 4-wide NEON.
                let t_out = &mut taps[i][..frames];
                let mut offset = 0usize;
                let mut cur_c = c0;
                let mut cur_s = s0;
                let mut cur_pos = pos0;
                while offset < frames {
                    let sub = (frames - offset).min(64);
                    let (sub_c, sub_s) = if sub == 64 {
                        mod_sub64_step[i]
                    } else {
                        let ws = 2.0 * PI * Self::MOD_RATES[i] * (sub as f64) / sr;
                        (ws.cos(), ws.sin())
                    };
                    let next_c = cur_c * sub_c - cur_s * sub_s;
                    let next_s = cur_s * sub_c + cur_c * sub_s;
                    let s_start = cur_s as f32;
                    let s_finish = next_s as f32;
                    let first_int = (mod_depth * s_start + 32.0) as usize;
                    let end_int = (mod_depth * s_finish + 32.0) as usize;
                    let monotonic =
                        (cur_c >= 0.0 && next_c >= 0.0) || (cur_c <= 0.0 && next_c <= 0.0);
                    let start_i1 = cur_pos
                        .wrapping_sub(nominal)
                        .wrapping_add(31)
                        .wrapping_sub(first_int)
                        & mask;
                    let out_slice = &mut t_out[offset..offset + sub];
                    if monotonic
                        && first_int == end_int
                        && start_i1 >= 1
                        && start_i1 + sub + 1 <= mask
                    {
                        let s0 = &line[start_i1 - 1..start_i1 - 1 + sub];
                        let s1 = &line[start_i1..start_i1 + sub];
                        let s2 = &line[start_i1 + 1..start_i1 + 1 + sub];
                        let s3 = &line[start_i1 + 2..start_i1 + 2 + sub];
                        let base_frac = first_int as f32 - 31.0 - mod_depth * s_start;
                        let d_frac = -mod_depth * (s_finish - s_start) / (sub as f32);
                        for (f, ((((out, &y0), &y1), &y2), &y3)) in out_slice
                            .iter_mut()
                            .zip(s0)
                            .zip(s1)
                            .zip(s2)
                            .zip(s3)
                            .enumerate()
                        {
                            let frac = base_frac + (f as f32) * d_frac;
                            let c1 = 0.5 * (y2 - y0);
                            let c2 = y0 - 2.5 * y1 + 2.0 * y2 - 0.5 * y3;
                            let c3 = 0.5 * (y3 - y0) + 1.5 * (y1 - y2);
                            *out = ((c3 * frac + c2) * frac + c1) * frac + y1;
                        }
                    } else {
                        let mut c = s_start.mul_add(0.0, cur_c as f32);
                        let mut s = s_start;
                        let mut pos = cur_pos;
                        for f in 0..sub {
                            out_slice[f] =
                                read_cubic_pow2_offset(line, mask, pos, nominal, mod_depth * s);
                            let nc = c * sc - s * ss;
                            s = s * sc + c * ss;
                            c = nc;
                            pos = (pos + 1) & mask;
                        }
                    }
                    cur_c = next_c;
                    cur_s = next_s;
                    cur_pos = (cur_pos + sub) & mask;
                    offset += sub;
                }
            }

            // 4. Fused 8-lane damping IIR + Hadamard mix + input injection +
            //    wet tap sums across the block (uses 8-wide NEON on aarch64).
            const NORM: f32 = std::f32::consts::FRAC_1_SQRT_2 * 0.5;
            const IN_G: f32 = Reverb::IN_GAIN as f32;
            let fb = &mut scratch.fb;
            let [t0, t1, t2, t3, t4, t5, t6, t7] = taps;
            let [fb0, fb1, fb2, fb3, fb4, fb5, fb6, fb7] = fb;
            let mut wet_l_sum = [0.0f32; 256];
            let mut wet_r_sum = [0.0f32; 256];

            #[cfg(target_arch = "aarch64")]
            {
                use std::arch::aarch64::*;
                unsafe {
                    let da_lo = vld1q_f32(damp_a.as_ptr());
                    let da_hi = vld1q_f32(damp_a.as_ptr().add(4));
                    let db_lo = vld1q_f32(damp_b.as_ptr());
                    let db_hi = vld1q_f32(damp_b.as_ptr().add(4));
                    let mut d_lo = vld1q_f32(damp_state.as_ptr());
                    let mut d_hi = vld1q_f32(damp_state.as_ptr().add(4));
                    let vnorm = vdupq_n_f32(NORM);

                    let mut f = 0usize;
                    while f + 4 <= frames {
                        let v0 = vld1q_f32(t0.as_ptr().add(f));
                        let v1 = vld1q_f32(t1.as_ptr().add(f));
                        let v2 = vld1q_f32(t2.as_ptr().add(f));
                        let v3 = vld1q_f32(t3.as_ptr().add(f));
                        let v4 = vld1q_f32(t4.as_ptr().add(f));
                        let v5 = vld1q_f32(t5.as_ptr().add(f));
                        let v6 = vld1q_f32(t6.as_ptr().add(f));
                        let v7 = vld1q_f32(t7.as_ptr().add(f));

                        // Compute 4 frames of wet L/R sums directly in 4-wide NEON.
                        let wl = vaddq_f32(
                            vaddq_f32(vsubq_f32(v0, v1), vsubq_f32(v2, v3)),
                            vaddq_f32(vsubq_f32(v4, v5), vsubq_f32(v6, v7)),
                        );
                        let wr = vaddq_f32(
                            vsubq_f32(vaddq_f32(v0, v1), vaddq_f32(v2, v3)),
                            vsubq_f32(vaddq_f32(v4, v5), vaddq_f32(v6, v7)),
                        );
                        vst1q_f32(wet_l_sum.as_mut_ptr().add(f), wl);
                        vst1q_f32(wet_r_sum.as_mut_ptr().add(f), wr);

                        // 4x4 transpose (v0..v3) -> 4 frames of [t0..t3]
                        let a0 = vtrn1q_f32(v0, v1);
                        let a1 = vtrn2q_f32(v0, v1);
                        let a2 = vtrn1q_f32(v2, v3);
                        let a3 = vtrn2q_f32(v2, v3);
                        let lo_frames = [
                            vreinterpretq_f32_f64(vzip1q_f64(vreinterpretq_f64_f32(a0), vreinterpretq_f64_f32(a2))),
                            vreinterpretq_f32_f64(vzip1q_f64(vreinterpretq_f64_f32(a1), vreinterpretq_f64_f32(a3))),
                            vreinterpretq_f32_f64(vzip2q_f64(vreinterpretq_f64_f32(a0), vreinterpretq_f64_f32(a2))),
                            vreinterpretq_f32_f64(vzip2q_f64(vreinterpretq_f64_f32(a1), vreinterpretq_f64_f32(a3))),
                        ];
                        // 4x4 transpose (v4..v7) -> 4 frames of [t4..t7]
                        let b0 = vtrn1q_f32(v4, v5);
                        let b1 = vtrn2q_f32(v4, v5);
                        let b2 = vtrn1q_f32(v6, v7);
                        let b3 = vtrn2q_f32(v6, v7);
                        let hi_frames = [
                            vreinterpretq_f32_f64(vzip1q_f64(vreinterpretq_f64_f32(b0), vreinterpretq_f64_f32(b2))),
                            vreinterpretq_f32_f64(vzip1q_f64(vreinterpretq_f64_f32(b1), vreinterpretq_f64_f32(b3))),
                            vreinterpretq_f32_f64(vzip2q_f64(vreinterpretq_f64_f32(b0), vreinterpretq_f64_f32(b2))),
                            vreinterpretq_f32_f64(vzip2q_f64(vreinterpretq_f64_f32(b1), vreinterpretq_f64_f32(b3))),
                        ];

                        let mut out_lo = [vnorm; 4];
                        let mut out_hi = [vnorm; 4];
                        for k in 0..4 {
                            d_lo = vfmaq_f32(vmulq_f32(db_lo, lo_frames[k]), da_lo, d_lo);
                            d_hi = vfmaq_f32(vmulq_f32(db_hi, hi_frames[k]), da_hi, d_hi);

                            // 8-point Walsh-Hadamard transform in 2 NEON vectors
                            let s_lo = vaddq_f32(d_lo, d_hi);
                            let s_hi = vsubq_f32(d_lo, d_hi);

                            let sw_lo = vextq_f32::<2>(s_lo, s_lo);
                            let p_lo = vaddq_f32(s_lo, sw_lo);
                            let m_lo = vsubq_f32(s_lo, sw_lo);
                            let t_lo = vcombine_f32(vget_low_f32(p_lo), vget_low_f32(m_lo));

                            let sw_hi = vextq_f32::<2>(s_hi, s_hi);
                            let p_hi = vaddq_f32(s_hi, sw_hi);
                            let m_hi = vsubq_f32(s_hi, sw_hi);
                            let t_hi = vcombine_f32(vget_low_f32(p_hi), vget_low_f32(m_hi));

                            let r_lo = vrev64q_f32(t_lo);
                            let h_lo = vtrn1q_f32(vaddq_f32(t_lo, r_lo), vsubq_f32(t_lo, r_lo));
                            let r_hi = vrev64q_f32(t_hi);
                            let h_hi = vtrn1q_f32(vaddq_f32(t_hi, r_hi), vsubq_f32(t_hi, r_hi));

                            let in_l = dif_l[f + k] * IN_G;
                            let in_r = dif_r[f + k] * IN_G;
                            let in_pp = in_l + in_r;
                            let in_pm = in_l - in_r;
                            let inj_lo = vld1q_f32([in_pp, in_pm, in_pm, in_pp].as_ptr());
                            let inj_hi = vld1q_f32([-in_pm, -in_pp, -in_pp, -in_pm].as_ptr());
                            out_lo[k] = vfmaq_f32(inj_lo, h_lo, vnorm);
                            out_hi[k] = vfmaq_f32(inj_hi, h_hi, vnorm);
                        }

                        // Transpose out_lo[0..4] back to fb0..fb3
                        let c0 = vtrn1q_f32(out_lo[0], out_lo[1]);
                        let c1 = vtrn2q_f32(out_lo[0], out_lo[1]);
                        let c2 = vtrn1q_f32(out_lo[2], out_lo[3]);
                        let c3 = vtrn2q_f32(out_lo[2], out_lo[3]);
                        vst1q_f32(fb0.as_mut_ptr().add(f), vreinterpretq_f32_f64(vzip1q_f64(vreinterpretq_f64_f32(c0), vreinterpretq_f64_f32(c2))));
                        vst1q_f32(fb1.as_mut_ptr().add(f), vreinterpretq_f32_f64(vzip1q_f64(vreinterpretq_f64_f32(c1), vreinterpretq_f64_f32(c3))));
                        vst1q_f32(fb2.as_mut_ptr().add(f), vreinterpretq_f32_f64(vzip2q_f64(vreinterpretq_f64_f32(c0), vreinterpretq_f64_f32(c2))));
                        vst1q_f32(fb3.as_mut_ptr().add(f), vreinterpretq_f32_f64(vzip2q_f64(vreinterpretq_f64_f32(c1), vreinterpretq_f64_f32(c3))));

                        // Transpose out_hi[0..4] back to fb4..fb7
                        let e0 = vtrn1q_f32(out_hi[0], out_hi[1]);
                        let e1 = vtrn2q_f32(out_hi[0], out_hi[1]);
                        let e2 = vtrn1q_f32(out_hi[2], out_hi[3]);
                        let e3 = vtrn2q_f32(out_hi[2], out_hi[3]);
                        vst1q_f32(fb4.as_mut_ptr().add(f), vreinterpretq_f32_f64(vzip1q_f64(vreinterpretq_f64_f32(e0), vreinterpretq_f64_f32(e2))));
                        vst1q_f32(fb5.as_mut_ptr().add(f), vreinterpretq_f32_f64(vzip1q_f64(vreinterpretq_f64_f32(e1), vreinterpretq_f64_f32(e3))));
                        vst1q_f32(fb6.as_mut_ptr().add(f), vreinterpretq_f32_f64(vzip2q_f64(vreinterpretq_f64_f32(e0), vreinterpretq_f64_f32(e2))));
                        vst1q_f32(fb7.as_mut_ptr().add(f), vreinterpretq_f32_f64(vzip2q_f64(vreinterpretq_f64_f32(e1), vreinterpretq_f64_f32(e3))));
                        f += 4;
                    }
                    vst1q_f32(damp_state.as_mut_ptr(), d_lo);
                    vst1q_f32(damp_state.as_mut_ptr().add(4), d_hi);
                    if f < frames {
                        let [da0, da1, da2, da3, da4, da5, da6, da7] = damp_a;
                        let [db0, db1, db2, db3, db4, db5, db6, db7] = damp_b;
                        let [mut ds0, mut ds1, mut ds2, mut ds3, mut ds4, mut ds5, mut ds6, mut ds7] = damp_state;
                        for f in f..frames {
                            wet_l_sum[f] = (t0[f] - t1[f]) + (t2[f] - t3[f]) + (t4[f] - t5[f]) + (t6[f] - t7[f]);
                            wet_r_sum[f] = (t0[f] + t1[f]) - (t2[f] + t3[f]) + (t4[f] + t5[f]) - (t6[f] + t7[f]);
                            ds0 = db0 * t0[f] + da0 * ds0;
                            ds1 = db1 * t1[f] + da1 * ds1;
                            ds2 = db2 * t2[f] + da2 * ds2;
                            ds3 = db3 * t3[f] + da3 * ds3;
                            ds4 = db4 * t4[f] + da4 * ds4;
                            ds5 = db5 * t5[f] + da5 * ds5;
                            ds6 = db6 * t6[f] + da6 * ds6;
                            ds7 = db7 * t7[f] + da7 * ds7;
                            let (a0, a1) = (ds0 + ds1, ds0 - ds1);
                            let (a2, a3) = (ds2 + ds3, ds2 - ds3);
                            let (a4, a5) = (ds4 + ds5, ds4 - ds5);
                            let (a6, a7) = (ds6 + ds7, ds6 - ds7);
                            let (b0, b2) = (a0 + a2, a0 - a2);
                            let (b1, b3) = (a1 + a3, a1 - a3);
                            let (b4, b6) = (a4 + a6, a4 - a6);
                            let (b5, b7) = (a5 + a7, a5 - a7);
                            let in_l = dif_l[f] * IN_G;
                            let in_r = dif_r[f] * IN_G;
                            let in_pp = in_l + in_r;
                            let in_pm = in_l - in_r;
                            fb0[f] = (b0 + b4) * NORM + in_pp;
                            fb1[f] = (b1 + b5) * NORM + in_pm;
                            fb2[f] = (b2 + b6) * NORM + in_pm;
                            fb3[f] = (b3 + b7) * NORM + in_pp;
                            fb4[f] = (b0 - b4) * NORM - in_pm;
                            fb5[f] = (b1 - b5) * NORM - in_pp;
                            fb6[f] = (b2 - b6) * NORM - in_pp;
                            fb7[f] = (b3 - b7) * NORM - in_pm;
                        }
                        damp_state = [ds0, ds1, ds2, ds3, ds4, ds5, ds6, ds7];
                    }
                }
            }
            #[cfg(not(target_arch = "aarch64"))]
            {
                let [da0, da1, da2, da3, da4, da5, da6, da7] = damp_a;
                let [db0, db1, db2, db3, db4, db5, db6, db7] = damp_b;
                let [mut ds0, mut ds1, mut ds2, mut ds3, mut ds4, mut ds5, mut ds6, mut ds7] = damp_state;
                for f in 0..frames {
                    wet_l_sum[f] = (t0[f] - t1[f]) + (t2[f] - t3[f]) + (t4[f] - t5[f]) + (t6[f] - t7[f]);
                    wet_r_sum[f] = (t0[f] + t1[f]) - (t2[f] + t3[f]) + (t4[f] + t5[f]) - (t6[f] + t7[f]);
                    ds0 = db0 * t0[f] + da0 * ds0;
                    ds1 = db1 * t1[f] + da1 * ds1;
                    ds2 = db2 * t2[f] + da2 * ds2;
                    ds3 = db3 * t3[f] + da3 * ds3;
                    ds4 = db4 * t4[f] + da4 * ds4;
                    ds5 = db5 * t5[f] + da5 * ds5;
                    ds6 = db6 * t6[f] + da6 * ds6;
                    ds7 = db7 * t7[f] + da7 * ds7;
                    let (a0, a1) = (ds0 + ds1, ds0 - ds1);
                    let (a2, a3) = (ds2 + ds3, ds2 - ds3);
                    let (a4, a5) = (ds4 + ds5, ds4 - ds5);
                    let (a6, a7) = (ds6 + ds7, ds6 - ds7);
                    let (b0, b2) = (a0 + a2, a0 - a2);
                    let (b1, b3) = (a1 + a3, a1 - a3);
                    let (b4, b6) = (a4 + a6, a4 - a6);
                    let (b5, b7) = (a5 + a7, a5 - a7);
                    let in_l = dif_l[f] * IN_G;
                    let in_r = dif_r[f] * IN_G;
                    let in_pp = in_l + in_r;
                    let in_pm = in_l - in_r;
                    fb0[f] = (b0 + b4) * NORM + in_pp;
                    fb1[f] = (b1 + b5) * NORM + in_pm;
                    fb2[f] = (b2 + b6) * NORM + in_pm;
                    fb3[f] = (b3 + b7) * NORM + in_pp;
                    fb4[f] = (b0 - b4) * NORM - in_pm;
                    fb5[f] = (b1 - b5) * NORM - in_pp;
                    fb6[f] = (b2 - b6) * NORM - in_pp;
                    fb7[f] = (b3 - b7) * NORM - in_pm;
                }
                damp_state = [ds0, ds1, ds2, ds3, ds4, ds5, ds6, ds7];
            }

            // 5. Write feedback back into the 8 ring buffers in 1-2 contiguous copies
            for i in 0..REVERB_LINES {
                let line = &mut self.lines[i];
                let cap = line.len();
                let pos = line_pos[i];
                let first = frames.min(cap - pos);
                line[pos..pos + first].copy_from_slice(&fb[i][..first]);
                if first < frames {
                    line[..frames - first].copy_from_slice(&fb[i][first..frames]);
                }
                line_pos[i] = (pos + frames) & (cap - 1);
            }

            // 6. DC block and mix dry/wet (wet tap sums already computed in Step 4)
            let mut block_loudest = 0.0f32;
            let mut block_loud = 0.0f32;
            if ch == 2 {
                for f in 0..frames {
                    let idx = f * 2;
                    let left = input[idx];
                    let right = input[idx + 1];
                    let loudest = left.abs().max(right.abs());
                    block_loudest = block_loudest.max(loudest);
                    let wet_l = dc0.tick_fast(wet_l_sum[f] as f64 * Self::OUT_GAIN, dc_pole) as f32;
                    let wet_r = dc1.tick_fast(wet_r_sum[f] as f64 * Self::OUT_GAIN, dc_pole) as f32;
                    block_loud = block_loud.max(wet_l.abs().max(wet_r.abs()));
                    output[idx] = left * dry_g + wet_l * wet_g;
                    output[idx + 1] = right * dry_g + wet_r * wet_g;
                }
            } else {
                for f in 0..frames {
                    let left = input[f];
                    block_loudest = block_loudest.max(left.abs());
                    let wet_l = dc0.tick_fast(wet_l_sum[f] as f64 * Self::OUT_GAIN, dc_pole) as f32;
                    let wet_r = dc1.tick_fast(wet_r_sum[f] as f64 * Self::OUT_GAIN, dc_pole) as f32;
                    block_loud = block_loud.max(wet_l.abs().max(wet_r.abs()));
                    output[f] = left * dry_g + wet_l * wet_g;
                }
            }
            since_loud = if block_loudest >= HOLD_LEVEL {
                0
            } else {
                since_loud.saturating_add(frames)
            };
            quiet_frames = if block_loudest.max(block_loud) < Self::SILENCE {
                quiet_frames.saturating_add(frames)
            } else {
                0
            };

            dc0.y1 = flush_tiny(dc0.y1);
            dc1.y1 = flush_tiny(dc1.y1);
            self.mod_phase = mod_phase;
            self.line_pos = line_pos;
            self.dc = [dc0, dc1];
            self.quiet_frames = quiet_frames;
            self.since_loud = since_loud;
            for i in 0..REVERB_LINES {
                self.damp_state[i] = flush_tiny(damp_state[i] as f64);
            }
            return;
        }

        process_stereo_frames(ctx, inputs, output, |left, right| {
            let (wet_l, wet_r) = self.tick(
                left,
                right,
                predelay_target,
                predelay_k,
                predelay_steady,
                pd_whole,
                pd_frac,
                &damp_a,
                &damp_b,
                &mut damp_state,
            );
            let loud = left.abs().max(right.abs()).max(wet_l.abs()).max(wet_r.abs());
            self.quiet_frames = if loud < Self::SILENCE { self.quiet_frames + 1 } else { 0 };
            let mix = if mix_steady {
                mix_fixed
            } else {
                self.mix_now += (mix_target - self.mix_now) * mix_k;
                self.mix_now as f32
            };
            (left * (1.0 - mix) + wet_l * mix, right * (1.0 - mix) + wet_r * mix)
        });
        for i in 0..REVERB_LINES {
            self.damp_state[i] = flush_tiny(damp_state[i] as f64);
        }
    }

    fn prepare(&mut self, sample_rate: f64, _max_frames: usize) {
        if self.sample_rate != sample_rate {
            self.sample_rate = sample_rate;
            self.build();
        }
    }

    /// A reverb's tail decays without gaps, so the engine hears when it has
    /// faded. Only the predelay can hold sound while the output is silent:
    /// the reverb holds sound until the predelay has passed since the last
    /// loud input.
    fn holds_sound(&self) -> bool {
        self.since_loud <= self.predelay[0].len()
    }

    fn set_param(&mut self, name: &str, value: f32) {
        match name {
            "size" | "room" => {
                self.size = (value as f64).clamp(0.1, 2.0);
                if !self.predelay_is_manual {
                    self.predelay_time = Self::default_predelay_seconds(self.size);
                }
            }
            "damping" | "damp" => self.damping = (value as f64).clamp(0.0, 1.0),
            "mix" | "wet" => self.mix = (value as f64).clamp(0.0, 1.0),
            "diffusion" | "diff" => self.diffusion = (value as f64).clamp(0.0, 1.0),
            "predelay" | "pre_delay" | "pre" => {
                self.predelay_time = (value as f64).clamp(0.0, Self::PREDELAY_MAX_SEC);
                self.predelay_is_manual = true;
            }
            "predelay_ms" | "pre_ms" => {
                self.predelay_time = ((value as f64) * 0.001).clamp(0.0, Self::PREDELAY_MAX_SEC);
                self.predelay_is_manual = true;
            }
            _ => {}
        }
    }

    fn reset(&mut self) {
        for side in &mut self.predelay {
            side.fill(0.0);
        }
        for side in &mut self.diffusers {
            for ap in side.iter_mut() {
                ap.clear();
            }
        }
        for line in &mut self.lines {
            line.fill(0.0);
        }
        self.damp_state = [0.0; REVERB_LINES];
        self.dc = [DcBlocker::default(); 2];
        self.quiet_frames = 0;
        self.awake = false;
        self.since_loud = usize::MAX;
        // A reset reverb sounds the same as a new one.
        self.mod_phase = Self::starting_mod_phases();
    }

    fn debug_name(&self) -> &'static str {
        "Reverb"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        let mut cloned = Reverb::with_sample_rate(self.size, self.damping, self.mix, self.sample_rate)
            .with_diffusion(self.diffusion);
        cloned.predelay_time = self.predelay_time;
        cloned.predelay_is_manual = self.predelay_is_manual;
        cloned.predelay_now = self.predelay_time * self.sample_rate;
        Some(Box::new(cloned))
    }
}

/// The largest of the last `window` values pushed, in constant time per
/// push. Keeps a queue of candidates in falling order in a fixed ring.
struct SlidingMax {
    values: Vec<f64>,
    stamps: Vec<u64>,
    head: usize,
    len: usize,
    window: u64,
    count: u64,
}

impl SlidingMax {
    fn new(window: usize) -> Self {
        let cap = (window.max(1) + 1).next_power_of_two();
        Self { values: vec![0.0; cap], stamps: vec![0; cap], head: 0, len: 0, window: window.max(1) as u64, count: 0 }
    }

    /// Whether [`SlidingMax::copy_from`] can take over `other`: a ring of
    /// the same length and the same window.
    fn fits(&self, other: &Self) -> bool {
        self.values.len() == other.values.len() && self.window == other.window
    }

    /// Take over the values `other` holds, without allocating.
    fn copy_from(&mut self, other: &Self) {
        self.values.copy_from_slice(&other.values);
        self.stamps.copy_from_slice(&other.stamps);
        self.head = other.head;
        self.len = other.len;
        self.count = other.count;
    }

    /// Push `value` and return the largest value among the last `window`.
    #[inline(always)]
    fn push(&mut self, value: f64) -> f64 {
        let mask = self.values.len() - 1;
        while self.len > 0 {
            let back = (self.head + self.len - 1) & mask;
            if self.values[back] <= value {
                self.len -= 1;
            } else {
                break;
            }
        }
        let slot = (self.head + self.len) & mask;
        self.values[slot] = value;
        self.stamps[slot] = self.count;
        self.len += 1;
        while self.stamps[self.head] + self.window <= self.count {
            self.head = (self.head + 1) & mask;
            self.len -= 1;
        }
        self.count += 1;
        self.values[self.head]
    }

    /// Largest value currently inside the window (0.0 if empty).
    #[inline]
    fn current_max(&self) -> f64 {
        if self.len == 0 { 0.0 } else { self.values[self.head] }
    }

    fn clear(&mut self) {
        self.head = 0;
        self.len = 0;
        self.count = 0;
    }
}

/// Gain reduction in dB that a compressor's static curve gives a level of
/// `level_db`: none below the knee, `(1 - 1/ratio)` dB per dB over the
/// threshold above it, and a quadratic curve `knee` dB wide centred on the
/// threshold between the two. A knee of 0 is a hard knee.
#[inline]
pub fn knee_reduction_db(level_db: f64, threshold: f64, ratio: f64, knee: f64) -> f64 {
    let over = level_db - threshold;
    let slope = 1.0 - 1.0 / ratio;
    if 2.0 * over <= -knee {
        0.0
    } else if 2.0 * over.abs() < knee {
        let x = over + knee * 0.5;
        slope * x * x / (2.0 * knee)
    } else {
        slope * over
    }
}

/// What a compressor's level detector measures.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Detector {
    /// The top of an envelope that follows the louder channel's peaks.
    Peak,
    /// The root mean square of the louder channel over a sliding window.
    Rms,
}

/// The peak detector of a compressor: an envelope that follows the louder
/// channel with the attack and release times, held at its top over the last
/// 12 ms, so the level of any tone above about 40 Hz is steady within a
/// cycle and a fast attack still catches a drum hit.
pub(crate) struct PeakDetector {
    envelope: f64,
    hold: SlidingMax,
}

impl PeakDetector {
    const HOLD_SECONDS: f64 = 0.012;

    pub(crate) fn new(sample_rate: f64) -> Self {
        Self { envelope: 0.0, hold: SlidingMax::new(Self::hold_len(sample_rate)) }
    }

    pub(crate) fn fits(&self, other: &Self) -> bool {
        self.hold.fits(&other.hold)
    }

    /// Take over the envelope and the held peaks of `other`.
    pub(crate) fn copy_from(&mut self, other: &Self) {
        self.envelope = other.envelope;
        self.hold.copy_from(&other.hold);
    }

    fn hold_len(sample_rate: f64) -> usize {
        (Self::HOLD_SECONDS * sample_rate).round().max(1.0) as usize
    }

    /// Follow one frame's level `x` and return the detected level.
    #[inline]
    pub(crate) fn push(&mut self, x: f64, attack_coef: f64, release_coef: f64) -> f64 {
        let coef = if x > self.envelope { attack_coef } else { release_coef };
        self.envelope = coef * self.envelope + (1.0 - coef) * x;
        self.hold.push(self.envelope)
    }

    pub(crate) fn clear(&mut self) {
        self.envelope = 0.0;
        self.hold.clear();
    }
}

/// The mean square of a signal over a sliding window, from a ring of squares
/// and their running sum. The sum is added up again each time the ring wraps,
/// so rounding cannot build up.
///
/// The ring holds the window it was made for. A longer window set later is
/// cut to that length, because the ring cannot grow while audio runs.
struct RmsWindow {
    squares: Vec<f64>,
    len: usize,
    pos: usize,
    sum: f64,
}

impl RmsWindow {
    /// The longest window, in seconds.
    const MAX_SECONDS: f64 = 1.0;

    /// A window of `seconds`. With `used` false it holds no ring, for a
    /// compressor in peak mode.
    fn new(seconds: f64, sample_rate: f64, used: bool) -> Self {
        let capacity = if used { (seconds * sample_rate).round().max(1.0) as usize } else { 1 };
        let mut window = Self { squares: vec![0.0; capacity], len: 1, pos: 0, sum: 0.0 };
        window.set_seconds(seconds, sample_rate);
        window
    }

    /// Whether [`RmsWindow::copy_from`] can take over `other`: a ring and a
    /// window of the same lengths.
    fn fits(&self, other: &Self) -> bool {
        self.squares.len() == other.squares.len() && self.len == other.len
    }

    /// Take over the squares and their sum, without allocating.
    fn copy_from(&mut self, other: &Self) {
        self.squares.copy_from_slice(&other.squares);
        self.pos = other.pos;
        self.sum = other.sum;
    }

    fn set_seconds(&mut self, seconds: f64, sample_rate: f64) {
        let len = (seconds * sample_rate).round().max(1.0) as usize;
        self.len = len.min(self.squares.len());
        self.clear();
    }

    #[inline]
    fn push(&mut self, square: f64) -> f64 {
        self.sum += square - self.squares[self.pos];
        self.squares[self.pos] = square;
        self.pos += 1;
        if self.pos == self.len {
            self.pos = 0;
            self.sum = self.squares[..self.len].iter().sum();
        }
        (self.sum / self.len as f64).max(0.0)
    }

    fn clear(&mut self) {
        self.squares.fill(0.0);
        self.pos = 0;
        self.sum = 0.0;
    }
}

/// Stereo compressor with a soft knee and gain smoothing in decibels.
///
/// The detector reads the louder of the two channels, after an optional
/// high-pass filter (fourth-order Butterworth, 24 dB per octave), so a kick
/// or a bass note does not pull the whole mix down. In peak mode an
/// envelope follows the louder channel with the attack and release times,
/// and the detected level is the top of that envelope over the last 12 ms.
/// In RMS mode the level is the root mean square over a sliding window. The
/// static curve turns the level into a gain reduction in decibels, with a
/// soft knee `knee` dB wide around the threshold (see
/// [`knee_reduction_db`]). The reduction rises with the attack time and
/// falls with the release time, both as one-pole curves in decibels. One gain
/// applies to both channels, so the stereo image stays in place.
///
/// The compressed signal gets the makeup gain, and automatic makeup adds the
/// reduction the curve gives a level halfway between the threshold and
/// 0 dBFS. A mix below 1 blends the compressed signal with the input
/// (parallel compression): `out = input + mix · (compressed - input)`.
pub struct Compressor {
    threshold: f64, // dB
    ratio: f64,
    attack: f64,    // seconds
    release: f64,   // seconds
    makeup: f64,    // dB
    knee: f64,      // dB
    detector: Detector,
    /// RMS window in seconds.
    window: f64,
    /// Cutoff of the detector's high-pass filter in Hz. 0 turns it off.
    detector_hpf: f64,
    /// Share of the compressed signal in the output, 0 to 1.
    mix: f64,
    auto_makeup: bool,
    /// Gain reduction in use, in dB.
    reduction: f64,
    peak: PeakDetector,
    rms: RmsWindow,
    hpf_coeffs: crate::stdlib::biquad::Coeffs,
    hpf_coeffs_2: crate::stdlib::biquad::Coeffs,
    hpf_state: [[crate::stdlib::biquad::Section; 2]; MAX_CHANNELS],
    sample_rate: f64,
    meter: crate::audio::meter::GainReductionMeter,
    block: crate::audio::meter::BlockReduction,
    /// The threshold, ratio, makeup, knee and mix, while a hand moves them.
    glide: [Glide; 5],
}

impl Compressor {
    const DEFAULT_KNEE_DB: f64 = 6.0;
    const DEFAULT_WINDOW_SECONDS: f64 = 0.05;

    pub fn new(threshold: f64, ratio: f64, attack: f64, release: f64) -> Self {
        let sample_rate = 44100.0;
        let mut compressor = Self {
            threshold,
            ratio: ratio.max(1.0),
            attack: attack.max(0.0001),
            release: release.max(0.001),
            makeup: 0.0,
            knee: Self::DEFAULT_KNEE_DB,
            detector: Detector::Peak,
            window: Self::DEFAULT_WINDOW_SECONDS,
            detector_hpf: 0.0,
            mix: 1.0,
            auto_makeup: false,
            reduction: 0.0,
            peak: PeakDetector::new(sample_rate),
            rms: RmsWindow::new(Self::DEFAULT_WINDOW_SECONDS, sample_rate, false),
            hpf_coeffs: crate::stdlib::biquad::Coeffs::IDENTITY,
            hpf_coeffs_2: crate::stdlib::biquad::Coeffs::IDENTITY,
            hpf_state: Default::default(),
            sample_rate,
            meter: crate::audio::meter::GainReductionMeter::new(),
            block: Default::default(),
            glide: [Glide::new(0.0); 5],
        };
        compressor.update_hpf();
        compressor
    }

    pub fn with_makeup(mut self, makeup: f64) -> Self {
        self.makeup = makeup;
        self
    }

    /// Set the width of the soft knee in dB. 0 gives a hard knee.
    pub fn with_knee(mut self, knee_db: f64) -> Self {
        self.knee = knee_db.max(0.0);
        self
    }

    /// Measure the level as peaks or as RMS over `window` seconds (1 ms to
    /// 1 s).
    pub fn with_detector(mut self, detector: Detector, window: f64) -> Self {
        self.detector = detector;
        self.window = window.clamp(0.001, RmsWindow::MAX_SECONDS);
        self.rms = RmsWindow::new(self.window, self.sample_rate, detector == Detector::Rms);
        self
    }

    /// High-pass the detector's input at `freq` Hz. 0 turns the filter off.
    pub fn with_detector_hpf(mut self, freq: f64) -> Self {
        self.detector_hpf = freq.max(0.0);
        self.update_hpf();
        self
    }

    /// Blend the compressed signal with the input: 1 is fully compressed,
    /// 0 is the input unchanged.
    pub fn with_mix(mut self, mix: f64) -> Self {
        self.mix = mix.clamp(0.0, 1.0);
        self
    }

    /// Add the reduction the curve gives a level halfway between the
    /// threshold and 0 dBFS to the makeup gain.
    pub fn with_auto_makeup(mut self, on: bool) -> Self {
        self.auto_makeup = on;
        self
    }

    /// Gain reduction in dB for an input level in dB.
    #[inline]
    fn reduction_db(&self, level_db: f64) -> f64 {
        knee_reduction_db(level_db, self.threshold, self.ratio, self.knee)
    }

    /// The makeup gain in dB, with the automatic part when it is on.
    pub fn total_makeup_db(&self) -> f64 {
        let auto = if self.auto_makeup && self.threshold < 0.0 { self.reduction_db(self.threshold / 2.0) } else { 0.0 };
        self.makeup + auto
    }

    fn update_hpf(&mut self) {
        use crate::stdlib::biquad::Coeffs;
        if self.detector_hpf > 0.0 {
            // A fourth-order Butterworth high-pass: two sections with the Q
            // of each pole pair.
            self.hpf_coeffs = Coeffs::high_pass(self.detector_hpf, 0.541_196_100_146_197, self.sample_rate);
            self.hpf_coeffs_2 = Coeffs::high_pass(self.detector_hpf, 1.306_562_964_876_376_7, self.sample_rate);
        } else {
            self.hpf_coeffs = Coeffs::IDENTITY;
            self.hpf_coeffs_2 = Coeffs::IDENTITY;
        }
    }

    /// Move every gliding value on by one frame.
    fn step_glides(&mut self) {
        let [threshold, ratio, makeup, knee, mix] = &mut self.glide;
        for (glide, value) in [(threshold, &mut self.threshold), (ratio, &mut self.ratio), (makeup, &mut self.makeup), (knee, &mut self.knee), (mix, &mut self.mix)] {
            if glide.is_moving() {
                *value = glide.advance(1);
            }
        }
    }

    fn set_sample_rate(&mut self, sample_rate: f64) {
        self.sample_rate = sample_rate;
        self.peak = PeakDetector::new(sample_rate);
        self.rms = RmsWindow::new(self.window, sample_rate, self.detector == Detector::Rms);
        self.update_hpf();
    }
}

impl Processor for Compressor {
    downcastable!();

    fn copy_state_from(&mut self, other: &dyn Processor) -> bool {
        let Some(other) = state_source::<Self>(other) else { return false };
        if !self.peak.fits(&other.peak) || !self.rms.fits(&other.rms) {
            return false;
        }
        self.reduction = other.reduction;
        self.peak.copy_from(&other.peak);
        self.rms.copy_from(&other.rms);
        self.hpf_state = other.hpf_state;
        self.block = other.block;
        true
    }

    fn process(&mut self, ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        if self.sample_rate != ctx.sample_rate {
            self.set_sample_rate(ctx.sample_rate);
        }

        let attack_coef = (-1.0 / (self.attack * self.sample_rate)).exp();
        let release_coef = (-1.0 / (self.release * self.sample_rate)).exp();
        let mut makeup = self.total_makeup_db();
        let mut mix = self.mix;
        let filtered = self.detector_hpf > 0.0;
        let gliding = self.glide.iter().any(Glide::is_moving);
        const DB_TO_LN: f64 = std::f64::consts::LN_10 / 20.0;
        const DB_TO_LOG2: f64 = std::f64::consts::LOG2_10 / 20.0;
        const TWENTY_OVER_LOG2_10: f64 = 20.0 / std::f64::consts::LOG2_10;
        const TWENTY_OVER_LN10: f64 = 20.0 * std::f64::consts::LOG10_E;
        let mut makeup_lin = (makeup * DB_TO_LN).exp();
        let mut knee_floor_lin = ((self.threshold - self.knee * 0.5) * DB_TO_LN).exp();

        if ctx.channels == 2 && !gliding && !filtered && self.detector == Detector::Peak && mix >= 1.0 {
            let input = inputs.first().copied().unwrap_or(&[]);
            let frames = output.len() / 2;
            let threshold = self.threshold;
            let ratio = self.ratio;
            let knee = self.knee;
            let mut reduction = self.reduction;
            if input.len() >= frames * 2 {
                let len = frames * 2;
                for (out_pair, in_pair) in output[..len]
                    .chunks_exact_mut(2)
                    .zip(input[..len].chunks_exact(2))
                {
                    let left = in_pair[0];
                    let right = in_pair[1];
                    let level = self.peak.push(
                        (left as f64).abs().max((right as f64).abs()),
                        attack_coef,
                        release_coef,
                    );
                    let target = if level <= knee_floor_lin {
                        0.0
                    } else {
                        let level_db = TWENTY_OVER_LOG2_10 * fast_log2_f64(level.max(1e-10));
                        knee_reduction_db(level_db, threshold, ratio, knee)
                    };
                    let coef = if target > reduction { attack_coef } else { release_coef };
                    reduction = target + (reduction - target) * coef;
                    if reduction < 1e-15 {
                        reduction = 0.0;
                    }
                    self.block.add(reduction);
                    let gain = if reduction == 0.0 {
                        makeup_lin
                    } else {
                        fast_exp2_f64((makeup - reduction) * DB_TO_LOG2)
                    };
                    out_pair[0] = (left as f64 * gain) as f32;
                    out_pair[1] = (right as f64 * gain) as f32;
                }
            } else {
                for f in 0..frames {
                    let idx = f * 2;
                    let left = input.get(idx).copied().unwrap_or(0.0);
                    let right = input.get(idx + 1).copied().unwrap_or(0.0);
                    let level = self.peak.push(
                        (left as f64).abs().max((right as f64).abs()),
                        attack_coef,
                        release_coef,
                    );
                    let target = if level <= knee_floor_lin {
                        0.0
                    } else {
                        let level_db = TWENTY_OVER_LOG2_10 * fast_log2_f64(level.max(1e-10));
                        knee_reduction_db(level_db, threshold, ratio, knee)
                    };
                    let coef = if target > reduction { attack_coef } else { release_coef };
                    reduction = target + (reduction - target) * coef;
                    if reduction < 1e-15 {
                        reduction = 0.0;
                    }
                    self.block.add(reduction);
                    let gain = if reduction == 0.0 {
                        makeup_lin
                    } else {
                        fast_exp2_f64((makeup - reduction) * DB_TO_LOG2)
                    };
                    output[idx] = (left as f64 * gain) as f32;
                    output[idx + 1] = (right as f64 * gain) as f32;
                }
            }
            self.reduction = reduction;
            self.block.publish(&self.meter);
            return;
        }

        process_stereo_frames(ctx, inputs, output, |left, right| {
            if gliding {
                self.step_glides();
                makeup = self.total_makeup_db();
                mix = self.mix;
                makeup_lin = (makeup * DB_TO_LN).exp();
                knee_floor_lin = ((self.threshold - self.knee * 0.5) * DB_TO_LN).exp();
            }
            let (mut dl, mut dr) = (left as f64, right as f64);
            if filtered {
                let [l, r] = &mut self.hpf_state;
                dl = l[0].run(dl, &self.hpf_coeffs);
                dl = l[1].run(dl, &self.hpf_coeffs_2);
                dr = r[0].run(dr, &self.hpf_coeffs);
                dr = r[1].run(dr, &self.hpf_coeffs_2);
            }
            let level = match self.detector {
                Detector::Peak => self.peak.push(dl.abs().max(dr.abs()), attack_coef, release_coef),
                Detector::Rms => self.rms.push((dl * dl).max(dr * dr)).sqrt(),
            };
            let target = if level <= knee_floor_lin {
                0.0
            } else {
                let level_db = TWENTY_OVER_LN10 * level.max(1e-10).ln();
                self.reduction_db(level_db)
            };
            let coef = if target > self.reduction { attack_coef } else { release_coef };
            self.reduction = target + (self.reduction - target) * coef;
            if self.reduction < 1e-15 {
                self.reduction = 0.0;
            }
            self.block.add(self.reduction);
            let gain = if self.reduction == 0.0 {
                makeup_lin
            } else {
                ((makeup - self.reduction) * DB_TO_LN).exp()
            };
            if mix >= 1.0 {
                ((left as f64 * gain) as f32, (right as f64 * gain) as f32)
            } else {
                let blend = 1.0 + mix * (gain - 1.0);
                ((left as f64 * blend) as f32, (right as f64 * blend) as f32)
            }
        });
        self.block.publish(&self.meter);
    }

    fn prepare(&mut self, sample_rate: f64, _max_frames: usize) {
        if self.sample_rate != sample_rate {
            self.set_sample_rate(sample_rate);
        }
    }

    fn set_param(&mut self, name: &str, value: f32) {
        match name {
            "threshold" | "thresh" => {
                self.glide[0].set(0.0);
                self.threshold = value as f64;
            }
            "ratio" => {
                self.glide[1].set(0.0);
                self.ratio = (value as f64).max(1.0);
            }
            "attack" => self.attack = (value as f64).max(0.0001),
            "release" => self.release = (value as f64).max(0.001),
            "makeup" | "gain" => {
                self.glide[2].set(0.0);
                self.makeup = value as f64;
            }
            "knee" => {
                self.glide[3].set(0.0);
                self.knee = (value as f64).max(0.0);
            }
            "mix" | "wet" => {
                self.glide[4].set(0.0);
                self.mix = (value as f64).clamp(0.0, 1.0);
            }
            "detector_hpf" | "sidechain_hpf" => {
                self.detector_hpf = (value as f64).max(0.0);
                self.update_hpf();
            }
            "window" => {
                self.window = (value as f64).clamp(0.001, RmsWindow::MAX_SECONDS);
                self.rms.set_seconds(self.window, self.sample_rate);
            }
            _ => {}
        }
    }

    fn glide_param(&mut self, name: &str, value: f32) {
        let (value, sr) = (value as f64, self.sample_rate);
        match name {
            "threshold" | "thresh" => self.glide[0].begin(self.threshold, value, sr),
            "ratio" => self.glide[1].begin(self.ratio, value.max(1.0), sr),
            "makeup" | "gain" => self.glide[2].begin(self.makeup, value, sr),
            "knee" => self.glide[3].begin(self.knee, value.max(0.0), sr),
            "mix" | "wet" => self.glide[4].begin(self.mix, value.clamp(0.0, 1.0), sr),
            _ => self.set_param(name, value as f32),
        }
    }

    fn reset(&mut self) {
        self.reduction = 0.0;
        self.peak.clear();
        self.rms.clear();
        self.hpf_state = Default::default();
    }

    fn debug_name(&self) -> &'static str {
        "Compressor"
    }

    fn gain_reduction_meters(&self) -> Vec<crate::audio::meter::GainReductionMeter> {
        vec![self.meter.clone()]
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        let mut cloned = Compressor::new(self.threshold, self.ratio, self.attack, self.release)
            .with_makeup(self.makeup)
            .with_knee(self.knee)
            .with_detector_hpf(self.detector_hpf)
            .with_mix(self.mix)
            .with_auto_makeup(self.auto_makeup);
        cloned.detector = self.detector;
        cloned.window = self.window;
        cloned.set_sample_rate(self.sample_rate);
        Some(Box::new(cloned))
    }
}

/// Noise gate: attenuates low-level signal while preserving transients. The
/// detector takes the louder channel, and one gain applies to both.
pub struct Gate {
    threshold_db: f64,
    attack: f64,  // seconds
    release: f64, // seconds
    range: f64,   // 0.0 = full mute when closed, 1.0 = no attenuation
    mix: f64,
    envelope: f64,
    sample_rate: f64,
    meter: crate::audio::meter::GainReductionMeter,
    block: crate::audio::meter::BlockReduction,
}

impl Gate {
    /// The deepest cut the meter reads. A gate with no floor turns a closed
    /// signal down without end, which no meter can show.
    const METER_FLOOR_DB: f64 = 120.0;

    pub fn new(threshold_db: f64, attack: f64, release: f64, range: f64, mix: f64) -> Self {
        Self {
            threshold_db: threshold_db.clamp(-80.0, 0.0),
            attack: attack.clamp(0.0001, 0.2),
            release: release.clamp(0.001, 1.0),
            range: range.clamp(0.0, 1.0),
            mix: mix.clamp(0.0, 1.0),
            envelope: 0.0,
            sample_rate: 44100.0,
            meter: crate::audio::meter::GainReductionMeter::new(),
            block: crate::audio::meter::BlockReduction::default(),
        }
    }

    fn db_to_linear(db: f64) -> f64 {
        10.0_f64.powf(db / 20.0)
    }
}

impl Processor for Gate {
    downcastable!();

    fn copy_state_from(&mut self, other: &dyn Processor) -> bool {
        let Some(other) = state_source::<Self>(other) else { return false };
        self.envelope = other.envelope;
        self.block = other.block;
        true
    }

    fn process(&mut self, ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        self.sample_rate = ctx.sample_rate;
        let threshold = Self::db_to_linear(self.threshold_db).max(1e-6);
        let attack_coef = (-1.0 / (self.attack * self.sample_rate.max(1.0))).exp();
        let release_coef = (-1.0 / (self.release * self.sample_rate.max(1.0))).exp();
        let mix = self.mix as f32;

        process_stereo_frames(ctx, inputs, output, |left, right| {
            let detector = left.abs().max(right.abs()) as f64;
            let target = if detector >= threshold { 1.0 } else { 0.0 };
            let coef = if target > self.envelope { attack_coef } else { release_coef };
            self.envelope = coef * self.envelope + (1.0 - coef) * target;
            let gain = (self.range + (1.0 - self.range) * self.envelope) as f32;
            let applied = (1.0 - mix + gain * mix) as f64;
            self.block.add((-20.0 * applied.max(1e-12).log10()).min(Self::METER_FLOOR_DB));
            (
                left * (1.0 - mix) + left * gain * mix,
                right * (1.0 - mix) + right * gain * mix,
            )
        });
        self.block.publish(&self.meter);
    }

    fn set_param(&mut self, name: &str, value: f32) {
        match name {
            "threshold" | "thresh" => self.threshold_db = (value as f64).clamp(-80.0, 0.0),
            "attack" => self.attack = (value as f64).clamp(0.0001, 0.2),
            "release" => self.release = (value as f64).clamp(0.001, 1.0),
            "range" | "floor" => self.range = (value as f64).clamp(0.0, 1.0),
            "mix" | "wet" => self.mix = (value as f64).clamp(0.0, 1.0),
            _ => {}
        }
    }

    fn reset(&mut self) {
        self.envelope = 0.0;
    }

    fn debug_name(&self) -> &'static str {
        "Gate"
    }

    fn gain_reduction_meters(&self) -> Vec<crate::audio::meter::GainReductionMeter> {
        vec![self.meter.clone()]
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        Some(Box::new(Gate::new(
            self.threshold_db,
            self.attack,
            self.release,
            self.range,
            self.mix,
        )))
    }
}

/// Soft clipping distortion.
pub struct Drive {
    amount: f64,
    mix: f64,
    /// The amount and the mix, while a hand moves them.
    glide: [Glide; 2],
    sample_rate: f64,
}

impl Drive {
    pub fn new(amount: f64) -> Self {
        Self {
            amount: amount.clamp(0.0, 10.0),
            mix: 1.0,
            glide: [Glide::new(0.0); 2],
            sample_rate: 44100.0,
        }
    }

    pub fn with_mix(mut self, mix: f64) -> Self {
        self.mix = mix.clamp(0.0, 1.0);
        self
    }
}

impl Processor for Drive {
    fn process(&mut self, ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        self.sample_rate = ctx.sample_rate;
        let moving = self.glide.map(|g| g.is_moving());
        let shape = |amount: f32| {
            let drive = 1.0 + amount;
            (drive, drive.tanh().max(1e-6), amount <= f32::EPSILON)
        };
        let (mut drive, mut normalize, mut transparent) = shape(self.amount as f32);

        let mut mix = self.mix as f32;
        let glide = &mut self.glide;
        process_per_channel(ctx, inputs, output, |ch, dry| {
            if ch == 0 {
                if moving[0] {
                    (drive, normalize, transparent) = shape(glide[0].advance(1) as f32);
                }
                if moving[1] {
                    mix = glide[1].advance(1) as f32;
                }
            }
            let wet = if transparent {
                dry
            } else {
                (dry * drive).tanh() / normalize
            };
            dry * (1.0 - mix) + wet * mix
        });
        if moving[0] {
            self.amount = self.glide[0].value();
        }
        if moving[1] {
            self.mix = self.glide[1].value();
        }
    }

    fn glide_param(&mut self, name: &str, value: f32) {
        match name {
            "amount" | "drive" | "gain" => self.glide[0].begin(self.amount, (value as f64).clamp(0.0, 10.0), self.sample_rate),
            "mix" | "wet" => self.glide[1].begin(self.mix, (value as f64).clamp(0.0, 1.0), self.sample_rate),
            _ => self.set_param(name, value),
        }
    }

    fn set_param(&mut self, name: &str, value: f32) {
        match name {
            "amount" | "drive" | "gain" => {
                self.glide[0].set(0.0);
                self.amount = (value as f64).clamp(0.0, 10.0);
            }
            "mix" | "wet" => {
                self.glide[1].set(0.0);
                self.mix = (value as f64).clamp(0.0, 1.0);
            }
            _ => {}
        }
    }

    fn reset(&mut self) {}

    fn debug_name(&self) -> &'static str {
        "Drive"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        let mut cloned = Drive::new(self.amount);
        cloned.mix = self.mix;
        Some(Box::new(cloned))
    }
}

/// Stereo chorus with three voices per channel.
///
/// Each voice is a delay tap that an LFO sweeps around its own centre delay.
/// The three voices of a channel have LFO phases 120° apart and centres at
/// 17, 20 and 23 ms, so their comb notches fall in different places and fill
/// each other in. The right channel's LFOs run a quarter cycle ahead of the
/// left's, so even a mono input comes out wide. Taps read with cubic
/// interpolation.
///
/// `depth` is the sweep in milliseconds, the classic chorus voicing zone.
pub struct Chorus {
    lines: [Vec<f32>; MAX_CHANNELS],
    write_pos: usize,
    rate: f64,      // Hz
    depth: f64,     // ms of modulation sweep
    mix: f64,
    phase: f64,
    sample_rate: f64,
    /// Frames since the input last rose above silence. Once the delay line has
    /// completely drained, silent blocks skip all interpolation and LFO math.
    quiet_frames: usize,
    /// The depth and the mix, while a hand moves them.
    glide: [Glide; 2],
}

/// Centre of the chorus' modulated delay line, in milliseconds.
const CHORUS_BASE_DELAY_MS: f64 = 20.0;
/// Widest modulation sweep we allow, in milliseconds.
const CHORUS_MAX_DEPTH_MS: f64 = 20.0;
/// Offset of each voice's centre delay from the base, in milliseconds.
const CHORUS_VOICE_OFFSETS_MS: [f64; 3] = [-3.0, 0.0, 3.0];

impl Chorus {
    pub fn new(rate: f64, depth: f64, mix: f64) -> Self {
        let mut chorus = Self {
            lines: [Vec::new(), Vec::new()],
            write_pos: 0,
            rate,
            depth: depth.clamp(0.0, CHORUS_MAX_DEPTH_MS),
            mix: mix.clamp(0.0, 1.0),
            phase: 0.0,
            sample_rate: 44100.0,
            quiet_frames: usize::MAX / 2,
            glide: [Glide::new(0.0); 2],
        };
        chorus.resize_buffer();
        chorus
    }

    /// (Re)size the delay lines to hold the longest possible delay (the
    /// longest voice centre plus the full sweep) and interpolation headroom.
    fn resize_buffer(&mut self) {
        let max_delay_ms = CHORUS_BASE_DELAY_MS + CHORUS_VOICE_OFFSETS_MS[2] + CHORUS_MAX_DEPTH_MS;
        let needed = ((max_delay_ms / 1000.0 * self.sample_rate).ceil() as usize + 4).next_power_of_two();
        for line in &mut self.lines {
            if line.len() != needed {
                *line = vec![0.0; needed];
            }
        }
        self.write_pos = 0;
        self.quiet_frames = usize::MAX / 2;
    }

    #[cfg(test)]
    fn modulated_delay_samples(&self, voice: usize, lfo: f64) -> f64 {
        let delay_ms = CHORUS_BASE_DELAY_MS + CHORUS_VOICE_OFFSETS_MS[voice] + self.depth * 0.5 * lfo;
        (delay_ms / 1000.0 * self.sample_rate).max(1.0)
    }
}

impl Processor for Chorus {
    downcastable!();

    fn copy_state_from(&mut self, other: &dyn Processor) -> bool {
        let Some(other) = state_source::<Self>(other) else { return false };
        if !buffers_fit(&self.lines, &other.lines) {
            return false;
        }
        copy_buffers(&mut self.lines, &other.lines);
        self.write_pos = other.write_pos;
        self.phase = other.phase;
        self.quiet_frames = other.quiet_frames;
        true
    }

    fn process(&mut self, ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        if (ctx.sample_rate - self.sample_rate).abs() > f64::EPSILON {
            self.sample_rate = ctx.sample_rate;
            self.resize_buffer();
        }
        let frames = output.len() / ctx.channels.max(1);
        let phase_inc = self.rate / self.sample_rate;
        let mut mix = self.mix as f32;
        let moving = self.glide.map(|g| g.is_moving());

        let input = inputs.first().copied().unwrap_or(&[]);
        let drain_len = self.lines[0].len();
        let input_silent = input.iter().all(|v| v.abs() < 1e-7);
        if input_silent && self.quiet_frames > drain_len {
            if moving[0] {
                self.depth = self.glide[0].advance(frames as u32);
            }
            if moving[1] {
                self.mix = self.glide[1].advance(frames as u32);
            }
            self.phase = (self.phase + phase_inc * frames as f64).rem_euclid(1.0);
            output.fill(0.0);
            return;
        }
        if self.quiet_frames > drain_len {
            for line in &mut self.lines {
                line.fill(0.0);
            }
            self.quiet_frames = 0;
        }

        // Complex phasor for exact LFO recurrence without calling sin() per sample.
        // Right channel is +0.25 cycle (+90 deg): sin(theta + pi/2) = cos(theta).
        // Voices 1 and 2 are +120 deg and +240 deg:
        //   sin(theta + 2pi/3) = -0.5*sin(theta) + sqrt(3)/2*cos(theta)
        //   sin(theta + 4pi/3) = -0.5*sin(theta) - sqrt(3)/2*cos(theta)
        //   cos(theta + 2pi/3) = -0.5*cos(theta) - sqrt(3)/2*sin(theta)
        //   cos(theta + 4pi/3) = -0.5*cos(theta) + sqrt(3)/2*sin(theta)
        const SQRT3_HALF: f64 = 0.866_025_403_784_438_6;
        let angle0 = self.phase * 2.0 * PI;
        let (mut lfo_s, mut lfo_c) = angle0.sin_cos();
        let step_angle = phase_inc * 2.0 * PI;
        let (step_s, step_c) = step_angle.sin_cos();

        let mask = self.lines[0].len() - 1;
        let samples_per_ms = self.sample_rate / 1000.0;
        let base0 = (CHORUS_BASE_DELAY_MS + CHORUS_VOICE_OFFSETS_MS[0]) * samples_per_ms + 1.0;
        let base1 = (CHORUS_BASE_DELAY_MS + CHORUS_VOICE_OFFSETS_MS[1]) * samples_per_ms + 1.0;
        let base2 = (CHORUS_BASE_DELAY_MS + CHORUS_VOICE_OFFSETS_MS[2]) * samples_per_ms + 1.0;
        let mut half_depth = self.depth * samples_per_ms * 0.5;
        let mut max_abs = 0.0f32;

        // Steady-state mono/stereo block fast path: writes input first (safe because
        // min chorus delay >= 5 ms ~ 220 samples and sub-blocks are <= 64 samples),
        // then evaluates the 3 LFO voices per channel in 64-sample linearized
        // Hermite sub-blocks that auto-vectorize cleanly in 4-wide NEON.
        let ch = ctx.channels;
        if (ch == 1 || ch == 2)
            && !moving[0]
            && !moving[1]
            && input.len() >= frames * ch
            && frames <= 256
            && (base0 - half_depth) > 68.0
        {
            let dry_g = 1.0 - mix;
            let wet_g = mix * (1.0 / 3.0);
            let mut wp = self.write_pos;
            let (l0_buf, l1_buf) = self.lines.split_at_mut(1);
            let line_l = &mut l0_buf[0];
            let line_r = &mut l1_buf[0];
            let cap = line_l.len();

            // Helper: accumulate one voice across a sub-block of `sub <= 64` frames.
            let accum_voice = |line: &[f32],
                               out_acc: &mut [f32],
                               read_base: usize,
                               d_start: f64,
                               d_end: f64,
                               sub: usize,
                               lfo_start: (f64, f64),
                               phase_step: (f64, f64),
                               base_delay: f64,
                               half_d: f64,
                               is_right: bool,
                               voice_idx: usize| {
                let p0 = (read_base + cap) as f64 - d_start;
                let p1 = (read_base + sub + cap) as f64 - d_end;
                let w0 = p0 as usize;
                let w1 = (p1 - sub as f64) as usize;
                let i1 = w0 & mask;
                if w0 == w1 && i1 >= 1 && i1 + sub + 1 <= mask {
                    let s0 = &line[i1 - 1..i1 - 1 + sub];
                    let s1 = &line[i1..i1 + sub];
                    let s2 = &line[i1 + 1..i1 + 1 + sub];
                    let s3 = &line[i1 + 2..i1 + 2 + sub];
                    let f0 = (p0 - w0 as f64) as f32;
                    let f1 = ((p1 - sub as f64) - w0 as f64) as f32;
                    let df = (f1 - f0) / (sub as f32);
                    for (k, ((((acc, &y0), &y1), &y2), &y3)) in out_acc
                        .iter_mut()
                        .zip(s0)
                        .zip(s1)
                        .zip(s2)
                        .zip(s3)
                        .enumerate()
                    {
                        let frac = f0 + (k as f32) * df;
                        let c1 = 0.5 * (y2 - y0);
                        let c2 = y0 - 2.5 * y1 + 2.0 * y2 - 0.5 * y3;
                        let c3 = 0.5 * (y3 - y0) + 1.5 * (y1 - y2);
                        *acc += ((c3 * frac + c2) * frac + c1) * frac + y1;
                    }
                } else {
                    let (mut s, mut c) = lfo_start;
                    let (ss, sc) = phase_step;
                    let mut rf = read_base;
                    for acc in out_acc.iter_mut().take(sub) {
                        let lfo = match (is_right, voice_idx) {
                            (false, 0) => s,
                            (false, 1) => -0.5 * s + SQRT3_HALF * c,
                            (false, _) => -0.5 * s - SQRT3_HALF * c,
                            (true, 0) => c,
                            (true, 1) => -0.5 * c - SQRT3_HALF * s,
                            (true, _) => -0.5 * c + SQRT3_HALF * s,
                        };
                        *acc += read_cubic_pow2(line, mask, rf, base_delay + half_d * lfo);
                        rf = (rf + 1) & mask;
                        let nc = c * sc - s * ss;
                        s = s * sc + c * ss;
                        c = nc;
                    }
                }
            };

            let bases = [base0, base1, base2];
            let mut offset = 0usize;
            while offset < frames {
                let sub = (frames - offset).min(64);
                let read_base = (wp + 1) & mask;
                if ch == 2 {
                    for k in 0..sub {
                        let idx = (offset + k) * 2;
                        let l = input[idx];
                        let r = input[idx + 1];
                        max_abs = max_abs.max(l.abs()).max(r.abs());
                        line_l[wp] = l;
                        line_r[wp] = r;
                        wp = (wp + 1) & mask;
                    }
                } else {
                    for k in 0..sub {
                        let s = input[offset + k];
                        max_abs = max_abs.max(s.abs());
                        line_l[wp] = s;
                        line_r[wp] = s;
                        wp = (wp + 1) & mask;
                    }
                }
                let (sub_s, sub_c) = (step_angle * sub as f64).sin_cos();
                let next_c = lfo_c * sub_c - lfo_s * sub_s;
                let next_s = lfo_s * sub_c + lfo_c * sub_s;

                let l_start = [
                    lfo_s,
                    -0.5 * lfo_s + SQRT3_HALF * lfo_c,
                    -0.5 * lfo_s - SQRT3_HALF * lfo_c,
                ];
                let l_end = [
                    next_s,
                    -0.5 * next_s + SQRT3_HALF * next_c,
                    -0.5 * next_s - SQRT3_HALF * next_c,
                ];
                let mut acc_l = [0.0f32; 64];
                for v in 0..3 {
                    accum_voice(
                        line_l,
                        &mut acc_l[..sub],
                        read_base,
                        bases[v] + half_depth * l_start[v],
                        bases[v] + half_depth * l_end[v],
                        sub,
                        (lfo_s, lfo_c),
                        (step_s, step_c),
                        bases[v],
                        half_depth,
                        false,
                        v,
                    );
                }
                if ch == 2 {
                    let r_start = [
                        lfo_c,
                        -0.5 * lfo_c - SQRT3_HALF * lfo_s,
                        -0.5 * lfo_c + SQRT3_HALF * lfo_s,
                    ];
                    let r_end = [
                        next_c,
                        -0.5 * next_c - SQRT3_HALF * next_s,
                        -0.5 * next_c + SQRT3_HALF * next_s,
                    ];
                    let mut acc_r = [0.0f32; 64];
                    for v in 0..3 {
                        accum_voice(
                            line_r,
                            &mut acc_r[..sub],
                            read_base,
                            bases[v] + half_depth * r_start[v],
                            bases[v] + half_depth * r_end[v],
                            sub,
                            (lfo_s, lfo_c),
                            (step_s, step_c),
                            bases[v],
                            half_depth,
                            true,
                            v,
                        );
                    }
                    for k in 0..sub {
                        let idx = (offset + k) * 2;
                        output[idx] = input[idx] * dry_g + acc_l[k] * wet_g;
                        output[idx + 1] = input[idx + 1] * dry_g + acc_r[k] * wet_g;
                    }
                } else {
                    for k in 0..sub {
                        output[offset + k] = input[offset + k] * dry_g + acc_l[k] * wet_g;
                    }
                }
                lfo_s = next_s;
                lfo_c = next_c;
                offset += sub;
            }
            self.write_pos = wp;
            self.phase = (self.phase + phase_inc * frames as f64).rem_euclid(1.0);
            if max_abs < 1e-7 {
                self.quiet_frames = self.quiet_frames.saturating_add(frames);
            } else {
                self.quiet_frames = 0;
            }
            return;
        }

        process_stereo_frames(ctx, inputs, output, |left, right| {
            if moving[0] {
                self.depth = self.glide[0].advance(1);
                half_depth = self.depth * samples_per_ms * 0.5;
            }
            if moving[1] {
                mix = self.glide[1].advance(1) as f32;
                self.mix = mix as f64;
            }
            max_abs = max_abs.max(left.abs()).max(right.abs());
            let wp = self.write_pos;
            self.lines[0][wp] = left;
            self.lines[1][wp] = right;
            let read_from = (wp + 1) & mask;

            let l0 = lfo_s;
            let l1 = -0.5 * lfo_s + SQRT3_HALF * lfo_c;
            let l2 = -0.5 * lfo_s - SQRT3_HALF * lfo_c;
            let r0 = lfo_c;
            let r1 = -0.5 * lfo_c - SQRT3_HALF * lfo_s;
            let r2 = -0.5 * lfo_c + SQRT3_HALF * lfo_s;

            let wet_l = (read_cubic_pow2(&self.lines[0], mask, read_from, base0 + half_depth * l0)
                + read_cubic_pow2(&self.lines[0], mask, read_from, base1 + half_depth * l1)
                + read_cubic_pow2(&self.lines[0], mask, read_from, base2 + half_depth * l2))
                * (1.0 / 3.0);
            let wet_r = (read_cubic_pow2(&self.lines[1], mask, read_from, base0 + half_depth * r0)
                + read_cubic_pow2(&self.lines[1], mask, read_from, base1 + half_depth * r1)
                + read_cubic_pow2(&self.lines[1], mask, read_from, base2 + half_depth * r2))
                * (1.0 / 3.0);

            self.write_pos = read_from;
            let next_c = lfo_c * step_c - lfo_s * step_s;
            let next_s = lfo_s * step_c + lfo_c * step_s;
            lfo_c = next_c;
            lfo_s = next_s;

            (left * (1.0 - mix) + wet_l * mix, right * (1.0 - mix) + wet_r * mix)
        });

        self.phase = (self.phase + phase_inc * frames as f64).rem_euclid(1.0);
        if max_abs < 1e-7 {
            self.quiet_frames = self.quiet_frames.saturating_add(frames);
        } else {
            self.quiet_frames = 0;
        }
    }

    fn prepare(&mut self, sample_rate: f64, _max_frames: usize) {
        if (sample_rate - self.sample_rate).abs() > f64::EPSILON {
            self.sample_rate = sample_rate;
            self.resize_buffer();
        }
    }

    fn set_param(&mut self, name: &str, value: f32) {
        match name {
            "rate" | "freq" => self.rate = (value as f64).clamp(0.1, 10.0),
            "depth" => {
                self.glide[0].set(0.0);
                self.depth = (value as f64).clamp(0.0, CHORUS_MAX_DEPTH_MS);
            }
            "mix" | "wet" => {
                self.glide[1].set(0.0);
                self.mix = (value as f64).clamp(0.0, 1.0);
            }
            _ => {}
        }
    }

    fn glide_param(&mut self, name: &str, value: f32) {
        match name {
            "depth" => self.glide[0].begin(self.depth, (value as f64).clamp(0.0, CHORUS_MAX_DEPTH_MS), self.sample_rate),
            "mix" | "wet" => self.glide[1].begin(self.mix, (value as f64).clamp(0.0, 1.0), self.sample_rate),
            _ => self.set_param(name, value),
        }
    }

    fn reset(&mut self) {
        for line in &mut self.lines {
            line.fill(0.0);
        }
        self.write_pos = 0;
        self.phase = 0.0;
        self.quiet_frames = usize::MAX / 2;
    }

    fn debug_name(&self) -> &'static str {
        "Chorus"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        Some(Box::new(Chorus::new(self.rate, self.depth, self.mix)))
    }
}

/// Amplitude modulation effect.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TremoloShape {
    #[default]
    Sine,
    Triangle,
    Square,
}

impl TremoloShape {
    pub fn from_str(s: &str) -> Self {
        match s.to_lowercase().as_str() {
            "triangle" | "tri" => TremoloShape::Triangle,
            "square" | "sq" | "chop" | "gate" => TremoloShape::Square,
            _ => TremoloShape::Sine,
        }
    }
}

pub struct Tremolo {
    rate: f64,  // Hz
    depth: f64, // 0..1
    mix: f64,
    shape: TremoloShape,
    phase: f64,
    sample_rate: f64,
}

impl Tremolo {
    pub fn new(rate: f64, depth: f64, mix: f64) -> Self {
        Self {
            rate: rate.clamp(0.05, 20.0),
            depth: depth.clamp(0.0, 1.0),
            mix: mix.clamp(0.0, 1.0),
            shape: TremoloShape::Sine,
            phase: 0.0,
            sample_rate: 44100.0,
        }
    }

    pub fn with_shape(mut self, shape: TremoloShape) -> Self {
        self.shape = shape;
        self
    }

    fn lfo(&self) -> f64 {
        match self.shape {
            TremoloShape::Sine => 0.5 * (1.0 + (self.phase * 2.0 * PI).sin()),
            TremoloShape::Triangle => {
                if self.phase < 0.5 {
                    self.phase * 2.0
                } else {
                    (1.0 - self.phase) * 2.0
                }
            }
            TremoloShape::Square => {
                if self.phase < 0.5 { 1.0 } else { 0.0 }
            }
        }
    }
}

impl Processor for Tremolo {
    downcastable!();

    fn copy_state_from(&mut self, other: &dyn Processor) -> bool {
        let Some(other) = state_source::<Self>(other) else { return false };
        self.phase = other.phase;
        true
    }

    fn process(&mut self, ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        self.sample_rate = ctx.sample_rate.max(1.0);
        let phase_inc = self.rate / self.sample_rate;

        let mix = self.mix as f32;
        process_stereo_frames(ctx, inputs, output, |left, right| {
            let lfo = self.lfo();
            let gain = ((1.0 - self.depth) + self.depth * lfo) as f32;
            self.phase += phase_inc;
            if self.phase >= 1.0 {
                self.phase -= 1.0;
            }
            (
                left * (1.0 - mix) + left * gain * mix,
                right * (1.0 - mix) + right * gain * mix,
            )
        });
    }

    fn set_param(&mut self, name: &str, value: f32) {
        match name {
            "rate" | "freq" | "speed" => self.rate = (value as f64).clamp(0.05, 20.0),
            "depth" | "amount" => self.depth = (value as f64).clamp(0.0, 1.0),
            "mix" | "wet" => self.mix = (value as f64).clamp(0.0, 1.0),
            _ => {}
        }
    }

    fn reset(&mut self) {
        self.phase = 0.0;
    }

    fn debug_name(&self) -> &'static str {
        "Tremolo"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        Some(Box::new(Tremolo::new(self.rate, self.depth, self.mix).with_shape(self.shape)))
    }
}

/// Read `line` `delay` samples behind `write_pos` (the next slot to write),
/// with linear interpolation.
#[inline]
fn read_linear(line: &[f32], write_pos: usize, delay: f64) -> f32 {
    let pos = if write_pos as f64 >= delay {
        write_pos as f64 - delay
    } else {
        line.len() as f64 - delay + write_pos as f64
    };
    let idx0 = wrap(pos as usize, line.len());
    let idx1 = wrap(idx0 + 1, line.len());
    let frac = pos - pos.floor();
    line[idx0] * (1.0 - frac) as f32 + line[idx1] * frac as f32
}

/// Pitch modulation effect using a short modulated delay line.
pub struct Vibrato {
    lines: [Vec<f32>; MAX_CHANNELS],
    write_pos: usize,
    rate: f64,      // Hz
    depth: f64,     // seconds
    mix: f64,
    phase: f64,
    sample_rate: f64,
}

impl Vibrato {
    const BASE_DELAY: f64 = 0.005;
    const MAX_DEPTH: f64 = 0.012;
    const EXTRA_HEADROOM: f64 = 0.002;

    pub fn new(rate: f64, depth: f64, mix: f64) -> Self {
        let sample_rate = 44100.0;
        let buffer_len = Self::buffer_len_for_sample_rate(sample_rate);
        Self {
            lines: std::array::from_fn(|_| vec![0.0; buffer_len]),
            write_pos: 0,
            rate: rate.clamp(0.05, 12.0),
            depth: depth.clamp(0.0, Self::MAX_DEPTH),
            mix: mix.clamp(0.0, 1.0),
            phase: 0.0,
            sample_rate,
        }
    }

    fn buffer_len_for_sample_rate(sample_rate: f64) -> usize {
        ((Self::BASE_DELAY + Self::MAX_DEPTH + Self::EXTRA_HEADROOM) * sample_rate)
            .round()
            .max(2.0) as usize
    }

    fn rebuild_buffer_for_sample_rate(&mut self, sample_rate: f64) {
        let new_len = Self::buffer_len_for_sample_rate(sample_rate);
        if self.lines[0].len() != new_len {
            self.lines = std::array::from_fn(|_| vec![0.0; new_len]);
            self.write_pos = 0;
        } else if self.write_pos >= new_len {
            self.write_pos = 0;
        }
    }

    fn read_interpolated(&self, ch: usize, delay_samples: f64) -> f32 {
        read_linear(&self.lines[ch], self.write_pos, delay_samples)
    }

    fn modulated_delay_samples(&self, lfo: f64) -> f64 {
        let base = Self::BASE_DELAY * self.sample_rate;
        let depth = self.depth * self.sample_rate;
        (base + depth * (0.5 + 0.5 * lfo)).max(1.0)
    }
}

impl Processor for Vibrato {
    downcastable!();

    fn copy_state_from(&mut self, other: &dyn Processor) -> bool {
        let Some(other) = state_source::<Self>(other) else { return false };
        if !buffers_fit(&self.lines, &other.lines) {
            return false;
        }
        copy_buffers(&mut self.lines, &other.lines);
        self.write_pos = other.write_pos;
        self.phase = other.phase;
        true
    }

    fn process(&mut self, ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        if self.sample_rate != ctx.sample_rate {
            self.sample_rate = ctx.sample_rate;
            self.rebuild_buffer_for_sample_rate(self.sample_rate);
        }

        let phase_inc = self.rate / self.sample_rate.max(1.0);
        let mix = self.mix as f32;

        process_stereo_frames(ctx, inputs, output, |left, right| {
            let len = self.lines[0].len();
            self.lines[0][self.write_pos] = left;
            self.lines[1][self.write_pos] = right;
            self.write_pos = (self.write_pos + 1) % len;

            let lfo = (self.phase * 2.0 * PI).sin();
            let delay = self.modulated_delay_samples(lfo);
            let wet_l = self.read_interpolated(0, delay);
            let wet_r = self.read_interpolated(1, delay);

            self.phase += phase_inc;
            if self.phase >= 1.0 {
                self.phase -= 1.0;
            }

            (left * (1.0 - mix) + wet_l * mix, right * (1.0 - mix) + wet_r * mix)
        });
    }

    fn prepare(&mut self, sample_rate: f64, _max_frames: usize) {
        if self.sample_rate != sample_rate {
            self.sample_rate = sample_rate;
            self.rebuild_buffer_for_sample_rate(sample_rate);
        }
    }

    fn set_param(&mut self, name: &str, value: f32) {
        match name {
            "rate" | "freq" | "speed" => self.rate = (value as f64).clamp(0.05, 12.0),
            "depth" | "detune" | "mod" => self.depth = (value as f64).clamp(0.0, Self::MAX_DEPTH),
            "depth_ms" => self.depth = ((value as f64) * 0.001).clamp(0.0, Self::MAX_DEPTH),
            "mix" | "wet" => self.mix = (value as f64).clamp(0.0, 1.0),
            _ => {}
        }
    }

    fn reset(&mut self) {
        for line in &mut self.lines {
            line.fill(0.0);
        }
        self.write_pos = 0;
        self.phase = 0.0;
    }

    fn debug_name(&self) -> &'static str {
        "Vibrato"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        Some(Box::new(Vibrato::new(self.rate, self.depth, self.mix)))
    }
}

/// Vocal doubler / ADT-style effect using dual modulated short delays.
pub struct Doubler {
    lines: [Vec<f32>; MAX_CHANNELS],
    write_pos: usize,
    delay_time: f64, // seconds
    depth: f64,      // seconds
    rate: f64,       // Hz
    mix: f64,
    phase: f64,
    sample_rate: f64,
}

impl Doubler {
    const MAX_DELAY_TIME: f64 = 0.080;
    const MAX_DEPTH: f64 = 0.020;
    const STATIC_SPREAD: f64 = 0.0015; // 1.5ms static separation between taps

    pub fn new(delay_time: f64, depth: f64, rate: f64, mix: f64) -> Self {
        let sample_rate = 44100.0;
        let buffer_len = Self::buffer_len_for_sample_rate(sample_rate);
        Self {
            lines: std::array::from_fn(|_| vec![0.0; buffer_len]),
            write_pos: 0,
            delay_time: delay_time.clamp(0.005, Self::MAX_DELAY_TIME),
            depth: depth.clamp(0.0, Self::MAX_DEPTH),
            rate: rate.clamp(0.05, 6.0),
            mix: mix.clamp(0.0, 1.0),
            phase: 0.0,
            sample_rate,
        }
    }

    fn buffer_len_for_sample_rate(sample_rate: f64) -> usize {
        ((Self::MAX_DELAY_TIME + Self::MAX_DEPTH + Self::STATIC_SPREAD) * sample_rate)
            .round()
            .max(2.0) as usize
    }

    fn rebuild_buffer_for_sample_rate(&mut self, sample_rate: f64) {
        let new_len = Self::buffer_len_for_sample_rate(sample_rate);
        if self.lines[0].len() != new_len {
            self.lines = std::array::from_fn(|_| vec![0.0; new_len]);
            self.write_pos = 0;
        } else if self.write_pos >= new_len {
            self.write_pos = 0;
        }
    }

    fn read_interpolated(&self, ch: usize, delay_samples: f64) -> f32 {
        read_linear(&self.lines[ch], self.write_pos, delay_samples)
    }

    fn tap_delays_samples(&self, lfo: f64) -> (f64, f64) {
        let base = (self.delay_time * self.sample_rate).max(1.0);
        let depth = (self.depth * self.sample_rate).max(0.0);
        let spread = (Self::STATIC_SPREAD * self.sample_rate).max(1.0);

        let d1 = (base + spread + depth * (0.5 + 0.5 * lfo)).max(1.0);
        let d2 = (base - spread + depth * (0.5 - 0.5 * lfo)).max(1.0);
        (d1, d2)
    }
}

impl Processor for Doubler {
    downcastable!();

    fn copy_state_from(&mut self, other: &dyn Processor) -> bool {
        let Some(other) = state_source::<Self>(other) else { return false };
        if !buffers_fit(&self.lines, &other.lines) {
            return false;
        }
        copy_buffers(&mut self.lines, &other.lines);
        self.write_pos = other.write_pos;
        self.phase = other.phase;
        true
    }

    fn process(&mut self, ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        if self.sample_rate != ctx.sample_rate {
            self.sample_rate = ctx.sample_rate;
            self.rebuild_buffer_for_sample_rate(self.sample_rate);
        }

        let phase_inc = self.rate / self.sample_rate.max(1.0);
        let mix = self.mix as f32;

        process_stereo_frames(ctx, inputs, output, |left, right| {
            let len = self.lines[0].len();
            self.lines[0][self.write_pos] = left;
            self.lines[1][self.write_pos] = right;
            self.write_pos = (self.write_pos + 1) % len;

            let lfo = (self.phase * 2.0 * PI).sin();
            let (delay_a, delay_b) = self.tap_delays_samples(lfo);
            let wet_l = 0.5 * (self.read_interpolated(0, delay_a) + self.read_interpolated(0, delay_b));
            let wet_r = 0.5 * (self.read_interpolated(1, delay_a) + self.read_interpolated(1, delay_b));

            self.phase += phase_inc;
            if self.phase >= 1.0 {
                self.phase -= 1.0;
            }

            (left * (1.0 - mix) + wet_l * mix, right * (1.0 - mix) + wet_r * mix)
        });
    }

    fn prepare(&mut self, sample_rate: f64, _max_frames: usize) {
        if self.sample_rate != sample_rate {
            self.sample_rate = sample_rate;
            self.rebuild_buffer_for_sample_rate(sample_rate);
        }
    }

    fn set_param(&mut self, name: &str, value: f32) {
        match name {
            "time" | "delay" => self.delay_time = (value as f64).clamp(0.005, Self::MAX_DELAY_TIME),
            "depth" | "detune" | "mod" => self.depth = (value as f64).clamp(0.0, Self::MAX_DEPTH),
            "rate" | "speed" => self.rate = (value as f64).clamp(0.05, 6.0),
            "mix" | "wet" => self.mix = (value as f64).clamp(0.0, 1.0),
            _ => {}
        }
    }

    fn reset(&mut self) {
        for line in &mut self.lines {
            line.fill(0.0);
        }
        self.write_pos = 0;
        self.phase = 0.0;
    }

    fn debug_name(&self) -> &'static str {
        "Doubler"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        Some(Box::new(Doubler::new(self.delay_time, self.depth, self.rate, self.mix)))
    }
}

/// Bit crusher / sample rate reducer.
pub struct Bitcrush {
    bits: f64,
    rate_reduction: f64,
    mix: f64,
    sample_hold: [f32; MAX_CHANNELS],
    sample_count: usize,
}

impl Bitcrush {
    /// Create a new bitcrusher.
    /// bits: 1-16 (lower = more crushed)
    /// rate_reduction: 1.0-64.0 (higher = more lo-fi)
    pub fn new(bits: f64, rate_reduction: f64) -> Self {
        Self {
            bits: bits.clamp(1.0, 16.0),
            rate_reduction: Self::clamp_rate_reduction(rate_reduction),
            mix: 1.0,
            sample_hold: [0.0; MAX_CHANNELS],
            sample_count: 0,
        }
    }

    pub fn with_mix(mut self, mix: f64) -> Self {
        self.mix = mix.clamp(0.0, 1.0);
        self
    }

    fn clamp_rate_reduction(rate_reduction: f64) -> f64 {
        rate_reduction.clamp(1.0, 64.0)
    }

    fn normalized_rate_to_reduction(rate: f64) -> f64 {
        let rate = if rate.is_finite() { rate } else { 1.0 };
        // Accept normalized sample-rate values (0..1], where 1 = no reduction.
        // Example: rate=0.5 => hold every 2 samples.
        if rate <= 1.0 {
            let min_rate = 1.0 / 64.0;
            let safe_rate = rate.max(min_rate);
            Self::clamp_rate_reduction(1.0 / safe_rate)
        } else {
            // Backward-compatible absolute reduction factor mode.
            Self::clamp_rate_reduction(rate)
        }
    }
}

impl Processor for Bitcrush {
    downcastable!();

    fn copy_state_from(&mut self, other: &dyn Processor) -> bool {
        let Some(other) = state_source::<Self>(other) else { return false };
        self.sample_hold = other.sample_hold;
        self.sample_count = other.sample_count;
        true
    }

    fn process(&mut self, ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        let levels = (2.0_f64.powf(self.bits) - 1.0) as f32;
        let hold_period = self.rate_reduction.round().max(1.0) as usize;
        let mix = self.mix as f32;

        process_stereo_frames(ctx, inputs, output, |left, right| {
            if self.sample_count == 0 {
                self.sample_hold = [(left * levels).round() / levels, (right * levels).round() / levels];
            }
            self.sample_count = (self.sample_count + 1) % hold_period.max(1);
            let [hold_l, hold_r] = self.sample_hold;
            (left * (1.0 - mix) + hold_l * mix, right * (1.0 - mix) + hold_r * mix)
        });
    }

    fn set_param(&mut self, name: &str, value: f32) {
        match name {
            "bits" | "depth" => self.bits = (value as f64).clamp(1.0, 16.0),
            "rate" => self.rate_reduction = Self::normalized_rate_to_reduction(value as f64),
            "reduction" => self.rate_reduction = Self::clamp_rate_reduction(value as f64),
            "mix" | "wet" => self.mix = (value as f64).clamp(0.0, 1.0),
            _ => {}
        }
    }

    fn reset(&mut self) {
        self.sample_hold = [0.0; MAX_CHANNELS];
        self.sample_count = 0;
    }

    fn debug_name(&self) -> &'static str {
        "Bitcrush"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        let mut cloned = Bitcrush::new(self.bits, self.rate_reduction);
        cloned.mix = self.mix;
        Some(Box::new(cloned))
    }
}

/// Soft saturation (tape/tube-style).
///
/// At `amount` 0 the signal passes unchanged. Up to [`Saturate::FADE_IN`] the
/// curve fades in from the dry signal, so a knob turned up from 0 does not
/// jump. Tape mode bends the two half-waves differently, which adds DC, so a
/// DC blocker follows it on each channel.
pub struct Saturate {
    amount: f64,
    mode: SaturateMode,
    mix: f64,
    dc: [DcBlocker; MAX_CHANNELS],
    sample_rate: f64,
}

#[derive(Clone, Copy)]
pub enum SaturateMode {
    Tape,
    Tube,
    Hard,
}

impl Saturate {
    /// The amount at which the curve is fully in.
    const FADE_IN: f64 = 0.05;

    pub fn new(amount: f64) -> Self {
        Self {
            amount: amount.clamp(0.0, 1.0),
            mode: SaturateMode::Tape,
            mix: 1.0,
            dc: [DcBlocker::default(); MAX_CHANNELS],
            sample_rate: 44100.0,
        }
    }

    pub fn with_mode(mut self, mode: SaturateMode) -> Self {
        self.mode = mode;
        self
    }

    pub fn with_mix(mut self, mix: f64) -> Self {
        self.mix = mix.clamp(0.0, 1.0);
        self
    }

    #[inline(always)]
    fn fast_exp_neg_f32(x: f32) -> f32 {
        // Fast inline `exp(x)` for `x <= 0`, accurate to ~3e-7 (>125 dB SNR).
        if x <= -87.0 {
            return 0.0;
        }
        let t = x * std::f32::consts::LOG2_E;
        let ti = t.floor();
        let f = t - ti;
        let k = ti as i32;
        let p = 1.0
            + f * (0.693_147_2
                + f * (0.240_226_5
                    + f * (0.055_504_11
                        + f * (0.009_618_129 + f * 0.001_333_355_8))));
        f32::from_bits(((k + 127) as u32) << 23) * p
    }

    #[inline(always)]
    fn shape(mode: SaturateMode, x: f32) -> f32 {
        match mode {
            SaturateMode::Tape => {
                if x >= 0.0 {
                    1.0 - Self::fast_exp_neg_f32(-x * 1.5)
                } else {
                    -1.0 + Self::fast_exp_neg_f32(x * 1.2)
                }
            }
            SaturateMode::Tube => x / (1.0 + x.abs()).sqrt(),
            SaturateMode::Hard => x.clamp(-1.0, 1.0),
        }
    }
}

impl Processor for Saturate {
    downcastable!();

    fn copy_state_from(&mut self, other: &dyn Processor) -> bool {
        let Some(other) = state_source::<Self>(other) else { return false };
        self.dc = other.dc;
        true
    }

    fn process(&mut self, ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        self.sample_rate = ctx.sample_rate;
        if self.amount <= 0.0 {
            process_per_channel(ctx, inputs, output, |_, dry| dry);
            return;
        }
        let drive = 1.0 + self.amount as f32 * 3.0;
        let presence = (self.amount / Self::FADE_IN).min(1.0) as f32;
        let mix = self.mix as f32;
        let mode = self.mode;
        let pole = DcBlocker::pole(10.0, self.sample_rate);
        let block_dc = matches!(mode, SaturateMode::Tape);

        process_per_channel(ctx, inputs, output, |ch, dry| {
            let mut shaped = Self::shape(mode, dry * drive);
            if block_dc {
                shaped = self.dc[ch].tick(shaped as f64, pole) as f32;
            }
            let wet = dry + (shaped - dry) * presence;
            dry * (1.0 - mix) + wet * mix
        });
    }

    fn set_param(&mut self, name: &str, value: f32) {
        match name {
            "amount" | "drive" | "saturation" => self.amount = (value as f64).clamp(0.0, 1.0),
            "mix" | "wet" => self.mix = (value as f64).clamp(0.0, 1.0),
            "mode" => {
                self.mode = match value as i32 {
                    0 => SaturateMode::Tape,
                    1 => SaturateMode::Tube,
                    _ => SaturateMode::Hard,
                }
            }
            _ => {}
        }
    }

    fn reset(&mut self) {
        self.dc = [DcBlocker::default(); MAX_CHANNELS];
    }

    fn debug_name(&self) -> &'static str {
        "Saturate"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        let mut cloned = Saturate::new(self.amount).with_mode(self.mode);
        cloned.mix = self.mix;
        Some(Box::new(cloned))
    }
}

/// Harmonic exciter: high-band extraction + nonlinear enhancement mixed back in.
pub struct Exciter {
    amount: f64,
    cutoff: f64,
    mix: f64,
    color: f64,
    sample_rate: f64,
    /// Per channel: input and output of the two high-pass stages.
    hp: [[f32; 4]; MAX_CHANNELS],
    /// The bias makes the shaper asymmetric, so its output carries DC.
    dc: [DcBlocker; MAX_CHANNELS],
}

impl Exciter {
    pub fn new(amount: f64, cutoff: f64, mix: f64) -> Self {
        Self {
            amount: amount.clamp(0.0, 1.0),
            cutoff: cutoff.clamp(500.0, 12000.0),
            mix: mix.clamp(0.0, 1.0),
            color: 0.5,
            sample_rate: 44100.0,
            hp: [[0.0; 4]; MAX_CHANNELS],
            dc: [DcBlocker::default(); MAX_CHANNELS],
        }
    }

    pub fn with_color(mut self, color: f64) -> Self {
        self.color = color.clamp(0.0, 1.0);
        self
    }

    fn highpass_alpha(&self) -> f64 {
        let sr = self.sample_rate.max(1.0);
        let fc = self.cutoff.clamp(20.0, sr * 0.45);
        let rc = 1.0 / (2.0 * PI * fc);
        let dt = 1.0 / sr;
        rc / (rc + dt)
    }
}

impl Processor for Exciter {
    downcastable!();

    fn copy_state_from(&mut self, other: &dyn Processor) -> bool {
        let Some(other) = state_source::<Self>(other) else { return false };
        self.hp = other.hp;
        self.dc = other.dc;
        true
    }

    fn process(&mut self, ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        self.sample_rate = ctx.sample_rate;
        let alpha = self.highpass_alpha() as f32;
        let amount = self.amount as f32;
        let mix = self.mix as f32;
        let color = self.color as f32;
        let even_bias = (color - 0.5) * (0.30 * (0.35 + amount * 0.65));
        let harmonic_gain = amount * (0.55 + 0.45 * color);
        let pole = DcBlocker::pole(10.0, self.sample_rate);

        process_per_channel(ctx, inputs, output, |ch, dry| {
            let [hp_x1, hp_y1, hp2_x1, hp2_y1] = &mut self.hp[ch];
            let high1 = alpha * (*hp_y1 + dry - *hp_x1);
            *hp_x1 = dry;
            *hp_y1 = high1;
            let high = alpha * (*hp2_y1 + high1 - *hp2_x1);
            *hp2_x1 = high1;
            *hp2_y1 = high;

            let drive = 1.0 + amount * 14.0;
            let shaped = (high * drive + even_bias).tanh() - even_bias.tanh();
            let harmonic = self.dc[ch].tick(((shaped - high) * harmonic_gain) as f64, pole) as f32;
            let wet = dry + harmonic;

            dry * (1.0 - mix) + wet * mix
        });
    }

    fn set_param(&mut self, name: &str, value: f32) {
        match name {
            "amount" | "drive" | "harmonics" => {
                self.amount = (value as f64).clamp(0.0, 1.0);
            }
            "freq" | "cutoff" | "tone" => {
                self.cutoff = (value as f64).clamp(500.0, 12000.0);
            }
            "mix" | "wet" => {
                self.mix = (value as f64).clamp(0.0, 1.0);
            }
            "color" | "character" | "bias" => {
                self.color = (value as f64).clamp(0.0, 1.0);
            }
            _ => {}
        }
    }

    fn reset(&mut self) {
        self.hp = [[0.0; 4]; MAX_CHANNELS];
        self.dc = [DcBlocker::default(); MAX_CHANNELS];
    }

    fn debug_name(&self) -> &'static str {
        "Exciter"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        Some(Box::new(
            Exciter::new(self.amount, self.cutoff, self.mix).with_color(self.color),
        ))
    }
}

/// De-esser: dynamic attenuation of high-frequency sibilance.
pub struct DeEsser {
    cutoff: f64,
    threshold_db: f64,
    ratio: f64,
    attack: f64,
    release: f64,
    mix: f64,
    sample_rate: f64,
    /// Per channel: last input and output of the high-pass.
    hp: [[f32; 2]; MAX_CHANNELS],
    envelope: f32,
}

impl DeEsser {
    pub fn new(cutoff: f64, threshold_db: f64, ratio: f64, attack: f64, release: f64, mix: f64) -> Self {
        Self {
            cutoff: cutoff.clamp(2000.0, 12000.0),
            threshold_db: threshold_db.clamp(-60.0, -3.0),
            ratio: ratio.clamp(1.0, 20.0),
            attack: attack.clamp(0.0005, 0.05),
            release: release.clamp(0.005, 0.4),
            mix: mix.clamp(0.0, 1.0),
            sample_rate: 44100.0,
            hp: [[0.0; 2]; MAX_CHANNELS],
            envelope: 0.0,
        }
    }

    fn highpass_alpha(&self) -> f64 {
        let sr = self.sample_rate.max(1.0);
        let fc = self.cutoff.clamp(20.0, sr * 0.45);
        let rc = 1.0 / (2.0 * PI * fc);
        let dt = 1.0 / sr;
        rc / (rc + dt)
    }

    fn time_coeff(time_sec: f64, sample_rate: f64) -> f32 {
        (-1.0 / (time_sec.max(1e-4) * sample_rate.max(1.0))).exp() as f32
    }
}

impl Processor for DeEsser {
    downcastable!();

    fn copy_state_from(&mut self, other: &dyn Processor) -> bool {
        let Some(other) = state_source::<Self>(other) else { return false };
        self.hp = other.hp;
        self.envelope = other.envelope;
        true
    }

    fn process(&mut self, ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        self.sample_rate = ctx.sample_rate;

        let alpha = self.highpass_alpha() as f32;
        let attack_coeff = Self::time_coeff(self.attack, self.sample_rate);
        let release_coeff = Self::time_coeff(self.release, self.sample_rate);
        let threshold_lin = 10.0_f32.powf(self.threshold_db as f32 / 20.0).max(1e-6);
        let ratio_factor = 1.0_f32 - (1.0_f32 / self.ratio as f32);
        let mix = self.mix as f32;

        // The detector takes the louder high band of the two channels, and
        // one gain applies to both, so a sibilant in one side does not move
        // the image.
        process_stereo_frames(ctx, inputs, output, |left, right| {
            let mut high = [0.0f32; 2];
            for (ch, dry) in [left, right].into_iter().enumerate() {
                let [x1, y1] = &mut self.hp[ch];
                high[ch] = alpha * (*y1 + dry - *x1);
                *x1 = dry;
                *y1 = high[ch];
            }

            let detector = high[0].abs().max(high[1].abs());
            let coeff = if detector > self.envelope { attack_coeff } else { release_coeff };
            self.envelope = coeff * self.envelope + (1.0 - coeff) * detector;

            let mut gain = 1.0_f32;
            if self.envelope > threshold_lin {
                let over = (self.envelope / threshold_lin).max(1.0 + f32::EPSILON);
                let over_db = 20.0 * over.log10();
                let reduction_db = over_db * ratio_factor;
                gain = 10.0_f32.powf(-reduction_db / 20.0);
            }

            let wet_l = left - high[0] + high[0] * gain;
            let wet_r = right - high[1] + high[1] * gain;
            (left * (1.0 - mix) + wet_l * mix, right * (1.0 - mix) + wet_r * mix)
        });
    }

    fn set_param(&mut self, name: &str, value: f32) {
        match name {
            "cutoff" | "freq" | "tone" => self.cutoff = (value as f64).clamp(2000.0, 12000.0),
            "threshold" | "thresh" | "sensitivity" => {
                self.threshold_db = (value as f64).clamp(-60.0, -3.0)
            }
            "ratio" => self.ratio = (value as f64).clamp(1.0, 20.0),
            "attack" => self.attack = (value as f64).clamp(0.0005, 0.05),
            "release" => self.release = (value as f64).clamp(0.005, 0.4),
            "mix" | "wet" => self.mix = (value as f64).clamp(0.0, 1.0),
            _ => {}
        }
    }

    fn reset(&mut self) {
        self.hp = [[0.0; 2]; MAX_CHANNELS];
        self.envelope = 0.0;
    }

    fn debug_name(&self) -> &'static str {
        "DeEsser"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        Some(Box::new(DeEsser::new(
            self.cutoff,
            self.threshold_db,
            self.ratio,
            self.attack,
            self.release,
            self.mix,
        )))
    }
}

/// Transient shaper: independent attack/sustain emphasis control.
pub struct Transient {
    attack: f64,
    sustain: f64,
    mix: f64,
    sample_rate: f64,
    env_fast: f32,
    env_slow: f32,
}

impl Transient {
    pub fn new(attack: f64, sustain: f64, mix: f64) -> Self {
        Self {
            attack: attack.clamp(-1.0, 2.0),
            sustain: sustain.clamp(-1.0, 2.0),
            mix: mix.clamp(0.0, 1.0),
            sample_rate: 44100.0,
            env_fast: 0.0,
            env_slow: 0.0,
        }
    }

    fn coeff(time_sec: f64, sample_rate: f64) -> f32 {
        (-1.0 / (time_sec.max(1e-4) * sample_rate.max(1.0))).exp() as f32
    }
}

impl Processor for Transient {
    downcastable!();

    fn copy_state_from(&mut self, other: &dyn Processor) -> bool {
        let Some(other) = state_source::<Self>(other) else { return false };
        self.env_fast = other.env_fast;
        self.env_slow = other.env_slow;
        true
    }

    fn process(&mut self, ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        self.sample_rate = ctx.sample_rate;
        let fast_coeff = Self::coeff(0.003, self.sample_rate);
        let slow_coeff = Self::coeff(0.060, self.sample_rate);
        let attack_amt = self.attack as f32;
        let sustain_amt = self.sustain as f32;
        let mix = self.mix as f32;

        // The envelopes follow the louder channel, and one gain applies to
        // both, so the image stays in place.
        process_stereo_frames(ctx, inputs, output, |left, right| {
            let level = left.abs().max(right.abs());
            self.env_fast = fast_coeff * self.env_fast + (1.0 - fast_coeff) * level;
            self.env_slow = slow_coeff * self.env_slow + (1.0 - slow_coeff) * level;

            let delta = self.env_fast - self.env_slow;
            let norm = delta / (self.env_slow + 0.02);
            let attack_term = norm.max(0.0);
            let sustain_term = (-norm).max(0.0);

            let gain = ((1.0 + attack_amt * attack_term) * (1.0 + sustain_amt * sustain_term))
                .clamp(0.0, 4.0);
            (left * (1.0 - mix) + left * gain * mix, right * (1.0 - mix) + right * gain * mix)
        });
    }

    fn set_param(&mut self, name: &str, value: f32) {
        match name {
            "attack" | "punch" => self.attack = (value as f64).clamp(-1.0, 2.0),
            "sustain" | "body" => self.sustain = (value as f64).clamp(-1.0, 2.0),
            "mix" | "wet" => self.mix = (value as f64).clamp(0.0, 1.0),
            _ => {}
        }
    }

    fn reset(&mut self) {
        self.env_fast = 0.0;
        self.env_slow = 0.0;
    }

    fn debug_name(&self) -> &'static str {
        "Transient"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        Some(Box::new(Transient::new(self.attack, self.sustain, self.mix)))
    }
}

/// Parametric EQ with low shelf, high shelf, and peak bands.
pub struct Eq {
    low_shelf_freq: f64,
    low_shelf_gain: f64,
    high_shelf_freq: f64,
    high_shelf_gain: f64,
    // Peak bands (freq, gain, q)
    bands: Vec<EqBand>,
    sample_rate: f64,
    // Filter state (biquads), one per channel.
    low_shelf_state: [[f64; 2]; MAX_CHANNELS],
    high_shelf_state: [[f64; 2]; MAX_CHANNELS],
    band_states: Vec<[[f64; 2]; MAX_CHANNELS]>,
    /// Peak band coefficients `(b0, b1, b2, a1, a2)`, refilled each block
    /// without allocating.
    band_coeffs: Vec<(f64, f64, f64, f64, f64)>,
}

struct EqBand {
    freq: f64,
    gain: f64,
    q: f64,
}

impl Eq {
    /// Create a new parametric EQ.
    pub fn new() -> Self {
        Self {
            low_shelf_freq: 100.0,
            low_shelf_gain: 0.0,
            high_shelf_freq: 8000.0,
            high_shelf_gain: 0.0,
            bands: Vec::new(),
            sample_rate: 44100.0,
            low_shelf_state: [[0.0; 2]; MAX_CHANNELS],
            high_shelf_state: [[0.0; 2]; MAX_CHANNELS],
            band_states: Vec::new(),
            band_coeffs: Vec::new(),
        }
    }

    /// Set low shelf parameters.
    pub fn low_shelf(mut self, freq: f64, gain_db: f64) -> Self {
        self.low_shelf_freq = freq;
        self.low_shelf_gain = gain_db;
        self
    }

    /// Set high shelf parameters.
    pub fn high_shelf(mut self, freq: f64, gain_db: f64) -> Self {
        self.high_shelf_freq = freq;
        self.high_shelf_gain = gain_db;
        self
    }

    /// Add a peak band.
    pub fn add_band(mut self, freq: f64, gain_db: f64, q: f64) -> Self {
        self.bands.push(EqBand {
            freq,
            gain: gain_db,
            q: q.max(0.1),
        });
        self.band_states.push([[0.0; 2]; MAX_CHANNELS]);
        self.band_coeffs.reserve(1);
        self
    }

    fn db_to_linear(db: f64) -> f64 {
        10.0_f64.powf(db / 20.0)
    }

    fn process_biquad(x: f64, state: &mut [f64; 2], b0: f64, b1: f64, b2: f64, a1: f64, a2: f64) -> f64 {
        let y = b0 * x + state[0];
        state[0] = flush_tiny(b1 * x - a1 * y + state[1]);
        state[1] = flush_tiny(b2 * x - a2 * y);
        y
    }
}

impl Processor for Eq {
    downcastable!();

    fn copy_state_from(&mut self, other: &dyn Processor) -> bool {
        let Some(other) = state_source::<Self>(other) else { return false };
        if self.band_states.len() != other.band_states.len() {
            return false;
        }
        self.low_shelf_state = other.low_shelf_state;
        self.high_shelf_state = other.high_shelf_state;
        self.band_states.copy_from_slice(&other.band_states);
        true
    }

    fn process(&mut self, ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        self.sample_rate = ctx.sample_rate;

        // Calculate coefficients for shelves
        let w0_low = 2.0 * PI * cutoff_for_rate(self.low_shelf_freq, self.sample_rate) / self.sample_rate;
        let a_low = Self::db_to_linear(self.low_shelf_gain / 2.0);
        let cos_w0_low = w0_low.cos();
        let sin_w0_low = w0_low.sin();
        let alpha_low = sin_w0_low / 2.0 * ((a_low + 1.0 / a_low) * (1.0 / 0.707 - 1.0) + 2.0).sqrt();

        let b0_low = a_low * ((a_low + 1.0) - (a_low - 1.0) * cos_w0_low + 2.0 * a_low.sqrt() * alpha_low);
        let b1_low = 2.0 * a_low * ((a_low - 1.0) - (a_low + 1.0) * cos_w0_low);
        let b2_low = a_low * ((a_low + 1.0) - (a_low - 1.0) * cos_w0_low - 2.0 * a_low.sqrt() * alpha_low);
        let a0_low = (a_low + 1.0) + (a_low - 1.0) * cos_w0_low + 2.0 * a_low.sqrt() * alpha_low;
        let a1_low = -2.0 * ((a_low - 1.0) + (a_low + 1.0) * cos_w0_low);
        let a2_low = (a_low + 1.0) + (a_low - 1.0) * cos_w0_low - 2.0 * a_low.sqrt() * alpha_low;

        // Normalize low shelf
        let b0_low = b0_low / a0_low;
        let b1_low = b1_low / a0_low;
        let b2_low = b2_low / a0_low;
        let a1_low = a1_low / a0_low;
        let a2_low = a2_low / a0_low;

        // High shelf coefficients
        let w0_high = 2.0 * PI * cutoff_for_rate(self.high_shelf_freq, self.sample_rate) / self.sample_rate;
        let a_high = Self::db_to_linear(self.high_shelf_gain / 2.0);
        let cos_w0_high = w0_high.cos();
        let sin_w0_high = w0_high.sin();
        let alpha_high = sin_w0_high / 2.0 * ((a_high + 1.0 / a_high) * (1.0 / 0.707 - 1.0) + 2.0).sqrt();

        let b0_high = a_high * ((a_high + 1.0) + (a_high - 1.0) * cos_w0_high + 2.0 * a_high.sqrt() * alpha_high);
        let b1_high = -2.0 * a_high * ((a_high - 1.0) + (a_high + 1.0) * cos_w0_high);
        let b2_high = a_high * ((a_high + 1.0) + (a_high - 1.0) * cos_w0_high - 2.0 * a_high.sqrt() * alpha_high);
        let a0_high = (a_high + 1.0) - (a_high - 1.0) * cos_w0_high + 2.0 * a_high.sqrt() * alpha_high;
        let a1_high = 2.0 * ((a_high - 1.0) - (a_high + 1.0) * cos_w0_high);
        let a2_high = (a_high + 1.0) - (a_high - 1.0) * cos_w0_high - 2.0 * a_high.sqrt() * alpha_high;

        // Normalize high shelf
        let b0_high = b0_high / a0_high;
        let b1_high = b1_high / a0_high;
        let b2_high = b2_high / a0_high;
        let a1_high = a1_high / a0_high;
        let a2_high = a2_high / a0_high;

        // Pre-compute peak band coefficients (Audio EQ Cookbook peaking EQ)
        let sample_rate = self.sample_rate;
        self.band_coeffs.clear();
        self.band_coeffs.extend(self.bands.iter().map(|band| {
            let w0 = 2.0 * PI * cutoff_for_rate(band.freq, sample_rate) / sample_rate;
            let a = Self::db_to_linear(band.gain / 2.0);
            let alpha = w0.sin() / (2.0 * band.q);
            let cos_w0 = w0.cos();
            let norm = 1.0 + alpha / a;
            (
                (1.0 + alpha * a) / norm,   // b0
                (-2.0 * cos_w0) / norm,      // b1
                (1.0 - alpha * a) / norm,    // b2
                (-2.0 * cos_w0) / norm,      // a1
                (1.0 - alpha / a) / norm,    // a2
            )
        }));

        process_per_channel(ctx, inputs, output, |ch, dry| {
            let mut x = dry as f64;

            if self.low_shelf_gain.abs() > 0.001 {
                x = Self::process_biquad(x, &mut self.low_shelf_state[ch], b0_low, b1_low, b2_low, a1_low, a2_low);
            }
            if self.high_shelf_gain.abs() > 0.001 {
                x = Self::process_biquad(x, &mut self.high_shelf_state[ch], b0_high, b1_high, b2_high, a1_high, a2_high);
            }
            for (j, &(b0, b1, b2, a1, a2)) in self.band_coeffs.iter().enumerate() {
                if self.bands[j].gain.abs() > 0.001 {
                    x = Self::process_biquad(x, &mut self.band_states[j][ch], b0, b1, b2, a1, a2);
                }
            }
            x as f32
        });
    }

    fn set_param(&mut self, name: &str, value: f32) {
        match name {
            "low_shelf_freq" => self.low_shelf_freq = (value as f64).clamp(20.0, 500.0),
            "low_shelf_gain" => self.low_shelf_gain = (value as f64).clamp(-24.0, 24.0),
            "high_shelf_freq" => self.high_shelf_freq = (value as f64).clamp(2000.0, 20000.0),
            "high_shelf_gain" => self.high_shelf_gain = (value as f64).clamp(-24.0, 24.0),
            // The first peak band, the one band of `eq_peak`.
            "peak_freq" | "peak_gain" | "peak_q" => {
                if let Some(band) = self.bands.first_mut() {
                    let value = value as f64;
                    match name {
                        "peak_freq" => band.freq = value.clamp(20.0, 20000.0),
                        "peak_gain" => band.gain = value.clamp(-24.0, 24.0),
                        _ => band.q = value.clamp(0.1, 18.0),
                    }
                }
            }
            _ => {}
        }
    }

    fn reset(&mut self) {
        self.low_shelf_state = [[0.0; 2]; MAX_CHANNELS];
        self.high_shelf_state = [[0.0; 2]; MAX_CHANNELS];
        self.band_states.fill([[0.0; 2]; MAX_CHANNELS]);
    }

    fn debug_name(&self) -> &'static str {
        "Eq"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        let mut eq = Eq::new()
            .low_shelf(self.low_shelf_freq, self.low_shelf_gain)
            .high_shelf(self.high_shelf_freq, self.high_shelf_gain);
        for band in &self.bands {
            eq = eq.add_band(band.freq, band.gain, band.q);
        }
        Some(Box::new(eq))
    }
}

impl Default for Eq {
    fn default() -> Self {
        Self::new()
    }
}

/// One-knob tilt EQ.
///
/// Positive amount brightens (boost highs / cut lows), negative amount darkens.
/// Internally this splits the signal into low/high components around a pivot
/// frequency and applies opposite gains.
pub struct TiltEq {
    amount_db: f64,
    pivot_freq: f64,
    mix: f64,
    sample_rate: f64,
    low_state: [f64; MAX_CHANNELS],
    low_coeff: f64,
    needs_update: bool,
}

impl TiltEq {
    pub fn new(amount_db: f64, pivot_freq: f64, mix: f64) -> Self {
        Self {
            amount_db: amount_db.clamp(-24.0, 24.0),
            pivot_freq: pivot_freq.clamp(60.0, 12000.0),
            mix: mix.clamp(0.0, 1.0),
            sample_rate: 44100.0,
            low_state: [0.0; MAX_CHANNELS],
            low_coeff: 0.0,
            needs_update: true,
        }
    }

    fn db_to_linear(db: f64) -> f64 {
        10.0_f64.powf(db / 20.0)
    }

    fn update_coeff(&mut self) {
        let omega = 2.0 * PI * cutoff_for_rate(self.pivot_freq, self.sample_rate.max(1.0)) / self.sample_rate.max(1.0);
        self.low_coeff = (-omega).exp().clamp(0.0, 0.999999);
        self.needs_update = false;
    }
}

impl Processor for TiltEq {
    downcastable!();

    fn copy_state_from(&mut self, other: &dyn Processor) -> bool {
        let Some(other) = state_source::<Self>(other) else { return false };
        self.low_state = other.low_state;
        true
    }

    fn process(&mut self, ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        if self.sample_rate != ctx.sample_rate {
            self.sample_rate = ctx.sample_rate;
            self.needs_update = true;
        }
        if self.needs_update {
            self.update_coeff();
        }

        let a = self.low_coeff;
        let low_gain = Self::db_to_linear(-0.5 * self.amount_db) as f32;
        let high_gain = Self::db_to_linear(0.5 * self.amount_db) as f32;
        let mix = self.mix as f32;
        let dry_mix = 1.0 - mix;

        process_per_channel(ctx, inputs, output, |ch, dry| {
            let low = ((1.0 - a) as f32) * dry + (a as f32) * self.low_state[ch] as f32;
            self.low_state[ch] = flush_tiny(low as f64);
            let high = dry - low;
            let wet = low * low_gain + high * high_gain;
            dry * dry_mix + wet * mix
        });
    }

    fn set_param(&mut self, name: &str, value: f32) {
        match name {
            "amount" | "tilt" | "db" | "gain" => {
                self.amount_db = (value as f64).clamp(-24.0, 24.0);
            }
            "pivot" | "freq" | "cutoff" => {
                self.pivot_freq = (value as f64).clamp(60.0, 12000.0);
                self.needs_update = true;
            }
            "mix" | "wet" => {
                self.mix = (value as f64).clamp(0.0, 1.0);
            }
            _ => {}
        }
    }

    fn reset(&mut self) {
        self.low_state = [0.0; MAX_CHANNELS];
    }

    fn debug_name(&self) -> &'static str {
        "TiltEq"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        Some(Box::new(TiltEq::new(self.amount_db, self.pivot_freq, self.mix)))
    }
}

/// True-peak lookahead limiter.
///
/// The limiter measures the level of the signal a converter rebuilds, not
/// only of its samples. Each channel runs through a four-times interpolator
/// (see [`crate::stdlib::oversample`]), and a parabola through the three
/// points around each local peak finds the top between them. The frame's
/// true peak is the largest of these on either channel.
///
/// The gain the frame needs is `ceiling / true_peak`, capped at 1. The
/// limiter takes the smallest needed gain of the last `lookahead + 2·spread`
/// frames (the hold), lets it recover toward the held value with the release
/// time, and averages it over the lookahead window. It applies that gain to
/// the input delayed to line up with the middle of the hold. Every gain in
/// the window is at most what the frames up to `spread` either side of the
/// output frame need, so the gain stays under the ceiling across the span
/// the converter's rebuild reads, and the gain moves smoothly, so a steady
/// tone stays clean. One gain applies to both channels, so the image stays
/// in place.
///
/// The output is delayed by [`Limiter::latency_samples`] frames: 5 ms of
/// lookahead, the interpolator's 16 frames and the 8 frames of spread. The
/// detector aims 0.1 dB under the ceiling (see `MARGIN_DB`).
pub struct Limiter {
    ceiling: f64,      // dB
    release: f64,      // seconds
    sample_rate: f64,
    lookahead: usize,
    /// Delayed input, per channel.
    delay: [Vec<f32>; MAX_CHANNELS],
    delay_pos: usize,
    /// Four-times interpolators that measure the true peak, per channel.
    interpolators: [crate::stdlib::oversample::Interpolator; MAX_CHANNELS],
    /// The last two interpolated points per channel, for the parabola that
    /// finds a peak between them and the next one.
    recent: [[f64; 2]; MAX_CHANNELS],
    /// Smallest needed gain over the hold window, kept as the largest
    /// `1 / gain`.
    hold: SlidingMax,
    /// The largest input of the frames the interpolator reads.
    input_peak: SlidingMax,
    /// Needed gain after release smoothing.
    released: f64,
    /// Ring of the last `lookahead` released gains and their running sum.
    window: Vec<f64>,
    window_pos: usize,
    window_sum: f64,
    meter: crate::audio::meter::GainReductionMeter,
    /// Smallest and summed gain of the current block, for the meter.
    block_min_gain: f64,
    block_gain_sum: f64,
}

impl Limiter {
    const LOOKAHEAD_SECONDS: f64 = 0.005;
    /// Frames either side of an output frame whose need the gain respects.
    const SPREAD: usize = 8;
    /// How far under the ceiling the detector aims, in dB. While the gain
    /// moves, the rebuilt wave of the output is not exactly the gain times
    /// the rebuilt wave of the input, and dense content near the Nyquist
    /// frequency can rise up to about 0.15 dB above the target. The margin
    /// keeps that under the ceiling.
    const MARGIN_DB: f64 = 0.1;

    pub fn new(ceiling: f64, release: f64) -> Self {
        crate::stdlib::oversample::warm_up();
        let mut limiter = Self {
            ceiling: ceiling.min(0.0),
            release: release.max(0.001),
            sample_rate: 44100.0,
            lookahead: 1,
            delay: [Vec::new(), Vec::new()],
            delay_pos: 0,
            interpolators: Default::default(),
            recent: [[0.0; 2]; MAX_CHANNELS],
            hold: SlidingMax::new(1),
            input_peak: SlidingMax::new(crate::stdlib::oversample::Interpolator::SPAN),
            released: 1.0,
            window: Vec::new(),
            window_pos: 0,
            window_sum: 0.0,
            meter: crate::audio::meter::GainReductionMeter::new(),
            block_min_gain: 1.0,
            block_gain_sum: 0.0,
        };
        limiter.build();
        limiter
    }

    /// How many frames the limiter delays the signal at `sample_rate`.
    pub fn latency_samples(sample_rate: f64) -> usize {
        Self::lookahead_len(sample_rate) - 1 + Self::SPREAD + crate::stdlib::oversample::Interpolator::DELAY
    }

    fn lookahead_len(sample_rate: f64) -> usize {
        (Self::LOOKAHEAD_SECONDS * sample_rate).round().max(1.0) as usize
    }

    fn db_to_linear(db: f64) -> f64 {
        10.0_f64.powf(db / 20.0)
    }

    /// Allocate the buffers for the current sample rate and clear the state.
    fn build(&mut self) {
        self.lookahead = Self::lookahead_len(self.sample_rate);
        let delay = Self::latency_samples(self.sample_rate) + 1;
        self.delay = [vec![0.0; delay], vec![0.0; delay]];
        self.hold = SlidingMax::new(self.lookahead + 2 * Self::SPREAD);
        self.window = vec![1.0; self.lookahead];
        self.clear_state();
    }

    fn clear_state(&mut self) {
        for line in &mut self.delay {
            line.fill(0.0);
        }
        self.delay_pos = 0;
        for interpolator in &mut self.interpolators {
            interpolator.clear();
        }
        self.recent = [[0.0; 2]; MAX_CHANNELS];
        self.hold.clear();
        self.input_peak.clear();
        self.released = 1.0;
        self.window.fill(1.0);
        self.window_pos = 0;
        self.window_sum = self.lookahead as f64;
        self.block_min_gain = 1.0;
        self.block_gain_sum = 0.0;
    }

    /// The true peak of one channel over the four points of a frame: the
    /// largest point, or the top of a parabola through a point that is
    /// larger than both of its neighbours.
    #[inline]
    fn true_peak(points: [f64; 4], recent: &mut [f64; 2]) -> f64 {
        let mut peak = 0.0f64;
        for x in points {
            let [a, b] = *recent;
            let size = b.abs();
            peak = peak.max(size);
            // Look at `b` as a positive peak, whatever its sign.
            let (a, c) = if b < 0.0 { (-a, -x) } else { (a, x) };
            let curve = 2.0 * size - a - c;
            if size >= a && size >= c && curve > 0.0 {
                peak = peak.max(size + (a - c) * (a - c) / (8.0 * curve));
            }
            *recent = [b, x];
        }
        peak.max(points[3].abs())
    }
}

impl Processor for Limiter {
    downcastable!();

    fn copy_state_from(&mut self, other: &dyn Processor) -> bool {
        let Some(other) = state_source::<Self>(other) else { return false };
        let fits = buffers_fit(&self.delay, &other.delay)
            && self.window.len() == other.window.len()
            && self.hold.fits(&other.hold)
            && self.input_peak.fits(&other.input_peak);
        if !fits {
            return false;
        }
        copy_buffers(&mut self.delay, &other.delay);
        self.delay_pos = other.delay_pos;
        for (a, b) in self.interpolators.iter_mut().zip(&other.interpolators) {
            a.copy_from(b);
        }
        self.recent = other.recent;
        self.hold.copy_from(&other.hold);
        self.input_peak.copy_from(&other.input_peak);
        self.released = other.released;
        self.window.copy_from_slice(&other.window);
        self.window_pos = other.window_pos;
        self.window_sum = other.window_sum;
        self.block_min_gain = other.block_min_gain;
        self.block_gain_sum = other.block_gain_sum;
        true
    }

    fn process(&mut self, ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        if self.sample_rate != ctx.sample_rate {
            self.sample_rate = ctx.sample_rate;
            self.build();
        }

        let ceiling = Self::db_to_linear(self.ceiling);
        let target = Self::db_to_linear(self.ceiling - Self::MARGIN_DB);
        let bound = crate::stdlib::oversample::Interpolator::gain_bound();
        let release_coef = (-1.0 / (self.release * self.sample_rate)).exp();
        let inv_len = 1.0 / self.lookahead as f64;
        let delay_len = self.delay[0].len();
        let channels = ctx.channels.max(1);
        let frames = output.len() / channels;

        // Unity-gain fast path: when every sample in the block and the active
        // detector/hold history sits well below the limiting threshold, gain is
        // identically 1.0 across the entire block. Only the delay ring and the
        // trailing `SPAN` samples of the interpolator/peak tracker need updates.
        if channels == 2 && frames > 0 && self.released >= 1.0 && self.hold.current_max() <= 1.0
            && (self.window_sum - self.lookahead as f64).abs() < 1e-12
            && self.input_peak.current_max() * bound < target
        {
            let input = inputs.first().copied().unwrap_or(&[]);
            if input.len() >= frames * 2 {
                let mut block_max = 0.0f32;
                for &s in &input[..frames * 2] {
                    block_max = block_max.max(s.abs());
                }
                if (block_max as f64) * bound < target {
                    let ceiling_f = ceiling as f32;
                    let mut dp = self.delay_pos;
                    let (d0, d1) = self.delay.split_at_mut(1);
                    let dl = &mut d0[0];
                    let dr = &mut d1[0];
                    for (in_pair, out_pair) in input[..frames * 2]
                        .chunks_exact(2)
                        .zip(output[..frames * 2].chunks_exact_mut(2))
                    {
                        dl[dp] = in_pair[0];
                        dr[dp] = in_pair[1];
                        dp += 1;
                        if dp == delay_len {
                            dp = 0;
                        }
                        out_pair[0] = dl[dp].clamp(-ceiling_f, ceiling_f);
                        out_pair[1] = dr[dp].clamp(-ceiling_f, ceiling_f);
                    }
                    self.delay_pos = dp;
                    // Keep interpolator & peak window state bit-exact for the next block.
                    let span = crate::stdlib::oversample::Interpolator::SPAN;
                    let tail_start = frames.saturating_sub(span);
                    if tail_start > 0 {
                        self.input_peak.clear();
                    }
                    for pair in input[tail_start * 2..frames * 2].chunks_exact(2) {
                        let (l, r) = (pair[0] as f64, pair[1] as f64);
                        self.input_peak.push(l.abs().max(r.abs()));
                        self.interpolators[0].push_only(l);
                        self.interpolators[1].push_only(r);
                    }
                    self.recent = [[0.0; 2]; MAX_CHANNELS];
                    self.window_pos = (self.window_pos + frames) % self.lookahead;
                    self.meter.publish(0.0, 0.0, 0.0);
                    return;
                }
            }
        }

        process_stereo_frames(ctx, inputs, output, |left, right| {
            // While every input the interpolator reads is too small for any
            // point to reach the target, the points need not be computed.
            let loudest = self.input_peak.push(left.abs().max(right.abs()) as f64);
            let level = if loudest * bound < target {
                self.interpolators[0].push_only(left as f64);
                self.interpolators[1].push_only(right as f64);
                self.recent = [[0.0; 2]; MAX_CHANNELS];
                0.0
            } else {
                let points_l = self.interpolators[0].push(left as f64);
                let points_r = self.interpolators[1].push(right as f64);
                Self::true_peak(points_l, &mut self.recent[0]).max(Self::true_peak(points_r, &mut self.recent[1]))
            };

            // The gain this frame needs, held as its reciprocal so the hold
            // can keep the largest.
            let need = (level / target).max(1.0);
            let held = 1.0 / self.hold.push(need);

            // Fall at once, recover with the release time.
            self.released = if held <= self.released {
                held
            } else {
                held + (self.released - held) * release_coef
            };

            // Average over the lookahead window.
            self.window_sum += self.released - self.window[self.window_pos];
            self.window[self.window_pos] = self.released;
            self.window_pos = (self.window_pos + 1) % self.lookahead;
            let gain = (self.window_sum * inv_len).min(1.0);
            self.block_min_gain = self.block_min_gain.min(gain);
            self.block_gain_sum += gain;

            // Apply it to the input from `latency` frames ago: the slot after
            // the one just written.
            self.delay[0][self.delay_pos] = left;
            self.delay[1][self.delay_pos] = right;
            self.delay_pos = (self.delay_pos + 1) % delay_len;
            let out_l = self.delay[0][self.delay_pos];
            let out_r = self.delay[1][self.delay_pos];

            // The clamp only catches rounding in the last bit.
            (
                ((out_l as f64) * gain).clamp(-ceiling, ceiling) as f32,
                ((out_r as f64) * gain).clamp(-ceiling, ceiling) as f32,
            )
        });

        let frames = output.len() / ctx.channels.max(1);
        if frames > 0 {
            let reduction = |gain: f64| -20.0 * gain.max(1e-10).log10();
            let last = self.window_sum * inv_len;
            self.meter.publish(
                reduction(last.min(1.0)),
                reduction(self.block_gain_sum / frames as f64),
                reduction(self.block_min_gain),
            );
        }
        self.block_min_gain = 1.0;
        self.block_gain_sum = 0.0;
    }

    fn prepare(&mut self, sample_rate: f64, _max_frames: usize) {
        if self.sample_rate != sample_rate {
            self.sample_rate = sample_rate;
            self.build();
        }
    }

    fn set_param(&mut self, name: &str, value: f32) {
        match name {
            "ceiling" | "threshold" => self.ceiling = (value as f64).min(0.0),
            "release" => self.release = (value as f64).max(0.001),
            _ => {}
        }
    }

    fn reset(&mut self) {
        self.clear_state();
    }

    fn debug_name(&self) -> &'static str {
        "Limiter"
    }

    fn latency(&self, sample_rate: f64) -> usize {
        Self::latency_samples(sample_rate)
    }

    fn gain_reduction_meters(&self) -> Vec<crate::audio::meter::GainReductionMeter> {
        vec![self.meter.clone()]
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        let mut cloned = Limiter::new(self.ceiling, self.release);
        if cloned.sample_rate != self.sample_rate {
            cloned.sample_rate = self.sample_rate;
            cloned.build();
        }
        Some(Box::new(cloned))
    }
}

/// Flanger effect.
pub struct Flanger {
    lines: [Vec<f32>; MAX_CHANNELS],
    write_pos: usize,
    rate: f64,
    depth: f64,
    feedback: f64,
    mix: f64,
    phase: f64,
    sample_rate: f64,
}

impl Flanger {
    pub fn new(rate: f64, depth: f64, feedback: f64) -> Self {
        Self {
            lines: std::array::from_fn(|_| vec![0.0; 4410]), // ~100ms
            write_pos: 0,
            rate: rate.clamp(0.05, 5.0),
            depth: depth.clamp(0.0, 1.0),
            feedback: feedback.clamp(0.0, 0.95),
            mix: 0.5,
            phase: 0.0,
            sample_rate: 44100.0,
        }
    }

    fn read_interpolated(&self, ch: usize, delay: f64) -> f32 {
        read_linear(&self.lines[ch], self.write_pos, delay)
    }

    fn modulated_delay_samples(&self, lfo: f64) -> f64 {
        // Preserve flanger timing (in milliseconds) across sample rates.
        let sr_scale = self.sample_rate / 44100.0;
        let base_delay = 1.0 * sr_scale;
        let max_depth = 200.0 * sr_scale; // ~4.5ms at 44.1kHz
        base_delay + (1.0 + lfo) * 0.5 * self.depth * max_depth
    }
}

impl Processor for Flanger {
    downcastable!();

    fn copy_state_from(&mut self, other: &dyn Processor) -> bool {
        let Some(other) = state_source::<Self>(other) else { return false };
        if !buffers_fit(&self.lines, &other.lines) {
            return false;
        }
        copy_buffers(&mut self.lines, &other.lines);
        self.write_pos = other.write_pos;
        self.phase = other.phase;
        true
    }

    fn process(&mut self, ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        self.sample_rate = ctx.sample_rate;
        let phase_inc = self.rate / self.sample_rate;

        let feedback = self.feedback as f32;
        let mix = self.mix as f32;
        process_stereo_frames(ctx, inputs, output, |left, right| {
            let lfo = (self.phase * 2.0 * PI).sin();
            let delay = self.modulated_delay_samples(lfo);
            let delayed_l = self.read_interpolated(0, delay);
            let delayed_r = self.read_interpolated(1, delay);

            let len = self.lines[0].len();
            self.lines[0][self.write_pos] = flush_tiny_f32(left + delayed_l * feedback);
            self.lines[1][self.write_pos] = flush_tiny_f32(right + delayed_r * feedback);
            self.write_pos = (self.write_pos + 1) % len;

            self.phase += phase_inc;
            if self.phase >= 1.0 {
                self.phase -= 1.0;
            }

            (left * (1.0 - mix) + delayed_l * mix, right * (1.0 - mix) + delayed_r * mix)
        });
    }

    fn set_param(&mut self, name: &str, value: f32) {
        match name {
            "rate" | "freq" => self.rate = (value as f64).clamp(0.05, 5.0),
            "depth" => self.depth = (value as f64).clamp(0.0, 1.0),
            "feedback" | "fb" => self.feedback = (value as f64).clamp(0.0, 0.95),
            "mix" | "wet" => self.mix = (value as f64).clamp(0.0, 1.0),
            _ => {}
        }
    }

    fn reset(&mut self) {
        for line in &mut self.lines {
            line.fill(0.0);
        }
        self.write_pos = 0;
        self.phase = 0.0;
    }

    fn debug_name(&self) -> &'static str {
        "Flanger"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        let mut cloned = Flanger::new(self.rate, self.depth, self.feedback);
        cloned.mix = self.mix;
        Some(Box::new(cloned))
    }
}

/// Phaser effect.
pub struct Phaser {
    allpass_states: [Vec<[f64; 2]>; MAX_CHANNELS],
    rate: f64,
    depth: f64,
    stages: usize,
    feedback: f64,
    mix: f64,
    phase: f64,
    last_output: [f64; MAX_CHANNELS],
    sample_rate: f64,
}

impl Phaser {
    pub fn new(rate: f64, depth: f64, stages: usize) -> Self {
        let stages = stages.clamp(2, 12);
        Self {
            allpass_states: std::array::from_fn(|_| vec![[0.0; 2]; stages]),
            rate: rate.clamp(0.05, 5.0),
            depth: depth.clamp(0.0, 1.0),
            stages,
            feedback: 0.5,
            mix: 0.5,
            phase: 0.0,
            last_output: [0.0; MAX_CHANNELS],
            sample_rate: 44100.0,
        }
    }

    fn process_allpass(x: f64, state: &mut [f64; 2], coef: f64) -> f64 {
        let y = flush_tiny(-coef * x + state[0] + coef * state[1]);
        state[0] = x;
        state[1] = y;
        y
    }
}

impl Processor for Phaser {
    downcastable!();

    fn copy_state_from(&mut self, other: &dyn Processor) -> bool {
        let Some(other) = state_source::<Self>(other) else { return false };
        // A phaser with another number of stages keeps the stages both have
        // and the LFO's phase. Its other stages start from rest, which a
        // stage forgets within a few samples.
        for (mine, theirs) in self.allpass_states.iter_mut().zip(&other.allpass_states) {
            let common = mine.len().min(theirs.len());
            mine[..common].copy_from_slice(&theirs[..common]);
            mine[common..].fill([0.0; 2]);
        }
        self.phase = other.phase;
        self.last_output = other.last_output;
        true
    }

    fn process(&mut self, ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        self.sample_rate = ctx.sample_rate;
        let phase_inc = self.rate / self.sample_rate;

        let mix = self.mix as f32;
        process_stereo_frames(ctx, inputs, output, |left, right| {
            let lfo = (self.phase * 2.0 * PI).sin();
            let min_freq = 200.0;
            let max_freq = 4000.0;
            let freq = min_freq + (1.0 + lfo) * 0.5 * self.depth * (max_freq - min_freq);

            // The all-pass is stable while w0 stays below a quarter turn, so
            // the sweep stops below a fifth of the sample rate.
            let w0 = 2.0 * PI * freq.min(0.2 * self.sample_rate) / self.sample_rate;
            let coef = (w0.tan() - 1.0) / (w0.tan() + 1.0);

            let mut wet = [0.0f32; 2];
            for (ch, dry) in [left, right].into_iter().enumerate() {
                let mut x = dry as f64 + self.last_output[ch] * self.feedback;
                for state in &mut self.allpass_states[ch] {
                    x = Self::process_allpass(x, state, coef);
                }
                self.last_output[ch] = flush_tiny(x);
                wet[ch] = x as f32;
            }

            self.phase += phase_inc;
            if self.phase >= 1.0 {
                self.phase -= 1.0;
            }

            (left * (1.0 - mix) + wet[0] * mix, right * (1.0 - mix) + wet[1] * mix)
        });
    }

    fn set_param(&mut self, name: &str, value: f32) {
        match name {
            "rate" | "freq" => self.rate = (value as f64).clamp(0.05, 5.0),
            "depth" => self.depth = (value as f64).clamp(0.0, 1.0),
            "feedback" | "fb" => self.feedback = (value as f64).clamp(0.0, 0.95),
            "mix" | "wet" => self.mix = (value as f64).clamp(0.0, 1.0),
            _ => {}
        }
    }

    fn reset(&mut self) {
        for states in &mut self.allpass_states {
            for state in states.iter_mut() {
                *state = [0.0; 2];
            }
        }
        self.phase = 0.0;
        self.last_output = [0.0; MAX_CHANNELS];
    }

    fn debug_name(&self) -> &'static str {
        "Phaser"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        let mut cloned = Phaser::new(self.rate, self.depth, self.stages);
        cloned.feedback = self.feedback;
        cloned.mix = self.mix;
        Some(Box::new(cloned))
    }
}

/// Wavefolder effect for aggressive harmonic distortion.
///
/// Folds the waveform back on itself when it exceeds a threshold,
/// creating complex harmonic content essential for aggressive bass sounds.
pub struct Wavefolder {
    /// Fold amount (1.0 = single fold, higher = more folds).
    amount: f64,
    /// Symmetry (-1.0 to 1.0, 0.0 = symmetric).
    symmetry: f64,
    /// Dry/wet mix (0.0 = dry, 1.0 = wet).
    mix: f64,
    /// Oversampling factor (1, 2, or 4).
    oversample: usize,
    /// DC blocker state per channel: last input and output.
    dc_state: [[f64; 2]; MAX_CHANNELS],
    /// Previous dry sample per channel, for sub-sample interpolation.
    prev_input: [f64; MAX_CHANNELS],
}

impl Wavefolder {
    /// Create a new wavefolder.
    ///
    /// # Arguments
    /// * `amount` - Fold amount (1.0 - 10.0). Higher values create more folds.
    pub fn new(amount: f64) -> Self {
        Self {
            amount: amount.clamp(1.0, 10.0),
            symmetry: 0.0,
            mix: 1.0,
            oversample: 1,
            dc_state: [[0.0; 2]; MAX_CHANNELS],
            prev_input: [0.0; MAX_CHANNELS],
        }
    }

    /// Set symmetry (-1.0 to 1.0).
    pub fn with_symmetry(mut self, symmetry: f64) -> Self {
        self.symmetry = symmetry.clamp(-1.0, 1.0);
        self
    }

    /// Set dry/wet mix.
    pub fn with_mix(mut self, mix: f64) -> Self {
        self.mix = mix.clamp(0.0, 1.0);
        self
    }

    /// Enable oversampling for reduced aliasing.
    pub fn with_oversample(mut self, factor: usize) -> Self {
        self.oversample = factor.clamp(1, 4);
        self
    }

    /// Sine-based wavefold algorithm.
    /// Folds signal by wrapping through sine function.
    #[inline]
    fn fold(x: f64, amount: f64) -> f64 {
        // Scale input by fold amount
        let scaled = x * amount;

        // Use sine for smooth folding
        // The sine naturally wraps the signal, creating folds
        (scaled * PI * 0.5).sin()
    }

    /// Apply asymmetric wavefold with symmetry parameter.
    #[inline]
    fn asymmetric_fold(x: f64, amount: f64, symmetry: f64) -> f64 {
        // Apply asymmetry by adjusting fold amount for positive/negative
        let asym = symmetry * 0.5;
        if x >= 0.0 {
            Self::fold(x, amount * (1.0 + asym))
        } else {
            Self::fold(x, amount * (1.0 - asym))
        }
    }

    /// DC blocking filter to remove DC offset introduced by asymmetric folding.
    #[inline]
    fn dc_block(&mut self, ch: usize, x: f64) -> f64 {
        // Simple first-order DC blocker
        const COEF: f64 = 0.995;
        let state = &mut self.dc_state[ch];
        let y = flush_tiny(x - state[0] + COEF * state[1]);
        state[0] = x;
        state[1] = y;
        y
    }
}

impl Processor for Wavefolder {
    downcastable!();

    fn copy_state_from(&mut self, other: &dyn Processor) -> bool {
        let Some(other) = state_source::<Self>(other) else { return false };
        self.dc_state = other.dc_state;
        self.prev_input = other.prev_input;
        true
    }

    fn process(&mut self, ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        let os = self.oversample.clamp(1, 4);
        let os_inv = 1.0 / os as f64;

        process_per_channel(ctx, inputs, output, |ch, dry_f32| {
            let dry = dry_f32 as f64;
            let mut wet_sum = 0.0;
            for sub in 0..os {
                let t = (sub + 1) as f64 * os_inv;
                let x = self.prev_input[ch] + (dry - self.prev_input[ch]) * t;
                let folded = if self.symmetry.abs() < 0.01 {
                    Self::fold(x, self.amount)
                } else {
                    Self::asymmetric_fold(x, self.amount, self.symmetry)
                };
                wet_sum += folded;
            }
            self.prev_input[ch] = dry;
            let wet = self.dc_block(ch, wet_sum * os_inv);
            (dry * (1.0 - self.mix) + wet * self.mix) as f32
        });
    }

    fn set_param(&mut self, name: &str, value: f32) {
        match name {
            "amount" | "fold" | "folds" => self.amount = (value as f64).clamp(1.0, 10.0),
            "symmetry" | "sym" => self.symmetry = (value as f64).clamp(-1.0, 1.0),
            "mix" | "wet" => self.mix = (value as f64).clamp(0.0, 1.0),
            "oversample" | "os" => self.oversample = (value as usize).clamp(1, 4),
            _ => {}
        }
    }

    fn reset(&mut self) {
        self.dc_state = [[0.0; 2]; MAX_CHANNELS];
        self.prev_input = [0.0; MAX_CHANNELS];
    }

    fn debug_name(&self) -> &'static str {
        "Wavefolder"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        Some(Box::new(
            Wavefolder::new(self.amount)
                .with_symmetry(self.symmetry)
                .with_mix(self.mix)
                .with_oversample(self.oversample)
        ))
    }
}

/// Stutter/glitch effect for rhythmic buffer manipulation.
///
/// Captures audio into a buffer and replays it with various patterns,
/// creating the characteristic glitchy, stuttering effects of modern electronic music.
pub struct Stutter {
    /// Circular buffer for audio capture, one per channel.
    buffers: [Vec<f32>; MAX_CHANNELS],
    /// Write position in buffer.
    write_pos: usize,
    /// Read position in buffer.
    read_pos: usize,
    /// Stutter length in samples.
    stutter_length: usize,
    /// Number of samples until next retrigger.
    retrigger_countdown: usize,
    /// Retrigger interval in samples.
    retrigger_samples: usize,
    /// Playback direction.
    direction: StutterDirection,
    /// Current direction state (for ping-pong).
    current_forward: bool,
    /// Is stuttering active?
    active: bool,
    /// Crossfade length in samples.
    crossfade_length: usize,
    /// Crossfade position.
    crossfade_pos: usize,
    /// Previous sample for crossfade, per channel.
    crossfade_from: [f32; MAX_CHANNELS],
    /// Mix amount (0.0 = bypass, 1.0 = full effect).
    mix: f64,
    /// Sample rate for tempo sync.
    sample_rate: f64,
}

/// Stutter playback direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StutterDirection {
    #[default]
    Forward,
    Reverse,
    PingPong,
}

impl StutterDirection {
    pub fn from_str(s: &str) -> Self {
        match s.to_lowercase().as_str() {
            "reverse" | "rev" | "backwards" => StutterDirection::Reverse,
            "pingpong" | "ping-pong" | "pp" => StutterDirection::PingPong,
            _ => StutterDirection::Forward,
        }
    }
}

impl Stutter {
    /// Create a new stutter effect.
    ///
    /// # Arguments
    /// * `length_samples` - Length of stutter in samples.
    /// * `retrigger_samples` - Interval between retriggers in samples.
    pub fn new(length_samples: usize, retrigger_samples: usize) -> Self {
        // Allocate buffer for up to 2 seconds at 48kHz
        let max_samples = 96000;
        let length = length_samples.min(max_samples);
        let retrigger = retrigger_samples.max(1);

        Self {
            buffers: std::array::from_fn(|_| vec![0.0; max_samples]),
            write_pos: 0,
            read_pos: 0,
            stutter_length: length,
            retrigger_countdown: retrigger,
            retrigger_samples: retrigger,
            direction: StutterDirection::Forward,
            current_forward: true,
            active: true,
            crossfade_length: 64, // ~1.5ms at 44.1kHz
            crossfade_pos: 0,
            crossfade_from: [0.0; MAX_CHANNELS],
            mix: 1.0,
            sample_rate: 44100.0,
        }
    }

    /// Create with tempo-synced parameters.
    ///
    /// # Arguments
    /// * `length_beats` - Length in beats (e.g., 0.25 for 1/16 note).
    /// * `retrigger_beats` - Retrigger interval in beats.
    /// * `tempo` - BPM.
    /// * `sample_rate` - Sample rate in Hz.
    pub fn tempo_synced(length_beats: f64, retrigger_beats: f64, tempo: f64, sample_rate: f64) -> Self {
        let beat_samples = (60.0 / tempo) * sample_rate;
        let length_samples = (length_beats * beat_samples) as usize;
        let retrigger_samples = (retrigger_beats * beat_samples) as usize;
        Self::new(length_samples, retrigger_samples)
    }

    /// Set playback direction.
    pub fn with_direction(mut self, direction: StutterDirection) -> Self {
        self.direction = direction;
        self.current_forward = direction != StutterDirection::Reverse;
        self
    }

    /// Set mix amount.
    pub fn with_mix(mut self, mix: f64) -> Self {
        self.mix = mix.clamp(0.0, 1.0);
        self
    }

    fn retrigger(&mut self) {
        // Store sample for crossfade
        let len = self.buffers[0].len();
        self.crossfade_from = std::array::from_fn(|ch| self.buffers[ch][self.read_pos % len]);
        self.crossfade_pos = 0;

        // Reset read position
        match self.direction {
            StutterDirection::Forward => {
                self.read_pos = self.write_pos.saturating_sub(self.stutter_length);
                self.current_forward = true;
            }
            StutterDirection::Reverse => {
                self.read_pos = self.write_pos;
                self.current_forward = false;
            }
            StutterDirection::PingPong => {
                if self.current_forward {
                    self.read_pos = self.write_pos;
                    self.current_forward = false;
                } else {
                    self.read_pos = self.write_pos.saturating_sub(self.stutter_length);
                    self.current_forward = true;
                }
            }
        }

        self.retrigger_countdown = self.retrigger_samples;
    }
}

impl Processor for Stutter {
    downcastable!();

    /// The recorded slice and where playback is in it. A new stutter with
    /// another slice length starts its next slice at its own length.
    fn copy_state_from(&mut self, other: &dyn Processor) -> bool {
        let Some(other) = state_source::<Self>(other) else { return false };
        if !buffers_fit(&self.buffers, &other.buffers) {
            return false;
        }
        copy_buffers(&mut self.buffers, &other.buffers);
        self.write_pos = other.write_pos;
        self.read_pos = other.read_pos;
        self.retrigger_countdown = other.retrigger_countdown.min(self.retrigger_samples);
        self.current_forward = other.current_forward;
        self.active = other.active;
        self.crossfade_pos = other.crossfade_pos;
        self.crossfade_from = other.crossfade_from;
        true
    }

    fn process(&mut self, ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        self.sample_rate = ctx.sample_rate;
        let buf_len = self.buffers[0].len();
        let mix = self.mix as f32;

        process_stereo_frames(ctx, inputs, output, |left, right| {
            let write_idx = self.write_pos % buf_len;
            self.buffers[0][write_idx] = left;
            self.buffers[1][write_idx] = right;
            self.write_pos = (self.write_pos + 1) % buf_len;

            if !self.active {
                return (left, right);
            }

            let read_idx = self.read_pos % buf_len;
            let mut wet = [self.buffers[0][read_idx], self.buffers[1][read_idx]];

            if self.crossfade_pos < self.crossfade_length {
                let fade = self.crossfade_pos as f32 / self.crossfade_length as f32;
                for (w, from) in wet.iter_mut().zip(self.crossfade_from) {
                    *w = from * (1.0 - fade) + *w * fade;
                }
                self.crossfade_pos += 1;
            }

            if self.current_forward {
                self.read_pos = (self.read_pos + 1) % buf_len;
            } else {
                self.read_pos = if self.read_pos > 0 {
                    self.read_pos - 1
                } else {
                    buf_len - 1
                };
            }

            self.retrigger_countdown = self.retrigger_countdown.saturating_sub(1);
            if self.retrigger_countdown == 0 {
                self.retrigger();
            }

            (left * (1.0 - mix) + wet[0] * mix, right * (1.0 - mix) + wet[1] * mix)
        });
    }

    fn set_param(&mut self, name: &str, value: f32) {
        match name {
            "length" | "stutter_length" => {
                self.stutter_length = ((value as f64) * self.sample_rate) as usize;
                self.stutter_length = self.stutter_length.clamp(1, self.buffers[0].len() - 1);
            }
            "retrigger" | "retrigger_rate" => {
                self.retrigger_samples = ((value as f64) * self.sample_rate) as usize;
                self.retrigger_samples = self.retrigger_samples.max(1);
            }
            "direction" | "dir" => {
                self.direction = match value as i32 {
                    1 => StutterDirection::Reverse,
                    2 => StutterDirection::PingPong,
                    _ => StutterDirection::Forward,
                };
            }
            "active" | "on" => self.active = value > 0.5,
            "mix" | "wet" => self.mix = (value as f64).clamp(0.0, 1.0),
            _ => {}
        }
    }

    fn reset(&mut self) {
        for buffer in &mut self.buffers {
            buffer.fill(0.0);
        }
        self.write_pos = 0;
        self.read_pos = 0;
        self.retrigger_countdown = self.retrigger_samples;
        self.crossfade_pos = self.crossfade_length; // No crossfade at start
    }

    fn debug_name(&self) -> &'static str {
        "Stutter"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        Some(Box::new(
            Stutter::new(self.stutter_length, self.retrigger_samples)
                .with_direction(self.direction)
                .with_mix(self.mix)
        ))
    }
}

/// Granular pitch shifter.
///
/// Uses two read heads with crossfading to shift pitch by a given number of semitones.
pub struct PitchShift {
    buffers: [Vec<f32>; MAX_CHANNELS],
    write_pos: usize,
    read_pos_a: f64,
    read_pos_b: f64,
    pitch_ratio: f64,
    grain_size: usize,
    grain_pos: usize,
    sample_rate: f64,
}

impl PitchShift {
    /// Create a new pitch shifter.
    ///
    /// # Arguments
    /// * `semitones` - Number of semitones to shift (positive = up, negative = down).
    /// * `sample_rate` - Sample rate in Hz.
    pub fn new(semitones: f64, sample_rate: f64) -> Self {
        let pitch_ratio = 2.0_f64.powf(semitones / 12.0);
        let grain_size = (0.02 * sample_rate) as usize; // 20ms grains
        let buf_size = grain_size * 4;

        Self {
            buffers: std::array::from_fn(|_| vec![0.0; buf_size]),
            write_pos: 0,
            read_pos_a: 0.0,
            read_pos_b: grain_size as f64 / 2.0,
            pitch_ratio,
            grain_size,
            grain_pos: 0,
            sample_rate,
        }
    }

    fn read_interpolated(&self, ch: usize, pos: f64) -> f32 {
        let buffer = &self.buffers[ch];
        let buf_len = buffer.len();
        let idx = pos.rem_euclid(buf_len as f64);
        let i0 = idx as usize % buf_len;
        let i1 = (i0 + 1) % buf_len;
        let frac = idx - idx.floor();
        buffer[i0] * (1.0 - frac) as f32 + buffer[i1] * frac as f32
    }

    fn crossfade_gain(pos: usize, grain_size: usize) -> f32 {
        // Hann window for smooth crossfade
        let phase = pos as f64 / grain_size as f64;
        (PI * phase).sin() as f32
    }
}

impl Processor for PitchShift {
    downcastable!();

    fn copy_state_from(&mut self, other: &dyn Processor) -> bool {
        let Some(other) = state_source::<Self>(other) else { return false };
        if !buffers_fit(&self.buffers, &other.buffers) || self.grain_size != other.grain_size {
            return false;
        }
        copy_buffers(&mut self.buffers, &other.buffers);
        self.write_pos = other.write_pos;
        self.read_pos_a = other.read_pos_a;
        self.read_pos_b = other.read_pos_b;
        self.grain_pos = other.grain_pos;
        true
    }

    fn process(&mut self, ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        self.sample_rate = ctx.sample_rate;
        let buf_len = self.buffers[0].len();

        process_stereo_frames(ctx, inputs, output, |left, right| {
            self.buffers[0][self.write_pos] = left;
            self.buffers[1][self.write_pos] = right;
            self.write_pos = (self.write_pos + 1) % buf_len;

            let gain_a = Self::crossfade_gain(self.grain_pos, self.grain_size);
            let gain_b = Self::crossfade_gain(
                (self.grain_pos + self.grain_size / 2) % self.grain_size,
                self.grain_size,
            );
            let wet: [f32; 2] = std::array::from_fn(|ch| {
                self.read_interpolated(ch, self.read_pos_a) * gain_a
                    + self.read_interpolated(ch, self.read_pos_b) * gain_b
            });

            self.read_pos_a += self.pitch_ratio;
            self.read_pos_b += self.pitch_ratio;
            if self.read_pos_a >= buf_len as f64 {
                self.read_pos_a -= buf_len as f64;
            }
            if self.read_pos_b >= buf_len as f64 {
                self.read_pos_b -= buf_len as f64;
            }

            self.grain_pos = (self.grain_pos + 1) % self.grain_size;
            (wet[0], wet[1])
        });
    }

    fn set_param(&mut self, name: &str, value: f32) {
        match name {
            "semitones" | "pitch" => {
                self.pitch_ratio = 2.0_f64.powf(value as f64 / 12.0);
            }
            _ => {}
        }
    }

    fn reset(&mut self) {
        for buffer in &mut self.buffers {
            buffer.fill(0.0);
        }
        self.write_pos = 0;
        self.read_pos_a = 0.0;
        self.read_pos_b = self.grain_size as f64 / 2.0;
        self.grain_pos = 0;
    }

    fn debug_name(&self) -> &'static str {
        "PitchShift"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        let semitones = 12.0 * self.pitch_ratio.log2();
        Some(Box::new(PitchShift::new(semitones, self.sample_rate)))
    }
}

/// Linkwitz-Riley 4th-order lowpass filter.
///
/// Two cascaded Butterworth biquads at Q=0.707 for flat frequency summation
/// in crossover applications.
pub struct LrLpf {
    freq: f64,
    /// Two cascaded stages per channel.
    states: [[[f64; 2]; 2]; MAX_CHANNELS],
    coeffs: [f64; 5], // b0, b1, b2, a1, a2 (same for both stages)
    sample_rate: f64,
}

impl LrLpf {
    pub fn new(freq: f64) -> Self {
        let mut filter = Self {
            freq: freq.clamp(20.0, 20000.0),
            states: [[[0.0; 2]; 2]; MAX_CHANNELS],
            coeffs: [0.0; 5],
            sample_rate: 44100.0,
        };
        filter.update_coefficients();
        filter
    }

    fn update_coefficients(&mut self) {
        let omega = 2.0 * PI * cutoff_for_rate(self.freq, self.sample_rate) / self.sample_rate;
        let sin_omega = omega.sin();
        let cos_omega = omega.cos();
        let alpha = sin_omega / (2.0 * 0.707); // Butterworth Q

        let a0 = 1.0 + alpha;
        self.coeffs = [
            (1.0 - cos_omega) / 2.0 / a0,  // b0
            (1.0 - cos_omega) / a0,          // b1
            (1.0 - cos_omega) / 2.0 / a0,  // b2
            -2.0 * cos_omega / a0,           // a1
            (1.0 - alpha) / a0,              // a2
        ];
    }

    fn process_biquad(x: f64, state: &mut [f64; 2], c: &[f64; 5]) -> f64 {
        let y = c[0] * x + state[0];
        state[0] = flush_tiny(c[1] * x - c[3] * y + state[1]);
        state[1] = flush_tiny(c[2] * x - c[4] * y);
        y
    }
}

impl Processor for LrLpf {
    downcastable!();

    fn copy_state_from(&mut self, other: &dyn Processor) -> bool {
        let Some(other) = state_source::<Self>(other) else { return false };
        self.states = other.states;
        true
    }

    fn process(&mut self, ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        if self.sample_rate != ctx.sample_rate {
            self.sample_rate = ctx.sample_rate;
            self.update_coefficients();
        }

        process_per_channel(ctx, inputs, output, |ch, dry| {
            let mut x = dry as f64;
            let [first, second] = &mut self.states[ch];
            x = Self::process_biquad(x, first, &self.coeffs);
            x = Self::process_biquad(x, second, &self.coeffs);
            x as f32
        });
    }

    fn set_param(&mut self, name: &str, value: f32) {
        if matches!(name, "freq" | "frequency" | "cutoff") {
            self.freq = (value as f64).clamp(20.0, 20000.0);
            self.update_coefficients();
        }
    }

    fn reset(&mut self) {
        self.states = [[[0.0; 2]; 2]; MAX_CHANNELS];
    }

    fn debug_name(&self) -> &'static str {
        "LrLpf"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        Some(Box::new(LrLpf::new(self.freq)))
    }
}

/// Linkwitz-Riley 4th-order highpass filter.
pub struct LrHpf {
    freq: f64,
    /// Two cascaded stages per channel.
    states: [[[f64; 2]; 2]; MAX_CHANNELS],
    coeffs: [f64; 5],
    sample_rate: f64,
}

impl LrHpf {
    pub fn new(freq: f64) -> Self {
        let mut filter = Self {
            freq: freq.clamp(20.0, 20000.0),
            states: [[[0.0; 2]; 2]; MAX_CHANNELS],
            coeffs: [0.0; 5],
            sample_rate: 44100.0,
        };
        filter.update_coefficients();
        filter
    }

    fn update_coefficients(&mut self) {
        let omega = 2.0 * PI * cutoff_for_rate(self.freq, self.sample_rate) / self.sample_rate;
        let sin_omega = omega.sin();
        let cos_omega = omega.cos();
        let alpha = sin_omega / (2.0 * 0.707);

        let a0 = 1.0 + alpha;
        self.coeffs = [
            (1.0 + cos_omega) / 2.0 / a0,  // b0
            -(1.0 + cos_omega) / a0,         // b1
            (1.0 + cos_omega) / 2.0 / a0,  // b2
            -2.0 * cos_omega / a0,           // a1
            (1.0 - alpha) / a0,              // a2
        ];
    }

    fn process_biquad(x: f64, state: &mut [f64; 2], c: &[f64; 5]) -> f64 {
        let y = c[0] * x + state[0];
        state[0] = flush_tiny(c[1] * x - c[3] * y + state[1]);
        state[1] = flush_tiny(c[2] * x - c[4] * y);
        y
    }
}

impl Processor for LrHpf {
    downcastable!();

    fn copy_state_from(&mut self, other: &dyn Processor) -> bool {
        let Some(other) = state_source::<Self>(other) else { return false };
        self.states = other.states;
        true
    }

    fn process(&mut self, ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        if self.sample_rate != ctx.sample_rate {
            self.sample_rate = ctx.sample_rate;
            self.update_coefficients();
        }

        process_per_channel(ctx, inputs, output, |ch, dry| {
            let mut x = dry as f64;
            let [first, second] = &mut self.states[ch];
            x = Self::process_biquad(x, first, &self.coeffs);
            x = Self::process_biquad(x, second, &self.coeffs);
            x as f32
        });
    }

    fn set_param(&mut self, name: &str, value: f32) {
        if matches!(name, "freq" | "frequency" | "cutoff") {
            self.freq = (value as f64).clamp(20.0, 20000.0);
            self.update_coefficients();
        }
    }

    fn reset(&mut self) {
        self.states = [[[0.0; 2]; 2]; MAX_CHANNELS];
    }

    fn debug_name(&self) -> &'static str {
        "LrHpf"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        Some(Box::new(LrHpf::new(self.freq)))
    }
}

/// Mid-band extractor for multiband split.
///
/// Computes `mid = original - low - high` for perfect reconstruction.
/// Expects inputs: [original, low, high].
pub struct BandSplitMid;

impl Processor for BandSplitMid {
    fn input_kind(&self, _index: usize, _count: usize) -> crate::audio::graph::InputKind {
        crate::audio::graph::InputKind::Audio
    }

    fn process(&mut self, _ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        let original = inputs.first().copied().unwrap_or(&[]);
        let low = inputs.get(1).copied().unwrap_or(&[]);
        let high = inputs.get(2).copied().unwrap_or(&[]);

        for (i, sample) in output.iter_mut().enumerate() {
            let o = original.get(i).copied().unwrap_or(0.0);
            let l = low.get(i).copied().unwrap_or(0.0);
            let h = high.get(i).copied().unwrap_or(0.0);
            *sample = o - l - h;
        }
    }

    fn set_param(&mut self, _name: &str, _value: f32) {}
    fn reset(&mut self) {}

    fn debug_name(&self) -> &'static str {
        "BandSplitMid"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        Some(Box::new(BandSplitMid))
    }
}

/// Summing node for multiband merge.
///
/// Sums all input signals sample-by-sample.
pub struct BandMerge;

impl Processor for BandMerge {
    fn input_kind(&self, _index: usize, _count: usize) -> crate::audio::graph::InputKind {
        crate::audio::graph::InputKind::Audio
    }

    fn process(&mut self, _ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        for (i, sample) in output.iter_mut().enumerate() {
            let mut sum = 0.0f32;
            for input in inputs {
                sum += input.get(i).copied().unwrap_or(0.0);
            }
            *sample = sum;
        }
    }

    fn set_param(&mut self, _name: &str, _value: f32) {}
    fn reset(&mut self) {}

    fn debug_name(&self) -> &'static str {
        "BandMerge"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        Some(Box::new(BandMerge))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::BufferPool;

    fn make_ctx(sample_rate: f64, block_size: usize) -> ProcessContext<'static> {
        let buffers = Box::leak(Box::new(BufferPool::new(block_size, 4)));
        ProcessContext {
            sample_rate,
            block_size,
            channels: 1,
            buffers,
            time_samples: 0,
            tempo: 120.0,
            time_sig: (4, 4),
            tempo_map: &[],
            mod_sources: None,
        }
    }

    fn assert_buffers_close(a: &[f32], b: &[f32], eps: f32) {
        assert_eq!(a.len(), b.len(), "buffer length mismatch");
        for (idx, (&x, &y)) in a.iter().zip(b.iter()).enumerate() {
            assert!(
                (x - y).abs() <= eps,
                "buffers differ at sample {}: {} vs {} (eps={})",
                idx,
                x,
                y,
                eps
            );
        }
    }

    #[test]
    fn test_delay_passthrough() {
        let ctx = make_ctx(44100.0, 256);
        let mut delay = Delay::new(0.0, 0.0, 0.0); // No delay, no mix
        let input = vec![1.0f32; 256];
        let mut output = vec![0.0f32; 256];

        delay.process(&ctx, &[&input], &mut output);

        // With 0 mix, output should equal input
        assert!((output[0] - 1.0).abs() < 0.01);
    }

    #[test]
    fn test_delay_zero_time_clamps_to_one_sample() {
        let ctx = make_ctx(44100.0, 8);
        let mut delay = Delay::new(0.0, 0.0, 1.0); // Fully wet
        let input = vec![1.0f32, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
        let mut output = vec![0.0f32; 8];

        delay.process(&ctx, &[&input], &mut output);

        // With minimum one-sample delay: first sample is empty, second carries the impulse.
        assert!(output[0].abs() < 1e-6, "expected silent first sample, got {}", output[0]);
        assert!(
            (output[1] - 1.0).abs() < 1e-6,
            "expected delayed impulse at sample 1, got {}",
            output[1]
        );
    }

    #[test]
    fn test_delay_time_param_clamps_to_minimum_one_sample() {
        let mut delay = Delay::new(0.25, 0.0, 0.5);
        delay.set_param("time", -1.0);
        assert_eq!(delay.delay_samples, 1);
    }

    #[test]
    fn test_delay_resizes_for_sample_rate_change() {
        let mut delay = Delay::new(1.0, 0.2, 0.5);
        assert_eq!(delay.lines[0].len(), 88200);

        // Trigger sample-rate update path.
        let ctx_48k = make_ctx(48000.0, 256);
        let input = vec![0.0f32; 256];
        let mut output = vec![0.0f32; 256];
        delay.process(&ctx_48k, &[&input], &mut output);

        assert_eq!(delay.lines[0].len(), 96000);
        assert_eq!(delay.delay_samples, 48000);
    }

    #[test]
    fn test_chorus_depth_is_milliseconds_in_chorus_territory() {
        // depth=6ms, the middle voice at the top of its sweep → 20ms centre +
        // 3ms = 23ms of delay. Guards against the depth-in-samples regression
        // that made the whole effect sub-millisecond (and inaudible).
        let mut chorus = Chorus::new(1.5, 6.0, 0.5);
        chorus.sample_rate = 44100.0;
        let ms = chorus.modulated_delay_samples(1, 1.0) * 1000.0 / chorus.sample_rate;
        assert!(
            (ms - 23.0).abs() < 1e-9,
            "expected 23ms of modulated delay, got {ms}ms"
        );
    }

    #[test]
    fn test_chorus_buffer_resizes_for_sample_rate() {
        let mut chorus = Chorus::new(1.5, 6.0, 0.5);
        let len_44k = chorus.lines[0].len();
        let ctx_96k = make_ctx(96000.0, 256);
        let input = vec![0.0f32; 256];
        let mut output = vec![0.0f32; 256];
        chorus.process(&ctx_96k, &[&input], &mut output);
        assert!(
            chorus.lines[0].len() > len_44k,
            "the delay line must grow to hold 43ms at 96kHz ({} -> {})",
            len_44k,
            chorus.lines[0].len()
        );
    }

    #[test]
    fn test_chorus_delay_time_scales_with_sample_rate() {
        let mut chorus = Chorus::new(0.8, 20.0, 0.5);

        chorus.sample_rate = 44100.0;
        let delay_44k = chorus.modulated_delay_samples(2, 1.0);
        let ms_44k = delay_44k * 1000.0 / chorus.sample_rate;

        chorus.sample_rate = 96000.0;
        let delay_96k = chorus.modulated_delay_samples(2, 1.0);
        let ms_96k = delay_96k * 1000.0 / chorus.sample_rate;

        assert!(
            (ms_44k - ms_96k).abs() < 1e-9,
            "chorus delay should be sample-rate invariant: 44.1k={}ms 96k={}ms",
            ms_44k,
            ms_96k
        );
    }

    #[test]
    fn test_flanger_delay_time_scales_with_sample_rate() {
        let mut flanger = Flanger::new(0.5, 1.0, 0.2);

        flanger.sample_rate = 44100.0;
        let delay_44k = flanger.modulated_delay_samples(1.0);
        let ms_44k = delay_44k * 1000.0 / flanger.sample_rate;

        flanger.sample_rate = 96000.0;
        let delay_96k = flanger.modulated_delay_samples(1.0);
        let ms_96k = delay_96k * 1000.0 / flanger.sample_rate;

        assert!(
            (ms_44k - ms_96k).abs() < 1e-9,
            "flanger delay should be sample-rate invariant: 44.1k={}ms 96k={}ms",
            ms_44k,
            ms_96k
        );
    }

    #[test]
    fn test_doubler_delay_time_scales_with_sample_rate() {
        let mut doubler = Doubler::new(0.024, 0.004, 0.35, 0.5);

        doubler.sample_rate = 44100.0;
        let (d1_44k, d2_44k) = doubler.tap_delays_samples(0.75);
        let avg_ms_44k = ((d1_44k + d2_44k) * 0.5) * 1000.0 / doubler.sample_rate;

        doubler.sample_rate = 96000.0;
        let (d1_96k, d2_96k) = doubler.tap_delays_samples(0.75);
        let avg_ms_96k = ((d1_96k + d2_96k) * 0.5) * 1000.0 / doubler.sample_rate;

        assert!(
            (avg_ms_44k - avg_ms_96k).abs() < 1e-9,
            "doubler delay should be sample-rate invariant: 44.1k={}ms 96k={}ms",
            avg_ms_44k,
            avg_ms_96k
        );
    }

    #[test]
    fn test_tremolo_mix_zero_passthrough() {
        let ctx = make_ctx(44100.0, 64);
        let input: Vec<f32> = (0..64).map(|i| (i as f32 / 64.0) * 0.8 - 0.4).collect();

        let mut tremolo = Tremolo::new(5.0, 0.8, 0.0);
        let mut output = vec![0.0f32; 64];
        tremolo.process(&ctx, &[&input], &mut output);

        assert_buffers_close(&input, &output, 1e-7);
    }

    #[test]
    fn test_tremolo_depth_zero_passthrough() {
        let ctx = make_ctx(44100.0, 64);
        let input: Vec<f32> = (0..64).map(|i| (i as f32 / 64.0) * 0.8 - 0.4).collect();

        let mut tremolo = Tremolo::new(8.0, 0.0, 1.0);
        let mut output = vec![0.0f32; 64];
        tremolo.process(&ctx, &[&input], &mut output);

        assert_buffers_close(&input, &output, 1e-7);
    }

    #[test]
    fn test_tremolo_clone_preserves_params() {
        let ctx = make_ctx(44100.0, 128);
        let input = vec![0.6f32; 128];

        let mut tremolo = Tremolo::new(6.4, 0.72, 0.55);
        let mut cloned = tremolo.clone_processor().expect("tremolo should clone");

        let mut out_a = vec![0.0f32; 128];
        let mut out_b = vec![0.0f32; 128];
        tremolo.process(&ctx, &[&input], &mut out_a);
        cloned.process(&ctx, &[&input], &mut out_b);
        assert_buffers_close(&out_a, &out_b, 1e-6);
    }

    #[test]
    fn test_tremolo_square_shape_creates_hard_chop() {
        let ctx = make_ctx(8.0, 8);
        let input = vec![1.0f32; 8];

        let mut tremolo = Tremolo::new(1.0, 1.0, 1.0).with_shape(TremoloShape::Square);
        let mut output = vec![0.0f32; 8];
        tremolo.process(&ctx, &[&input], &mut output);

        let min = output.iter().copied().fold(f32::INFINITY, f32::min);
        let max = output.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        assert!(min < 0.01, "square tremolo should mute half-cycle: min={}", min);
        assert!(max > 0.99, "square tremolo should pass half-cycle: max={}", max);
    }

    #[test]
    fn test_vibrato_delay_time_scales_with_sample_rate() {
        let mut vibrato = Vibrato::new(5.0, 0.003, 1.0);

        vibrato.sample_rate = 44100.0;
        let delay_44k = vibrato.modulated_delay_samples(1.0);
        let ms_44k = delay_44k * 1000.0 / vibrato.sample_rate;

        vibrato.sample_rate = 96000.0;
        let delay_96k = vibrato.modulated_delay_samples(1.0);
        let ms_96k = delay_96k * 1000.0 / vibrato.sample_rate;

        assert!(
            (ms_44k - ms_96k).abs() < 1e-9,
            "vibrato delay should be sample-rate invariant: 44.1k={}ms 96k={}ms",
            ms_44k,
            ms_96k
        );
    }

    #[test]
    fn test_vibrato_mix_zero_passthrough() {
        let ctx = make_ctx(44100.0, 64);
        let input: Vec<f32> = (0..64).map(|i| (i as f32 / 64.0) * 0.8 - 0.4).collect();

        let mut vibrato = Vibrato::new(5.5, 0.003, 0.0);
        let mut output = vec![0.0f32; 64];
        vibrato.process(&ctx, &[&input], &mut output);

        assert_buffers_close(&input, &output, 1e-7);
    }

    #[test]
    fn test_vibrato_clone_preserves_params() {
        let ctx = make_ctx(44100.0, 128);
        let input = vec![0.6f32; 128];

        let mut vibrato = Vibrato::new(4.8, 0.0034, 0.73);
        let mut cloned = vibrato.clone_processor().expect("vibrato should clone");

        let mut out_a = vec![0.0f32; 128];
        let mut out_b = vec![0.0f32; 128];
        vibrato.process(&ctx, &[&input], &mut out_a);
        cloned.process(&ctx, &[&input], &mut out_b);
        assert_buffers_close(&out_a, &out_b, 1e-6);
    }

    #[test]
    fn test_doubler_mix_zero_passthrough() {
        let ctx = make_ctx(44100.0, 64);
        let input: Vec<f32> = (0..64).map(|i| (i as f32 / 64.0) * 0.8 - 0.4).collect();

        let mut doubler = Doubler::new(0.024, 0.004, 0.35, 0.0);
        let mut output = vec![0.0f32; 64];
        doubler.process(&ctx, &[&input], &mut output);

        assert_buffers_close(&input, &output, 1e-7);
    }

    #[test]
    fn test_doubler_clone_preserves_params() {
        let ctx = make_ctx(44100.0, 128);
        let input = vec![0.5f32; 128];

        let mut doubler = Doubler::new(0.022, 0.003, 0.41, 0.57);
        let mut cloned = doubler.clone_processor().expect("doubler should clone");

        let mut out_a = vec![0.0f32; 128];
        let mut out_b = vec![0.0f32; 128];
        doubler.process(&ctx, &[&input], &mut out_a);
        cloned.process(&ctx, &[&input], &mut out_b);
        assert_buffers_close(&out_a, &out_b, 1e-6);
    }

    #[test]
    fn test_gate_mix_zero_passthrough() {
        let ctx = make_ctx(44100.0, 64);
        let input: Vec<f32> = (0..64).map(|i| (i as f32 / 64.0) * 0.8 - 0.4).collect();

        let mut gate = Gate::new(-36.0, 0.004, 0.08, 0.0, 0.0);
        let mut output = vec![0.0f32; 64];
        gate.process(&ctx, &[&input], &mut output);

        assert_buffers_close(&input, &output, 1e-7);
    }

    #[test]
    fn test_gate_attenuates_below_threshold_with_zero_range() {
        let ctx = make_ctx(44100.0, 128);
        let input = vec![0.03f32; 128];

        let mut gate = Gate::new(-18.0, 0.003, 0.08, 0.0, 1.0);
        let mut output = vec![0.0f32; 128];
        gate.process(&ctx, &[&input], &mut output);

        let peak = output.iter().map(|x| x.abs()).fold(0.0_f32, f32::max);
        assert!(
            peak < 1e-6,
            "gate should mute below-threshold signal when range=0, peak={}",
            peak
        );
    }

    #[test]
    fn test_gate_clone_preserves_params() {
        let ctx = make_ctx(44100.0, 128);
        let input: Vec<f32> = (0..128)
            .map(|i| if i % 2 == 0 { 0.7 } else { 0.04 })
            .collect();

        let mut gate = Gate::new(-30.0, 0.002, 0.12, 0.08, 0.74);
        let mut cloned = gate.clone_processor().expect("gate should clone");

        let mut out_a = vec![0.0f32; 128];
        let mut out_b = vec![0.0f32; 128];
        gate.process(&ctx, &[&input], &mut out_a);
        cloned.process(&ctx, &[&input], &mut out_b);
        assert_buffers_close(&out_a, &out_b, 1e-6);
    }

    #[test]
    fn test_drive_soft_clip() {
        let ctx = make_ctx(44100.0, 256);
        let mut drive = Drive::new(5.0);
        let input = vec![1.0f32; 256];
        let mut output = vec![0.0f32; 256];

        drive.process(&ctx, &[&input], &mut output);

        // Output should be clipped below input * gain
        assert!(output[0] < 6.0);
        assert!(output[0] > 0.9);
    }

    #[test]
    fn test_drive_clone_preserves_mix() {
        let ctx = make_ctx(44100.0, 64);
        let input = vec![0.6f32; 64];

        let mut drive = Drive::new(2.5);
        drive.set_param("mix", 0.25);
        let mut cloned = drive.clone_processor().expect("drive should clone");

        let mut out_a = vec![0.0f32; 64];
        let mut out_b = vec![0.0f32; 64];
        drive.process(&ctx, &[&input], &mut out_a);
        cloned.process(&ctx, &[&input], &mut out_b);
        assert_buffers_close(&out_a, &out_b, 1e-6);
    }

    #[test]
    fn test_saturate_clone_preserves_mix() {
        let ctx = make_ctx(44100.0, 64);
        let input = vec![0.6f32; 64];

        let mut sat = Saturate::new(0.7).with_mode(SaturateMode::Tube);
        sat.set_param("mix", 0.35);
        let mut cloned = sat.clone_processor().expect("saturate should clone");

        let mut out_a = vec![0.0f32; 64];
        let mut out_b = vec![0.0f32; 64];
        sat.process(&ctx, &[&input], &mut out_a);
        cloned.process(&ctx, &[&input], &mut out_b);
        assert_buffers_close(&out_a, &out_b, 1e-6);
    }

    #[test]
    fn test_exciter_zero_amount_is_transparent() {
        let ctx = make_ctx(44100.0, 64);
        let input: Vec<f32> = (0..64).map(|i| (i as f32 / 64.0) * 0.8 - 0.4).collect();

        let mut exciter = Exciter::new(0.0, 4500.0, 1.0);
        let mut output = vec![0.0f32; 64];
        exciter.process(&ctx, &[&input], &mut output);

        assert_buffers_close(&input, &output, 1e-7);
    }

    #[test]
    fn test_exciter_increases_high_band_energy() {
        let sample_rate = 44100.0;
        let block = 1024;
        let ctx = make_ctx(sample_rate, block);
        let input: Vec<f32> = (0..block)
            .map(|i| {
                let t = i as f64 / sample_rate;
                (2.0 * PI * 4000.0 * t).sin() as f32 * 0.45
            })
            .collect();

        let mut dry_exciter = Exciter::new(0.0, 3500.0, 1.0);
        let mut wet_exciter = Exciter::new(1.0, 3500.0, 1.0);
        let mut dry_out = vec![0.0f32; block];
        let mut wet_out = vec![0.0f32; block];
        dry_exciter.process(&ctx, &[&input], &mut dry_out);
        wet_exciter.process(&ctx, &[&input], &mut wet_out);

        let rms = |buf: &[f32]| -> f32 {
            (buf.iter().map(|x| x * x).sum::<f32>() / buf.len() as f32).sqrt()
        };
        assert!(
            rms(&wet_out) > rms(&dry_out) * 1.01,
            "exciter should increase high-band energy"
        );
    }

    #[test]
    fn test_exciter_clone_preserves_params() {
        let ctx = make_ctx(44100.0, 64);
        let input = vec![0.25f32; 64];

        let mut exciter = Exciter::new(0.72, 5200.0, 0.41).with_color(0.83);
        let mut cloned = exciter.clone_processor().expect("exciter should clone");

        let mut out_a = vec![0.0f32; 64];
        let mut out_b = vec![0.0f32; 64];
        exciter.process(&ctx, &[&input], &mut out_a);
        cloned.process(&ctx, &[&input], &mut out_b);
        assert_buffers_close(&out_a, &out_b, 1e-6);
    }

    #[test]
    fn test_exciter_color_changes_output() {
        let sample_rate = 44100.0;
        let block = 1024;
        let ctx = make_ctx(sample_rate, block);
        let input: Vec<f32> = (0..block)
            .map(|i| {
                let t = i as f64 / sample_rate;
                ((2.0 * PI * 2500.0 * t).sin() * 0.35 + (2.0 * PI * 5200.0 * t).sin() * 0.2)
                    as f32
            })
            .collect();

        let mut neutral = Exciter::new(0.85, 3200.0, 1.0).with_color(0.0);
        let mut bright = Exciter::new(0.85, 3200.0, 1.0).with_color(1.0);
        let mut out_neutral = vec![0.0f32; block];
        let mut out_bright = vec![0.0f32; block];
        neutral.process(&ctx, &[&input], &mut out_neutral);
        bright.process(&ctx, &[&input], &mut out_bright);

        let mean_abs_delta = out_neutral
            .iter()
            .zip(out_bright.iter())
            .map(|(a, b)| (a - b).abs())
            .sum::<f32>()
            / block as f32;
        assert!(
            mean_abs_delta > 1e-4,
            "exciter color should produce measurably different output"
        );
    }

    #[test]
    fn test_deesser_mix_zero_passthrough() {
        let ctx = make_ctx(44100.0, 64);
        let input: Vec<f32> = (0..64).map(|i| (i as f32 / 64.0) * 0.8 - 0.4).collect();

        let mut deess = DeEsser::new(6500.0, -28.0, 6.0, 0.002, 0.08, 0.0);
        let mut output = vec![0.0f32; 64];
        deess.process(&ctx, &[&input], &mut output);

        assert_buffers_close(&input, &output, 1e-7);
    }

    #[test]
    fn test_deesser_reduces_high_band_energy() {
        let sample_rate = 44100.0;
        let block = 2048;
        let ctx = make_ctx(sample_rate, block);

        let input: Vec<f32> = (0..block)
            .map(|i| {
                let t = i as f64 / sample_rate;
                (2.0 * PI * 7000.0 * t).sin() as f32 * 0.85
            })
            .collect();

        let mut deess = DeEsser::new(6000.0, -30.0, 8.0, 0.001, 0.05, 1.0);
        let mut output = vec![0.0f32; block];
        deess.process(&ctx, &[&input], &mut output);

        let rms = |buf: &[f32]| -> f32 {
            (buf.iter().map(|x| x * x).sum::<f32>() / buf.len() as f32).sqrt()
        };
        assert!(
            rms(&output) < rms(&input) * 0.90,
            "de-esser should attenuate strong high-band content"
        );
    }

    #[test]
    fn test_deesser_clone_preserves_params() {
        let ctx = make_ctx(44100.0, 64);
        let input = vec![0.7f32; 64];

        let mut deess = DeEsser::new(6800.0, -26.0, 4.5, 0.003, 0.09, 0.77);
        let mut cloned = deess.clone_processor().expect("deesser should clone");

        let mut out_a = vec![0.0f32; 64];
        let mut out_b = vec![0.0f32; 64];
        deess.process(&ctx, &[&input], &mut out_a);
        cloned.process(&ctx, &[&input], &mut out_b);
        assert_buffers_close(&out_a, &out_b, 1e-6);
    }

    #[test]
    fn test_transient_mix_zero_passthrough() {
        let ctx = make_ctx(44100.0, 64);
        let input: Vec<f32> = (0..64).map(|i| (i as f32 / 64.0) * 0.8 - 0.4).collect();

        let mut transient = Transient::new(1.0, -0.5, 0.0);
        let mut output = vec![0.0f32; 64];
        transient.process(&ctx, &[&input], &mut output);

        assert_buffers_close(&input, &output, 1e-7);
    }

    #[test]
    fn test_transient_attack_increases_onset() {
        let ctx = make_ctx(44100.0, 128);
        let mut input = vec![0.0f32; 128];
        input[0] = 1.0;
        for sample in input.iter_mut().take(80).skip(1) {
            *sample = 0.25;
        }

        let mut neutral = Transient::new(0.0, 0.0, 1.0);
        let mut boosted = Transient::new(1.6, -0.2, 1.0);
        let mut out_neutral = vec![0.0f32; 128];
        let mut out_boosted = vec![0.0f32; 128];

        neutral.process(&ctx, &[&input], &mut out_neutral);
        boosted.process(&ctx, &[&input], &mut out_boosted);

        let mean_abs_diff: f32 = out_neutral
            .iter()
            .zip(out_boosted.iter())
            .map(|(a, b)| (a - b).abs())
            .sum::<f32>() / out_neutral.len() as f32;

        let peak_neutral = out_neutral.iter().fold(0.0_f32, |acc, &x| acc.max(x.abs()));
        let peak_boosted = out_boosted.iter().fold(0.0_f32, |acc, &x| acc.max(x.abs()));

        assert!(
            mean_abs_diff > 1e-4,
            "transient shaper should modify burst signal"
        );
        assert!(
            peak_boosted >= peak_neutral,
            "attack emphasis should not reduce peak transient level"
        );
    }

    #[test]
    fn test_transient_clone_preserves_params() {
        let ctx = make_ctx(44100.0, 64);
        let input = vec![0.7f32; 64];

        let mut transient = Transient::new(0.8, -0.4, 0.66);
        let mut cloned = transient.clone_processor().expect("transient should clone");

        let mut out_a = vec![0.0f32; 64];
        let mut out_b = vec![0.0f32; 64];
        transient.process(&ctx, &[&input], &mut out_a);
        cloned.process(&ctx, &[&input], &mut out_b);
        assert_buffers_close(&out_a, &out_b, 1e-6);
    }

    #[test]
    fn test_bitcrush_mix_zero_passthrough() {
        let ctx = make_ctx(44100.0, 64);
        let input: Vec<f32> = (0..64).map(|i| i as f32 / 64.0).collect();

        let mut bitcrush = Bitcrush::new(4.0, 8.0);
        bitcrush.set_param("mix", 0.0);

        let mut output = vec![0.0f32; 64];
        bitcrush.process(&ctx, &[&input], &mut output);
        assert_buffers_close(&input, &output, 1e-7);
    }

    #[test]
    fn test_bitcrush_rate_param_accepts_normalized_values() {
        let mut bitcrush = Bitcrush::new(16.0, 1.0);
        bitcrush.set_param("rate", 0.5);
        assert!(
            (bitcrush.rate_reduction - 2.0).abs() < 1e-9,
            "rate=0.5 should map to a 2-sample hold period, got {}",
            bitcrush.rate_reduction
        );
    }

    #[test]
    fn test_bitcrush_clone_preserves_mix() {
        let ctx = make_ctx(44100.0, 64);
        let input = vec![0.6f32; 64];

        let mut bitcrush = Bitcrush::new(6.0, 8.0);
        bitcrush.set_param("mix", 0.35);
        let mut cloned = bitcrush.clone_processor().expect("bitcrush should clone");

        let mut out_a = vec![0.0f32; 64];
        let mut out_b = vec![0.0f32; 64];
        bitcrush.process(&ctx, &[&input], &mut out_a);
        cloned.process(&ctx, &[&input], &mut out_b);
        assert_buffers_close(&out_a, &out_b, 1e-6);
    }

    #[test]
    fn test_flanger_clone_preserves_mix() {
        let ctx = make_ctx(44100.0, 64);
        let input = vec![0.4f32; 64];

        let mut flanger = Flanger::new(0.8, 0.6, 0.2);
        flanger.set_param("mix", 0.12);
        let mut cloned = flanger.clone_processor().expect("flanger should clone");

        let mut out_a = vec![0.0f32; 64];
        let mut out_b = vec![0.0f32; 64];
        flanger.process(&ctx, &[&input], &mut out_a);
        cloned.process(&ctx, &[&input], &mut out_b);
        assert_buffers_close(&out_a, &out_b, 1e-6);
    }

    #[test]
    fn test_phaser_clone_preserves_feedback_and_mix() {
        let ctx = make_ctx(44100.0, 64);
        let input = vec![0.4f32; 64];

        let mut phaser = Phaser::new(0.7, 0.5, 6);
        phaser.set_param("feedback", 0.77);
        phaser.set_param("mix", 0.21);
        let mut cloned = phaser.clone_processor().expect("phaser should clone");

        let mut out_a = vec![0.0f32; 64];
        let mut out_b = vec![0.0f32; 64];
        phaser.process(&ctx, &[&input], &mut out_a);
        cloned.process(&ctx, &[&input], &mut out_b);
        assert_buffers_close(&out_a, &out_b, 1e-6);
    }

    #[test]
    fn test_compressor_clone_preserves_makeup_gain() {
        let ctx = make_ctx(44100.0, 256);
        let input = vec![0.5f32; 256];

        let mut comp = Compressor::new(-20.0, 3.0, 0.01, 0.1);
        comp.set_param("makeup", 6.0);
        let mut cloned = comp.clone_processor().expect("compressor should clone");

        let mut out_a = vec![0.0f32; 256];
        let mut out_b = vec![0.0f32; 256];
        comp.process(&ctx, &[&input], &mut out_a);
        cloned.process(&ctx, &[&input], &mut out_b);
        assert_buffers_close(&out_a, &out_b, 1e-6);
    }

    #[test]
    fn test_compressor_reduction() {
        let ctx = make_ctx(44100.0, 4410);
        let mut comp = Compressor::new(-20.0, 4.0, 0.01, 0.1);
        let input = vec![1.0f32; 4410]; // Well above -20dB threshold
        let mut output = vec![0.0f32; 4410];

        comp.process(&ctx, &[&input], &mut output);

        // Should compress the signal
        assert!(output[4409] < 1.0);
    }

    #[test]
    fn test_reverb_diffusion_parameter_changes_tail() {
        let ctx = make_ctx(44100.0, 2048);
        let mut low_diff = Reverb::new(0.8, 0.3, 1.0);
        let mut high_diff = Reverb::new(0.8, 0.3, 1.0);
        low_diff.set_param("diffusion", 0.1);
        high_diff.set_param("diffusion", 0.9);

        let mut impulse = vec![0.0f32; 2048];
        impulse[0] = 1.0;

        let mut low_out = vec![0.0f32; 2048];
        let mut high_out = vec![0.0f32; 2048];

        // Process a few blocks to expose the reverb tail behavior.
        for _ in 0..4 {
            low_diff.process(&ctx, &[&impulse], &mut low_out);
            high_diff.process(&ctx, &[&impulse], &mut high_out);
        }

        let diff: f32 = low_out
            .iter()
            .zip(high_out.iter())
            .map(|(a, b)| (a - b).abs())
            .sum();
        assert!(diff > 0.01, "diffusion should alter reverb tail shape, diff={}", diff);
        assert!(high_out.iter().all(|s| s.is_finite()), "reverb output should stay finite");
    }

    #[test]
    fn test_reverb_damping_reduces_tail_high_frequency_content() {
        let ctx = make_ctx(44100.0, 2048);
        let mut low_damp = Reverb::new(1.0, 0.1, 1.0);
        let mut high_damp = Reverb::new(1.0, 0.9, 1.0);

        let mut impulse = vec![0.0f32; 2048];
        impulse[0] = 1.0;

        let mut low_out = vec![0.0f32; 2048];
        let mut high_out = vec![0.0f32; 2048];

        // Render enough blocks to evaluate the reverb tail.
        for _ in 0..6 {
            low_damp.process(&ctx, &[&impulse], &mut low_out);
            high_damp.process(&ctx, &[&impulse], &mut high_out);
        }

        let hf_energy = |buf: &[f32]| -> f32 {
            buf.windows(2)
                .map(|w| (w[1] - w[0]).abs())
                .sum::<f32>()
        };

        let low_hf = hf_energy(&low_out);
        let high_hf = hf_energy(&high_out);
        assert!(
            high_hf < low_hf * 0.95,
            "higher damping should darken tail (less HF): low={} high={}",
            low_hf,
            high_hf
        );
    }

    /// A reverb that takes over the state of a playing reverb plays its tail
    /// on, sample for sample. A delay's state does not fit a reverb.
    #[test]
    fn a_reverb_that_takes_over_a_playing_reverb_plays_on_as_it_does() {
        let mut ctx = make_ctx(48000.0, 256);
        ctx.channels = 2;
        let mut old = Reverb::new(0.8, 0.4, 0.6);
        old.prepare(48000.0, 256);
        let mut seed = 1u32;
        let mut out = vec![0.0f32; 512];
        for _ in 0..40 {
            let noise: Vec<f32> = (0..512)
                .map(|_| {
                    seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                    (seed >> 9) as f32 / (1u32 << 23) as f32 - 0.5
                })
                .collect();
            old.process(&ctx, &[&noise], &mut out);
        }

        let mut new = Reverb::new(0.8, 0.4, 0.6);
        new.prepare(48000.0, 256);
        assert!(new.copy_state_from(&old), "a reverb takes over the state of a reverb");
        let silence = vec![0.0f32; 512];
        let mut other = vec![0.0f32; 512];
        for _ in 0..40 {
            old.process(&ctx, &[&silence], &mut out);
            new.process(&ctx, &[&silence], &mut other);
            assert_eq!(out, other, "the new reverb plays the tail of the old one");
        }
        assert!(out.iter().any(|x| x.abs() > 1e-4), "the tail still sounds");

        let delay = Delay::new(0.3, 0.5, 0.5);
        assert!(!new.copy_state_from(&delay), "a reverb does not take over a delay's state");
    }

    #[test]
    fn test_reverb_size_change_keeps_the_delay_lines_and_lengthens_the_decay() {
        let mut reverb = Reverb::new(0.3, 0.2, 0.4);
        let lengths: Vec<usize> = reverb.lines.iter().map(Vec::len).collect();
        let short = Reverb::t60_for_size(0.3);
        reverb.set_param("size", 1.8);
        let after: Vec<usize> = reverb.lines.iter().map(Vec::len).collect();
        assert_eq!(lengths, after, "a size change must not rebuild the delay lines");
        assert!(Reverb::t60_for_size(1.8) > short, "a larger size must decay more slowly");
    }

    #[test]
    fn test_reverb_sample_rate_change_rebuilds_delay_lines() {
        let mut reverb = Reverb::new(1.0, 0.2, 0.4);
        let old_delay = reverb.line_delay[0];
        let old_predelay = reverb.predelay_now;

        let ctx = make_ctx(48000.0, 256);
        let input = vec![0.0f32; 256];
        let mut output = vec![0.0f32; 256];
        reverb.process(&ctx, &[&input], &mut output);

        let new_delay = reverb.line_delay[0];
        let new_predelay = reverb.predelay_now;
        assert_ne!(new_delay, old_delay, "delay length should update with sample rate");
        assert_ne!(
            new_predelay, old_predelay,
            "predelay length should update with sample rate"
        );
    }

    #[test]
    fn test_reverb_line_lengths_are_mutually_prime_at_common_rates() {
        for sr in [44100.0, 48000.0, 96000.0] {
            let lengths = Reverb::line_lengths(sr);
            for (i, &a) in lengths.iter().enumerate() {
                for &b in &lengths[i + 1..] {
                    let (mut x, mut y) = (a, b);
                    while y != 0 {
                        (x, y) = (y, x % y);
                    }
                    assert_eq!(x, 1, "{a} and {b} share a factor at {sr} Hz");
                }
            }
        }
    }

    #[test]
    fn test_reverb_diffusion_raises_the_allpass_gains() {
        let low = Reverb::diffuser_gains(0.0);
        let high = Reverb::diffuser_gains(1.0);
        assert!(high[0] > low[0] && high[1] > low[1], "low={low:?} high={high:?}");
        assert!(high[0] < 1.0 && high[1] < 1.0, "allpass gains must stay below 1");
    }

    #[test]
    fn test_reverb_predelay_increases_with_room_size() {
        let mut reverb = Reverb::new(0.2, 0.3, 0.4);
        let small_room_predelay = reverb.predelay_time;
        reverb.set_param("size", 2.0);
        let large_room_predelay = reverb.predelay_time;
        assert!(
            large_room_predelay > small_room_predelay,
            "larger room should increase predelay: small={} large={}",
            small_room_predelay,
            large_room_predelay
        );
    }

    #[test]
    fn test_reverb_predelay_param_sets_the_predelay() {
        let mut reverb = Reverb::new(0.8, 0.3, 0.4);
        reverb.set_param("predelay", 0.06);
        assert!((reverb.predelay_time - 0.06).abs() < 1e-6);
        reverb.set_param("predelay_ms", 30.0);
        assert!((reverb.predelay_time - 0.03).abs() < 1e-6);
    }

    #[test]
    fn test_reverb_manual_predelay_persists_across_size_change() {
        let mut reverb = Reverb::new(0.8, 0.3, 0.4);
        reverb.set_param("predelay", 0.05);
        reverb.set_param("size", 1.8);
        assert!(
            (reverb.predelay_time - 0.05).abs() < 1e-6,
            "manual predelay should remain stable after room-size changes"
        );
    }

    #[test]
    fn test_wavefolder_folds() {
        let ctx = make_ctx(44100.0, 256);
        let mut folder = Wavefolder::new(3.0);

        // Create input that exceeds folding threshold
        let input: Vec<f32> = (0..256).map(|i| (i as f32 / 64.0).sin() * 2.0).collect();
        let mut output = vec![0.0f32; 256];

        folder.process(&ctx, &[&input], &mut output);

        // Folded output should be within [-1, 1] range despite large input
        for sample in &output {
            assert!(*sample >= -1.5 && *sample <= 1.5, "Wavefolder output out of range: {}", sample);
        }
    }

    #[test]
    fn test_wavefolder_passthrough_low_input() {
        let ctx = make_ctx(44100.0, 256);
        let mut folder = Wavefolder::new(1.0);

        // Low input should be modified by sine folding
        let input = vec![0.3f32; 256];
        let mut output = vec![0.0f32; 256];

        folder.process(&ctx, &[&input], &mut output);

        // At amount=1.0, input 0.3 -> sin(0.3 * PI * 0.5) = sin(0.47) ≈ 0.454
        // But DC blocker will affect the output, so just check it's reasonable
        let last = output[255];
        assert!(last.abs() < 1.0, "Output should be bounded, got {}", last);
        // The folded signal should differ from input
        assert!((last - 0.3).abs() < 0.5, "Wavefolder output should be close to expected range");
    }

    #[test]
    fn test_wavefolder_oversample_changes_output() {
        let ctx = make_ctx(44100.0, 1024);
        let input: Vec<f32> = (0..1024)
            .map(|i| {
                // High-frequency content makes aliasing behavior easier to observe.
                let t = i as f64 / 44100.0;
                (2.0 * PI * 7000.0 * t).sin() as f32 * 0.9
            })
            .collect();

        let mut low_os = Wavefolder::new(4.0).with_symmetry(0.2).with_mix(1.0).with_oversample(1);
        let mut high_os = Wavefolder::new(4.0).with_symmetry(0.2).with_mix(1.0).with_oversample(4);

        let mut out_low = vec![0.0f32; 1024];
        let mut out_high = vec![0.0f32; 1024];
        low_os.process(&ctx, &[&input], &mut out_low);
        high_os.process(&ctx, &[&input], &mut out_high);

        let mean_abs_diff: f32 = out_low
            .iter()
            .zip(out_high.iter())
            .map(|(a, b)| (a - b).abs())
            .sum::<f32>() / out_low.len() as f32;

        assert!(
            mean_abs_diff > 0.001,
            "oversampling should materially change folded output (diff={})",
            mean_abs_diff
        );
    }

    #[test]
    fn test_stutter_output() {
        let ctx = make_ctx(44100.0, 1024);
        let mut stutter = Stutter::new(256, 512); // 256 samples length, 512 samples retrigger

        // Create a recognizable pattern
        let input: Vec<f32> = (0..1024).map(|i| i as f32 / 1024.0).collect();
        let mut output = vec![0.0f32; 1024];

        stutter.process(&ctx, &[&input], &mut output);

        // Output should differ from input due to stuttering
        let diff: f32 = input.iter().zip(output.iter())
            .map(|(a, b)| (a - b).abs())
            .sum();

        assert!(diff > 1.0, "Stutter should modify the signal");
    }

    #[test]
    fn test_eq_peak_boost() {
        let sample_rate = 44100.0;
        let block_size = 4096;
        let ctx = make_ctx(sample_rate, block_size);

        let mut eq = Eq::new().add_band(1000.0, 12.0, 2.0);

        // Generate 1kHz sine (should be boosted)
        let input_1k: Vec<f32> = (0..block_size)
            .map(|i| (2.0 * PI * 1000.0 * i as f64 / sample_rate).sin() as f32)
            .collect();
        let mut output_1k = vec![0.0f32; block_size];
        eq.process(&ctx, &[&input_1k], &mut output_1k);

        // Generate 500Hz sine (should not be boosted much)
        eq.reset();
        let input_500: Vec<f32> = (0..block_size)
            .map(|i| (2.0 * PI * 500.0 * i as f64 / sample_rate).sin() as f32)
            .collect();
        let mut output_500 = vec![0.0f32; block_size];
        eq.process(&ctx, &[&input_500], &mut output_500);

        // RMS of boosted 1kHz should exceed RMS of 500Hz
        let rms_1k: f64 = (output_1k.iter().map(|s| (*s as f64).powi(2)).sum::<f64>() / block_size as f64).sqrt();
        let rms_500: f64 = (output_500.iter().map(|s| (*s as f64).powi(2)).sum::<f64>() / block_size as f64).sqrt();
        assert!(rms_1k > rms_500, "1kHz boosted RMS ({}) should exceed 500Hz RMS ({})", rms_1k, rms_500);
    }

    #[test]
    fn test_eq_peak_zero_gain_passthrough() {
        let sample_rate = 44100.0;
        let block_size = 256;
        let ctx = make_ctx(sample_rate, block_size);

        let mut eq = Eq::new().add_band(1000.0, 0.0, 1.0);

        let input: Vec<f32> = (0..block_size)
            .map(|i| (2.0 * PI * 440.0 * i as f64 / sample_rate).sin() as f32)
            .collect();
        let mut output = vec![0.0f32; block_size];
        eq.process(&ctx, &[&input], &mut output);

        // 0dB gain should be pass-through
        for (inp, out) in input.iter().zip(output.iter()) {
            assert!((inp - out).abs() < 0.001, "0dB peak band should pass through, got diff {}", (inp - out).abs());
        }
    }

    fn goertzel_mag(samples: &[f32], sample_rate: f64, target_freq: f64) -> f64 {
        let omega = 2.0 * PI * target_freq / sample_rate;
        let coeff = 2.0 * omega.cos();
        let mut s_prev = 0.0;
        let mut s_prev2 = 0.0;

        for &x in samples {
            let s = x as f64 + coeff * s_prev - s_prev2;
            s_prev2 = s_prev;
            s_prev = s;
        }

        let real = s_prev - s_prev2 * omega.cos();
        let imag = s_prev2 * omega.sin();
        (real * real + imag * imag).sqrt()
    }

    #[test]
    fn test_tilt_eq_mix_zero_passthrough() {
        let ctx = make_ctx(44100.0, 128);
        let input: Vec<f32> = (0..128)
            .map(|i| ((2.0 * PI * 440.0 * i as f64 / 44100.0).sin() * 0.4) as f32)
            .collect();

        let mut tilt = TiltEq::new(8.0, 1200.0, 0.0);
        let mut output = vec![0.0f32; 128];
        tilt.process(&ctx, &[&input], &mut output);

        assert_buffers_close(&input, &output, 1e-7);
    }

    #[test]
    fn test_tilt_eq_positive_amount_brightens_relative_balance() {
        let sample_rate = 44100.0;
        let block_size = 4096;
        let ctx = make_ctx(sample_rate, block_size);
        let input: Vec<f32> = (0..block_size)
            .map(|i| {
                let t = i as f64 / sample_rate;
                ((2.0 * PI * 220.0 * t).sin() * 0.45 + (2.0 * PI * 5500.0 * t).sin() * 0.35) as f32
            })
            .collect();

        let mut bright = TiltEq::new(12.0, 1400.0, 1.0);
        let mut dark = TiltEq::new(-12.0, 1400.0, 1.0);
        let mut bright_out = vec![0.0f32; block_size];
        let mut dark_out = vec![0.0f32; block_size];
        bright.process(&ctx, &[&input], &mut bright_out);
        dark.process(&ctx, &[&input], &mut dark_out);

        let bright_low = goertzel_mag(&bright_out, sample_rate, 220.0);
        let bright_high = goertzel_mag(&bright_out, sample_rate, 5500.0);
        let dark_low = goertzel_mag(&dark_out, sample_rate, 220.0);
        let dark_high = goertzel_mag(&dark_out, sample_rate, 5500.0);

        let bright_ratio = bright_high / bright_low.max(1e-9);
        let dark_ratio = dark_high / dark_low.max(1e-9);
        assert!(
            bright_ratio > dark_ratio * 2.0,
            "positive tilt should raise high/low balance: bright={} dark={}",
            bright_ratio,
            dark_ratio
        );
    }

    #[test]
    fn test_lr_lpf_attenuates_high_freq() {
        let sample_rate = 44100.0;
        let block_size = 4096;
        let ctx = make_ctx(sample_rate, block_size);

        let mut lpf = LrLpf::new(200.0);

        // 5kHz sine should be heavily attenuated by a 200Hz LR4 lowpass
        let input: Vec<f32> = (0..block_size)
            .map(|i| (2.0 * PI * 5000.0 * i as f64 / sample_rate).sin() as f32)
            .collect();
        let mut output = vec![0.0f32; block_size];

        // Let filter settle
        for _ in 0..5 {
            lpf.process(&ctx, &[&input], &mut output);
        }

        let rms_out: f64 = (output.iter().map(|s| (*s as f64).powi(2)).sum::<f64>() / block_size as f64).sqrt();
        let rms_in: f64 = (input.iter().map(|s| (*s as f64).powi(2)).sum::<f64>() / block_size as f64).sqrt();
        let attenuation_db = 20.0 * (rms_out / rms_in).log10();
        assert!(attenuation_db < -40.0,
            "LR4 LPF at 200Hz should attenuate 5kHz by >40dB, got {}dB", attenuation_db);
    }

    #[test]
    fn test_lr_hpf_attenuates_low_freq() {
        let sample_rate = 44100.0;
        let block_size = 4096;
        let ctx = make_ctx(sample_rate, block_size);

        let mut hpf = LrHpf::new(4000.0);

        // 100Hz sine should be heavily attenuated by a 4kHz LR4 highpass
        let input: Vec<f32> = (0..block_size)
            .map(|i| (2.0 * PI * 100.0 * i as f64 / sample_rate).sin() as f32)
            .collect();
        let mut output = vec![0.0f32; block_size];

        for _ in 0..5 {
            hpf.process(&ctx, &[&input], &mut output);
        }

        let rms_out: f64 = (output.iter().map(|s| (*s as f64).powi(2)).sum::<f64>() / block_size as f64).sqrt();
        let rms_in: f64 = (input.iter().map(|s| (*s as f64).powi(2)).sum::<f64>() / block_size as f64).sqrt();
        let attenuation_db = 20.0 * (rms_out / rms_in).log10();
        assert!(attenuation_db < -35.0,
            "LR4 HPF at 4kHz should attenuate 100Hz by >35dB, got {}dB", attenuation_db);
    }

    #[test]
    fn test_band_split_perfect_reconstruction() {
        // low + mid + high should approximately equal the original signal
        let sample_rate = 44100.0;
        let block_size = 4096;
        let ctx = make_ctx(sample_rate, block_size);

        let low_freq = 200.0;
        let high_freq = 4000.0;

        let mut lpf = LrLpf::new(low_freq);
        let mut hpf = LrHpf::new(high_freq);

        // Use a broadband signal (white noise-like from a deterministic source)
        let input: Vec<f32> = (0..block_size)
            .map(|i| {
                // Mix of several frequencies for broadband content
                let t = i as f64 / sample_rate;
                (  (2.0 * PI * 100.0 * t).sin()
                 + (2.0 * PI * 800.0 * t).sin()
                 + (2.0 * PI * 3000.0 * t).sin()
                 + (2.0 * PI * 8000.0 * t).sin()
                ) as f32 * 0.25
            })
            .collect();

        let mut low_out = vec![0.0f32; block_size];
        let mut high_out = vec![0.0f32; block_size];

        // Settle filters
        for _ in 0..10 {
            lpf.process(&ctx, &[&input], &mut low_out);
            hpf.process(&ctx, &[&input], &mut high_out);
        }

        // mid = original - low - high
        let mut mid_out = vec![0.0f32; block_size];
        let mut mid = BandSplitMid;
        mid.process(&ctx, &[&input, &low_out, &high_out], &mut mid_out);

        // Reconstruct: low + mid + high
        let mut merge = BandMerge;
        let mut merged = vec![0.0f32; block_size];
        merge.process(&ctx, &[&low_out, &mid_out, &high_out], &mut merged);

        // Should closely match original (after filter settling)
        let start = block_size / 2; // Skip transient
        let max_diff: f32 = input[start..].iter().zip(merged[start..].iter())
            .map(|(a, b)| (a - b).abs())
            .fold(0.0f32, |a, b| a.max(b));
        assert!(max_diff < 0.01,
            "Perfect reconstruction failed: max sample diff = {}", max_diff);
    }
}
