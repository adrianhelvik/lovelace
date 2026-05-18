# Lovelace DAW — Sprint 363: Fix line envelope Duration time literals (PL-000020)

Sprint 361 made `|> volume(line { … })` audibly real. Quickly after,
test investigation surfaced a second curve bug: time literals like
`1bars` or `1/4` inside `line { … }` collapsed to time 0.

`MakeLineEnvelope` was popping the time coord via
`as_float().unwrap_or(0.0)`. `Value::Duration` doesn't implement
`as_float`, so any Duration literal silently became 0. With both
breakpoints at time 0, the envelope evaluated to a constant — the
ramp / fade / swell shape was entirely lost.

## Fix

`src/vm/dispatch.rs` — `OpCode::MakeLineEnvelope`:

- Read the engine's tempo + time_sig once before the pop loop.
- For each time coord, try `as_float()` first; on `None`, fall back
  to `duration_to_seconds(tempo, time_sig)`. Value coords still use
  `as_float()` only — they're always numeric.

## Verification

New test `line_envelope_handles_bars_time_literal` in
`daw/src-tauri/src/session.rs`:

- Pattern: `r:2 >> A4:1/4` (note at beat 2 = mid-bar).
- Curve: `line { 0: 1.0, 1bars: 0.0 }`.
- The runtime evaluates the curve at the note's onset time
  (`2 beats × 60/120 = 1s = 0.5bars` along the ramp → value ≈ 0.5).
- Asserts `ramp_peak ∈ [0.2 × dry, 0.85 × dry]` — clearly attenuated
  vs dry, clearly not silent. Without the fix, the curve is constant
  at 0 (silent); without sprint 361's fix, the curve is ignored
  (matches dry).

All 112 daw-backend tests + 370 lovelace lib tests pass.

Issue tracker entry PL-000020 added and marked Done.

## Not done / follow-ups

- The value coord still uses `as_float().unwrap_or(0.0)` exclusively.
  A `line { 0: 0db, 1bars: -inf }` (Decibel values) might be useful
  for fader curves — `as_float` already covers `Value::Decibel`, so
  this works, but the user-visible semantics deserve a spec
  clarification.
- Similar Duration coercion gaps may exist in other opcodes that
  pop "time" values via `as_float` (`MakeCurveEnvelope`,
  `MakeStepEnvelope` if such exist). Audit pending.
- Held-note curve evaluation (sprint 361 note) is still per-onset
  only; a long note doesn't hear the curve evolve during its
  sustain. Audio-rate modulation is the proper fix.
