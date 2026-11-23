//! The CPU meter: the share of each buffer's time the audio callback uses.
//!
//! The callback reads the clock twice per buffer and adds the result to a few
//! atomics ([`CpuMeter::record`]). On macOS and Linux the clock is read
//! without a system call. The position thread takes the sums ten times a
//! second ([`CpuMeter::take`]) and keeps the last second ([`CpuWindow`]).

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::time::Duration;

use serde::Serialize;

/// A share of 1.0 is the whole buffer's time. It is kept in millionths.
const SCALE: f64 = 1_000_000.0;
/// A buffer that arrives this much later than its time counts as late.
const LATE_FACTOR: f64 = 1.5;

/// Written by the audio callback, read by the position thread.
#[derive(Default)]
pub struct CpuMeter {
    sum: AtomicU64,
    count: AtomicU32,
    worst: AtomicU32,
    late: AtomicU32,
}

/// What the callback measured since the last [`CpuMeter::take`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CpuSlice {
    pub sum: f64,
    pub count: u32,
    pub worst: f64,
    pub late: u32,
}

impl CpuMeter {
    /// Records one buffer: `busy` is the time the callback took, `buffer` the
    /// time the buffer plays for, and `gap` the time since the previous
    /// callback started, when known. A buffer is late when the callback took
    /// longer than the buffer plays, or started too long after the last one.
    pub fn record(&self, busy: Duration, buffer: Duration, gap: Option<Duration>) {
        let span = buffer.as_secs_f64();
        if span <= 0.0 {
            return;
        }
        let share = busy.as_secs_f64() / span;
        let millionths = (share * SCALE).min(u32::MAX as f64) as u32;
        self.sum.fetch_add(millionths as u64, Ordering::Relaxed);
        self.count.fetch_add(1, Ordering::Relaxed);
        self.worst.fetch_max(millionths, Ordering::Relaxed);
        let overran = share > 1.0;
        let skipped = gap.is_some_and(|gap| gap.as_secs_f64() > span * LATE_FACTOR);
        if overran || skipped {
            self.late.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// Takes what was recorded since the last call.
    pub fn take(&self) -> CpuSlice {
        CpuSlice {
            sum: self.sum.swap(0, Ordering::Relaxed) as f64 / SCALE,
            count: self.count.swap(0, Ordering::Relaxed),
            worst: self.worst.swap(0, Ordering::Relaxed) as f64 / SCALE,
            late: self.late.swap(0, Ordering::Relaxed),
        }
    }
}

/// The CPU meter as the transport bar shows it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CpuEvent {
    /// The average share of the buffer's time over the last second, 0..1+.
    pub average: f64,
    /// The highest share of one buffer in the last second.
    pub worst: f64,
    /// Buffers in the last second that were late, so the output dropped out.
    pub late: u32,
}

/// The last second of [`CpuSlice`]s.
pub struct CpuWindow {
    slices: Vec<CpuSlice>,
    next: usize,
}

impl CpuWindow {
    /// A window of `slices` readings, such as 10 for a reading every 100 ms.
    pub fn new(slices: usize) -> Self {
        Self { slices: vec![CpuSlice::default(); slices.max(1)], next: 0 }
    }

    pub fn push(&mut self, slice: CpuSlice) {
        let len = self.slices.len();
        self.slices[self.next] = slice;
        self.next = (self.next + 1) % len;
    }

    pub fn event(&self) -> CpuEvent {
        let count: u32 = self.slices.iter().map(|s| s.count).sum();
        let sum: f64 = self.slices.iter().map(|s| s.sum).sum();
        CpuEvent {
            average: if count == 0 { 0.0 } else { sum / count as f64 },
            worst: self.slices.iter().map(|s| s.worst).fold(0.0, f64::max),
            late: self.slices.iter().map(|s| s.late).sum(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BUFFER: Duration = Duration::from_millis(10);

    #[test]
    fn the_meter_reports_the_average_and_the_worst_share_of_the_last_second() {
        let meter = CpuMeter::default();
        let mut window = CpuWindow::new(10);
        meter.record(Duration::from_millis(2), BUFFER, Some(BUFFER));
        meter.record(Duration::from_millis(4), BUFFER, Some(BUFFER));
        window.push(meter.take());
        meter.record(Duration::from_millis(6), BUFFER, Some(BUFFER));
        window.push(meter.take());
        let event = window.event();
        assert!((event.average - 0.4).abs() < 1e-6, "{event:?}");
        assert!((event.worst - 0.6).abs() < 1e-6, "{event:?}");
        assert_eq!(event.late, 0);
    }

    #[test]
    fn a_buffer_that_overran_or_came_late_is_marked() {
        let meter = CpuMeter::default();
        meter.record(Duration::from_millis(12), BUFFER, Some(BUFFER));
        meter.record(Duration::from_millis(1), BUFFER, Some(Duration::from_millis(30)));
        meter.record(Duration::from_millis(1), BUFFER, None);
        assert_eq!(meter.take().late, 2);
    }

    #[test]
    fn a_second_later_the_old_readings_are_gone() {
        let meter = CpuMeter::default();
        let mut window = CpuWindow::new(10);
        meter.record(Duration::from_millis(9), BUFFER, Some(Duration::from_millis(40)));
        window.push(meter.take());
        for _ in 0..10 {
            meter.record(Duration::from_millis(1), BUFFER, Some(BUFFER));
            window.push(meter.take());
        }
        let event = window.event();
        assert!((event.worst - 0.1).abs() < 1e-6, "{event:?}");
        assert_eq!(event.late, 0);
    }
}
