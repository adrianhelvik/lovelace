//! Input monitoring — passthrough of the armed track's input to the output so a
//! singer can hear themselves through the DAW (sprint 575).
//!
//! ## The problem
//!
//! Recording (sprint 567/569/572) captures the mic and meters it, but the
//! captured samples never reach the speakers/headphones — a singer records
//! blind of their own voice. Monitoring closes that: the live input is mixed
//! into the output stream while a track is armed (and through a take), gated by
//! a user toggle (default OFF — feedback risk on laptop speakers).
//!
//! ## Architecture — a lock-free SPSC ring across two audio callbacks
//!
//! The input runs on cpal's *input* callback (a parked capture thread in
//! `recording.rs`); the output runs on cpal's *output* callback (the engine in
//! `audio.rs`). They are different threads with different clocks, so we hand
//! samples across with a single-producer/single-consumer ring buffer:
//!
//! - **Producer** — the input callback mixes each captured frame down to mono
//!   and pushes it into the ring (only while monitoring is enabled). It never
//!   blocks and never allocates; on overflow (the reader stalled) it *drops*
//!   the sample rather than growing unbounded — bounded latency over
//!   completeness, which is the right trade for live monitoring.
//! - **Consumer** — the output callback pulls from the ring, linearly
//!   resamples from the input rate to the output rate, applies a fixed gain,
//!   hard-clips, and adds the result into every output channel. On underrun
//!   (nothing captured yet) it emits silence.
//!
//! The ring is `Box<[AtomicU32]>` (each slot an `f32`'s bits), so it needs no
//! `unsafe` and no lock: the producer owns `head`, the consumer owns `tail`,
//! and the released/acquired indices publish the data.
//!
//! ## Sample-rate mismatch (honest linear resample)
//!
//! Input and output devices frequently differ (48 kHz mic, 44.1 kHz output).
//! We do the simple honest thing: a per-output-sample linear resampler on the
//! consumer side, `ratio = input_rate / output_rate` input samples consumed per
//! output sample, interpolating between the two straddling input samples. This
//! is not a polyphase/windowed-sinc resampler — for a monitoring path (already
//! latency- and feedback-bounded, never bounced to disk) the audible cost of
//! linear interpolation is negligible and the code stays trivially testable.
//!
//! ## Safety / limiting
//!
//! The monitor contribution is scaled by a fixed [`MONITOR_GAIN`] (1.0 — unity)
//! and **hard-clipped to [-1, 1]** before it is summed into the output. The
//! engine's master path (`audio.rs`) has *no* limiter — it plays its render
//! buffer as-is — so monitoring does not pass through one either; the hard clip
//! here is the only guard, chosen to bound a feedback loop rather than to sound
//! good. Default OFF keeps a laptop-speaker feedback squeal from ever starting
//! unasked.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};

/// Fixed monitor gain applied to the passthrough signal before the clip guard.
/// Unity: what the mic hears is what the singer hears. Deliberately not
/// user-adjustable this sprint — a monitor level fader can come later.
pub const MONITOR_GAIN: f32 = 1.0;

/// Ring capacity in mono samples (must be a power of two). 8192 samples is
/// ~170 ms at 48 kHz — the ceiling on added monitoring latency (the reader
/// keeps it far shorter in practice; this only bounds a stall). One usable slot
/// is reserved to disambiguate full from empty, so the effective capacity is
/// `RING_CAPACITY - 1`.
const RING_CAPACITY: usize = 8192;

/// A lock-free single-producer / single-consumer ring of `f32` samples.
///
/// Each slot stores an `f32`'s bits in an `AtomicU32`, so no `unsafe` is
/// required. The producer only ever advances `head`; the consumer only ever
/// advances `tail`. A `Release` store of `head` (after writing the slot)
/// publishes the sample to the consumer's `Acquire` load. Full is detected as
/// "advancing head would collide with tail", so one slot is always left empty.
pub struct SpscRing {
    buf: Box<[AtomicU32]>,
    mask: usize,
    /// Next slot the producer will write (owned by the producer).
    head: AtomicUsize,
    /// Next slot the consumer will read (owned by the consumer).
    tail: AtomicUsize,
}

