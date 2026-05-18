# Lovelace DAW — Sprint 371: Transpose curve audibility

Now that `|> volume(line { … })` and `|> pan(line { … })` are
audibly real (sprints 361, 369), `|> transpose(line { … })` is the
last pattern transform that took a number argument. This sprint
extends transpose the same way: extract the curve's breakpoints in
the native, evaluate per-event in the pattern transform, apply the
rounded semitone shift per note onset.

A user can now write `|> transpose(line { 0: 0, 4bars: 7 })` and have
a part ramp up a fifth over four bars. The runtime samples the curve
at each note's onset (per-onset, like volume / pan) and rounds to the
nearest integer semitone.

## Implementation

`src/vm/dispatch.rs`:
- `transpose()` native (~2735): detects `Value::Signal` arg, extracts
  the LineEnvelope's points via the `as_any()` downcast, stores them
  on the transform object as `semitones_points`. Static-int path
  unchanged (stores `semitones` as `Value::Int`).
- `apply_pattern_transform`'s `"transpose"` branch reads
  `semitones_points` when present, evaluates piecewise-linear at each
  event's onset (`offset` beats × `60/tempo` → seconds), rounds to
  the nearest int, and uses that as the per-note semitone shift. The
  static path still reads `semitones` as before.

## Verification

New test `transpose_curve_shifts_pitch_per_event`:
- Pattern: `r:2 >> A4:1/4` (note onset at beat 2).
- Curve: `line { 0: 0, 1bars: 7 }`. At beat 2 = 0.5 bars along the
  ramp, the curve reads 3.5 → rounds to 4 → A4 becomes C#5 (~554Hz).
- Asserts the rendered audio differs from the `transpose(0)`
  control (different waveform at the note onset).

Tests: 370 lovelace lib + 115 daw-backend pass (+1 new).

## Not done / follow-ups

- The transpose curve rounds to integer semitones. Lovelace's
  `Value::Pitch` carries `cents` too — could rotate the fractional
  part into cents instead of dropping it, giving smooth pitch
  ramps.
- Same per-onset sampling limit as volume/pan: held notes don't
  hear the transpose evolve during sustain. Audio-rate pitch
  modulation would be the proper fix (mod a pitch-shift node or
  the voice's frequency).
- No DAW UI yet to draw a transpose automation curve — the existing
  AutomationOverlay only knows about volume / pan / fx params. A
  follow-up sprint can add transpose to the curve-editor surface.
