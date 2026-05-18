# Lovelace DAW — Sprint 365: Master pan automation

Sprint 362 landed master volume automation end-to-end after the PL-000019
runtime fix. This sprint mirrors the same machinery for master pan:
`Session.master_automation["pan"]` curve folds into every track's pan
transform, ⌇ button on the master strip's pan slider, floating panel
extended to handle the `pan` view key.

## Behaviour

- Click the ⌇ button next to the master pan readout on the master
  strip. If no curve exists, a flat 2-point curve seeds at the
  current `master_pan`; the floating master-automation panel opens
  scoped to pan (range −1..1).
- The master pan slider dims to `opacity-40` while automated; the
  readout flips to `auto` in accent-bright.
- Emit composition rules:
  - Track has its own pan curve, no master curve → emit track curve +
    static `master_pan` offset on each breakpoint.
  - Track has its own pan curve AND master has a pan curve →
    evaluate the master curve at each track breakpoint beat, sum the
    values (clamped to [-1, 1]), emit a single combined envelope.
  - No track pan curve, master has a pan curve → emit the master
    curve as the track's pan envelope, with `t.pan` added to each
    breakpoint.
  - No curves either side → existing static `t.pan + master_pan`
    fold.

## Implementation

`daw/src-tauri/src/session.rs`:
- New helper `eval_breakpoints(points, beat) -> f64` — piecewise-
  linear lookup on a sorted AutoPoint list; matches the runtime's
  `LineEnvelope::interpolate` semantics. Used by the combined-curve
  emit path.
- `pan_transform` emit refactor handles the four cases above. The
  static `master_pan` is set to 0 when a curve is present (the
  curve takes over).
- New test `master_pan_automation_emits_per_track_pan_curve` asserts
  the emit shape (every track gets `|> pan(line { … })` when a
  master pan curve is set).

`daw/src/types.ts`:
- Same `Session.master_automation` map already covers "pan" via the
  `Record<string, AutoPoint[]>` shape from sprint 362.

`daw/src/App.tsx`:
- New `handleAutomateMasterPan` + `handleSetMasterPanCurve` mirroring
  the volume helpers.
- Floating master automation panel now branches on
  `master_automation_view === "pan"` vs `"volume"` to pick the
  right range, points, and onChange handler.

`daw/src/components/Mixer.tsx`:
- Two new props `masterPanAutomated`, `onAutomateMasterPan`.
- Master pan slider now grows the ⌇ button beside the L/R readout,
  with the auto-dim treatment matching sprint 362's volume slider.

Backend tests: 113 passed (one new — `master_pan_automation_emits_per_track_pan_curve`).

## Not done / follow-ups

- `|> pan(line { … })` audibility at runtime hasn't been verified
  the way PL-000019 verified volume curves. The pan native at
  `dispatch.rs:2824` uses the same `as_float().unwrap_or(0.0)`
  pattern and the track-level pan transform applies a scalar to
  `new_track.pan`. So pan curves likely suffer the same silent
  no-op bug — the emit composition works (the lace text is correct)
  but the audio runtime may not honour the curve. Filing as
  PL-000021 in the next sprint and applying the same downcast fix.
- Transport-bar mirror for master pan auto cue (sprint 364
  equivalent for pan) is still open.