impl SpscRing {
    /// Build a ring with `capacity` slots. `capacity` is rounded up to a power
    /// of two so the index wrap is a cheap mask. Usable capacity is one less.
    pub fn with_capacity(capacity: usize) -> Self {
        let cap = capacity.next_power_of_two().max(2);
        let buf = (0..cap).map(|_| AtomicU32::new(0)).collect::<Vec<_>>();
        Self {
            buf: buf.into_boxed_slice(),
            mask: cap - 1,
            head: AtomicUsize::new(0),
            tail: AtomicUsize::new(0),
        }
    }

    /// Push one sample. Returns `false` (dropping the sample) if the ring is
    /// full — never blocks, never allocates. Producer side only.
    pub fn push(&self, sample: f32) -> bool {
        let head = self.head.load(Ordering::Relaxed);
        let next = (head + 1) & self.mask;
        if next == self.tail.load(Ordering::Acquire) {
            return false; // full — drop-on-overflow
        }
        self.buf[head].store(sample.to_bits(), Ordering::Relaxed);
        self.head.store(next, Ordering::Release);
        true
    }

    /// Push every sample of `block`, or none of them when they do not all
    /// fit. Never blocks, never allocates. Producer side only. A block of
    /// whole frames therefore keeps the channels of the ring aligned.
    pub fn push_all_or_none(&self, block: &[f32]) -> bool {
        let head = self.head.load(Ordering::Relaxed);
        let used = head.wrapping_sub(self.tail.load(Ordering::Acquire)) & self.mask;
        if block.len() > self.mask - used {
            return false;
        }
        for (i, &sample) in block.iter().enumerate() {
            self.buf[(head + i) & self.mask].store(sample.to_bits(), Ordering::Relaxed);
        }
        self.head.store((head + block.len()) & self.mask, Ordering::Release);
        true
    }

    /// Pop one sample, or `None` if empty. Consumer side only.
    pub fn pop(&self) -> Option<f32> {
        let tail = self.tail.load(Ordering::Relaxed);
        if tail == self.head.load(Ordering::Acquire) {
            return None; // empty
        }
        let bits = self.buf[tail].load(Ordering::Relaxed);
        self.tail.store((tail + 1) & self.mask, Ordering::Release);
        Some(f32::from_bits(bits))
    }

    /// Number of samples currently readable. Approximate under concurrency (the
    /// other end may move) but exact when the caller owns both ends, as in
    /// tests.
    #[cfg(test)]
    pub fn len(&self) -> usize {
        let head = self.head.load(Ordering::Acquire);
        let tail = self.tail.load(Ordering::Acquire);
        head.wrapping_sub(tail) & self.mask
    }

    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Discard everything readable (consumer side). Used when monitoring is
    /// toggled off so stale captured audio never plays on the next enable.
    pub fn clear(&self) {
        self.tail
            .store(self.head.load(Ordering::Acquire), Ordering::Release);
    }
}

/// Shared monitoring state, cloned (via `Arc`) into both the input side
/// (`recording.rs` — producer) and the output engine (`audio.rs` — consumer).
pub struct MonitorBus {
    ring: SpscRing,
    /// User toggle. When false the producer pushes nothing and the consumer
    /// mixes nothing (and drops any residue).
    enabled: AtomicBool,
    /// Sample rate of the live input, set when a monitor/capture stream opens.
    /// Drives the consumer's resample ratio against the fixed output rate.
    input_rate: AtomicU32,
}

impl MonitorBus {
    pub fn new() -> Self {
        Self {
            ring: SpscRing::with_capacity(RING_CAPACITY),
            enabled: AtomicBool::new(false),
            input_rate: AtomicU32::new(0),
        }
    }

    pub fn set_enabled(&self, on: bool) {
        // Clear on either edge so a toggle never plays stale samples: turning
        // off drops residue; turning on starts from a clean slate.
        self.enabled.store(on, Ordering::Release);
        self.ring.clear();
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled.load(Ordering::Acquire)
    }

    /// Record the live input's sample rate (Hz) for the resample ratio.
    pub fn set_input_rate(&self, rate: u32) {
        self.input_rate.store(rate, Ordering::Release);
    }

    pub fn input_rate(&self) -> u32 {
        self.input_rate.load(Ordering::Acquire)
    }

