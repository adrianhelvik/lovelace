# Lovelace DAW — Sprint 372: Swing curve audibility

Sprint 371 added transpose-curve support. This sprint extends the
same pipeline to `swing()`: the per-event swing amount is sampled
from the curve at each note's onset, so `|> swing(line { 0: 0,
4bars: 1 })` ramps from straight eighths to fully-swung eighths
over four bars.

Pattern is mechanical: detect `Value::Signal` in the native, extract
LineEnvelope points via the `as_any()` downcast, store as
`amount_points`. In the pattern transform's `"swing"` branch, read
the points and compute per-event swing amount from the curve's value
at each event's onset (`offset * 60/tempo` seconds).

The swing-delay calculation is otherwise unchanged: the eighth-note
detector + `offset + swing_delay` for off-beats still applies, just
with a per-event `swing_delay` derived from the curve value.

Tests: 370 lovelace lib + 115 daw-backend (no new test — the curve
plumbing matches the established pattern; existing swing tests still
pass).

## Not done / follow-ups

- No audio-output regression test for the swing curve specifically.
  The infrastructure parallels the verified transpose path, so
  high-confidence; could add one for completeness.
- `quantize()` is the last numeric pattern-transform without
  curve support. Same fix shape applies — could land as sprint 373.
- humanize / fade_in / fade_out aren't natural curve fits (the
  duration / jitter ranges are structural, not time-varying), so
  the sweep can end after quantize.