    /// Producer: push one input callback block (interleaved, `channels` wide)
    /// as mono samples, but only while enabled. Mixes each frame down by
    /// averaging its channels. Drops on overflow. Never blocks/allocates beyond
    /// the fixed per-frame arithmetic.
    pub fn write_input(&self, block: &[f32], channels: u16) {
        if !self.is_enabled() {
            return;
        }
        let ch = channels.max(1) as usize;
        for frame in block.chunks(ch) {
            let sum: f32 = frame.iter().sum();
            let mono = sum / frame.len() as f32;
            // Drop-on-overflow: a full ring means the consumer stalled; stop
            // rather than spin, bounding latency.
            if !self.ring.push(mono) {
                break;
            }
        }
    }
}

impl Default for MonitorBus {
    fn default() -> Self {
        Self::new()
    }
}

/// Per-output-sample linear resampler pulling from a mono source on demand.
/// Owned by the single output callback (no synchronisation needed). `ratio` is
/// input samples consumed per output sample (`input_rate / output_rate`).
///
/// It holds the two input samples straddling the current fractional read
/// position (`prev`, `cur`) and interpolates between them. `ratio == 1.0`
/// degenerates to exact passthrough (each output sample is one input sample).
pub struct LinearResampler {
    ratio: f64,
    /// Fractional position between `prev` (0.0) and `cur` (1.0).
    pos: f64,
    prev: f32,
    cur: f32,
    primed: bool,
}

impl LinearResampler {
    pub fn new(ratio: f64) -> Self {
        Self {
            ratio: if ratio.is_finite() && ratio > 0.0 { ratio } else { 1.0 },
            pos: 0.0,
            prev: 0.0,
            cur: 0.0,
            primed: false,
        }
    }

    /// Update the ratio (input rate changed / first use). A no-op if unchanged
    /// so we don't discard the interpolation state every callback.
    pub fn set_ratio(&mut self, ratio: f64) {
        let r = if ratio.is_finite() && ratio > 0.0 { ratio } else { 1.0 };
        if (r - self.ratio).abs() > f64::EPSILON {
            self.ratio = r;
        }
    }

    /// Forget interpolation state (e.g. monitoring just re-enabled) so the next
    /// sample re-primes from the source.
    pub fn reset(&mut self) {
        self.pos = 0.0;
        self.prev = 0.0;
        self.cur = 0.0;
        self.primed = false;
    }

    /// Produce the next output sample, pulling input via `next` on demand.
    /// `next` returns 0.0 on underrun (the caller wraps `ring.pop().unwrap_or`).
    pub fn next_sample(&mut self, mut next: impl FnMut() -> f32) -> f32 {
        if !self.primed {
            self.prev = next();
            self.cur = next();
            self.pos = 0.0;
            self.primed = true;
        }
        let out = self.prev + (self.cur - self.prev) * self.pos as f32;
        self.pos += self.ratio;
        while self.pos >= 1.0 {
            self.prev = self.cur;
            self.cur = next();
            self.pos -= 1.0;
        }
        out
    }
}

/// Consumer handle held by the output callback: the shared bus plus this
/// stream's resampler state. Mixes the monitored input into an interleaved
/// output block.
pub struct MonitorReader {
    bus: std::sync::Arc<MonitorBus>,
    resampler: LinearResampler,
    output_rate: u32,
}

impl MonitorReader {
    pub fn new(bus: std::sync::Arc<MonitorBus>, output_rate: u32) -> Self {
        Self {
            bus,
            resampler: LinearResampler::new(1.0),
            output_rate,
        }
    }

    /// Add the monitored input into `data` (interleaved, `channels` wide). When
    /// monitoring is disabled it does nothing (and forgets resampler state so a
    /// later enable starts clean). Runs regardless of transport state, so a
    /// singer hears themselves even with playback stopped.
    pub fn mix_into(&mut self, data: &mut [f32], channels: usize) {
        if !self.bus.is_enabled() {
            self.resampler.reset();
            return;
        }
        let in_rate = self.bus.input_rate();
        if in_rate == 0 || self.output_rate == 0 || channels == 0 {
            return;
        }
        self.resampler
            .set_ratio(in_rate as f64 / self.output_rate as f64);

        for frame in data.chunks_mut(channels) {
            let mono = self.resampler.next_sample(|| self.bus.ring.pop().unwrap_or(0.0));
            let s = (mono * MONITOR_GAIN).clamp(-1.0, 1.0);
            for out in frame.iter_mut() {
                *out += s;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Push/pop FIFO order survives wrapping the index past capacity many times.
    #[test]
    fn ring_wraps_around_preserving_order() {
        let ring = SpscRing::with_capacity(4); // usable capacity 3
        // Push/pop 100 samples one at a time so the index wraps ~25×.
        for i in 0..100 {
            assert!(ring.push(i as f32), "single push into an empty ring");
            assert_eq!(ring.pop(), Some(i as f32), "FIFO order across the wrap");
        }
        assert!(ring.is_empty());
    }

    /// A full ring drops on overflow (never grows, never blocks) and the
    /// earlier samples are intact.
    #[test]
    fn ring_drops_on_overflow() {
        let ring = SpscRing::with_capacity(4); // usable capacity 3
        assert!(ring.push(1.0));
        assert!(ring.push(2.0));
        assert!(ring.push(3.0));
        // Fourth push has nowhere to go (one slot reserved) — dropped.
        assert!(!ring.push(4.0), "push into a full ring must drop");
        assert_eq!(ring.len(), 3);
        // The three that fit are the three we keep, in order.
        assert_eq!(ring.pop(), Some(1.0));
        assert_eq!(ring.pop(), Some(2.0));
        assert_eq!(ring.pop(), Some(3.0));
        assert_eq!(ring.pop(), None);
    }

    /// Draining an empty ring yields `None` (→ silence at the mix site).
    #[test]
    fn ring_empty_drain_is_silence() {
        let ring = SpscRing::with_capacity(8);
        assert!(ring.is_empty());
        assert_eq!(ring.pop(), None);
        // After a push/pop cycle it's empty again and still silent.
        ring.push(0.5);
        assert_eq!(ring.pop(), Some(0.5));
        assert_eq!(ring.pop(), None);
    }

    /// `clear` (toggle-off) discards residue so nothing stale plays next enable.
    #[test]
    fn ring_clear_discards_residue() {
        let ring = SpscRing::with_capacity(8);
        ring.push(1.0);
        ring.push(2.0);
        assert_eq!(ring.len(), 2);
        ring.clear();
        assert!(ring.is_empty());
        assert_eq!(ring.pop(), None);
    }

    fn resample(input: &[f32], ratio: f64, out_len: usize) -> Vec<f32> {
        let mut rs = LinearResampler::new(ratio);
        let mut it = input.iter().copied();
        (0..out_len)
            .map(|_| rs.next_sample(|| it.next().unwrap_or(0.0)))
            .collect()
    }

    /// Ratio 1.0 (matched rates) is exact passthrough: output == input.
    #[test]
    fn resample_unity_is_passthrough() {
        let input = [0.0, 0.25, 0.5, 0.75, 1.0];
        let out = resample(&input, 1.0, input.len());
        for (a, b) in input.iter().zip(out.iter()) {
            assert!((a - b).abs() < 1e-6, "unity ratio must pass through: {a} vs {b}");
        }
    }

    /// Ratio 2.0 (input twice the output rate → downsample) keeps every other
    /// input sample.
    #[test]
    fn resample_downsample_by_two() {
        let input = [0.0, 1.0, 2.0, 3.0, 4.0, 5.0];
        let out = resample(&input, 2.0, 3);
        assert_eq!(out, vec![0.0, 2.0, 4.0]);
    }

    /// Ratio 0.5 (input half the output rate → upsample) interpolates midpoints
    /// between consecutive input samples.
    #[test]
    fn resample_upsample_by_half_interpolates() {
        let input = [0.0, 1.0, 2.0];
        let out = resample(&input, 0.5, 5);
        // s0=in0, s1=mid(in0,in1), s2=in1, s3=mid(in1,in2), s4=in2
        let expected = [0.0, 0.5, 1.0, 1.5, 2.0];
        for (a, b) in expected.iter().zip(out.iter()) {
            assert!((a - b).abs() < 1e-6, "expected {a}, got {b}");
        }
    }

    /// The realistic 48k→44.1k ratio consumes ~1.088 input samples per output
    /// sample: N output samples drain about `N * ratio` inputs, and the output
    /// stays bounded between the min and max of a monotone ramp (no overshoot).
    #[test]
    fn resample_48k_to_44k_is_bounded_and_monotone() {
        let ratio = 48_000.0 / 44_100.0;
        let input: Vec<f32> = (0..100).map(|i| i as f32).collect();
        let out = resample(&input, ratio, 50);
        // Monotone non-decreasing input → monotone non-decreasing output.
        for w in out.windows(2) {
            assert!(w[1] >= w[0] - 1e-6, "ramp must not reverse: {} then {}", w[0], w[1]);
        }
        // Every output lies within the input's value range (interpolation, not
        // extrapolation).
        assert!(out.iter().all(|&s| (0.0..=99.0).contains(&s)));
    }

    /// Underrun (source exhausted) yields silence rather than a panic or a held
    /// DC value once the last real sample has passed.
    #[test]
    fn resample_underrun_is_silence() {
        let out = resample(&[1.0], 1.0, 5);
        // First sample is the one real input; ratio-1 passthrough then pulls
        // zeros, so the tail decays to silence.
        assert_eq!(out[0], 1.0);
        assert!(out[4].abs() < 1e-6, "underrun tail should be silent, got {}", out[4]);
    }

    /// The producer honours the enable gate and mixes channels to mono.
    #[test]
    fn bus_write_input_respects_gate_and_mixes_mono() {
        let bus = MonitorBus::new();
        // Disabled: nothing is captured.
        bus.write_input(&[0.5, 0.5, 0.5, 0.5], 2);
        assert!(bus.ring.is_empty(), "disabled bus must capture nothing");
        // Enabled: two stereo frames average to mono.
        bus.set_enabled(true);
        bus.write_input(&[0.2, 0.4, 1.0, 0.0], 2);
        assert_eq!(bus.ring.pop(), Some(0.3)); // (0.2+0.4)/2
        assert_eq!(bus.ring.pop(), Some(0.5)); // (1.0+0.0)/2
        assert!(bus.ring.is_empty());
    }

    /// Toggling the bus clears residue on both edges (no stale audio on
    /// re-enable).
    #[test]
    fn bus_toggle_clears_residue() {
        let bus = MonitorBus::new();
        bus.set_enabled(true);
        bus.write_input(&[0.5, 0.5], 1); // two mono samples
        assert_eq!(bus.ring.len(), 2);
        bus.set_enabled(false); // off-edge clears
        assert!(bus.ring.is_empty());
        // Even if something slipped in while disabled, re-enable starts clean.
        bus.set_enabled(true);
        assert!(bus.ring.is_empty());
    }

    /// End-to-end consumer: with matched rates and a known input, `mix_into`
    /// adds the mono input to every output channel, clipped to [-1, 1].
    #[test]
    fn reader_mixes_into_all_channels_with_clip() {
        use std::sync::Arc;
        let bus = Arc::new(MonitorBus::new());
        bus.set_enabled(true);
        bus.set_input_rate(44_100);
        // Push mono samples directly: one in-range, one that clips.
        bus.write_input(&[0.5, 2.0], 1);
        let mut reader = MonitorReader::new(bus.clone(), 44_100);
        // Two stereo frames, pre-filled with a playback signal to sum onto.
        let mut data = [0.1, 0.1, 0.1, 0.1];
        reader.mix_into(&mut data, 2);
        // Frame 0: 0.1 + 0.5 = 0.6 on both channels.
        assert!((data[0] - 0.6).abs() < 1e-6, "got {}", data[0]);
        assert!((data[1] - 0.6).abs() < 1e-6, "got {}", data[1]);
        // Frame 1: 0.1 + clamp(2.0) = 0.1 + 1.0 = 1.1 on both channels.
        assert!((data[2] - 1.1).abs() < 1e-6, "got {}", data[2]);
        assert!((data[3] - 1.1).abs() < 1e-6, "got {}", data[3]);
    }

    /// Disabled monitoring leaves the output untouched.
    #[test]
    fn reader_disabled_is_passthrough_of_playback() {
        use std::sync::Arc;
        let bus = Arc::new(MonitorBus::new());
        bus.set_input_rate(44_100);
        let mut reader = MonitorReader::new(bus, 44_100);
        let mut data = [0.2, 0.2, 0.2, 0.2];
        reader.mix_into(&mut data, 2);
        assert_eq!(data, [0.2, 0.2, 0.2, 0.2]);
    }
}
