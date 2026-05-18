# Lovelace DAW — Sprint 359: Master pan control

The master strip had volume, FX rack, FX bypass, FX presets, mute, and
FX automation — but no stereo balance. Both Ableton and Bitwig expose
master pan on the master strip, and a real mixing workflow occasionally
needs a slight L/R balance correction at the bus stage (the mix sounded
fine on headphones but skews left on the room monitor → nudge master
pan +0.1 R). This sprint adds it.

## Behaviour

- New pan slider on the master strip, below the volume readout and
  above the FX/M-action chip stack. Same shape as the per-track pan
  slider (range −1..1, double-click / right-click resets to centre).
- The pan readout below the slider shows `L42 / C / R37` (same format
  the per-track strip uses).
- Emit: `master_pan` folds **additively** into every track's emitted
  `|> pan(…)` transform — clamped to [-1, 1] per breakpoint when the
  track has a pan automation curve. Master_pan = 0 keeps the emit
  unchanged from before (no spurious `|> pan(0)` transforms).

## Implementation

`daw/src-tauri/src/session.rs`:
- New `Session.master_pan: f64` with `#[serde(default)]` (defaults
  to 0). Folded into the emit's `pan_transform`: when the track has
  a curve, every breakpoint's value gets `+master_pan` and clamps
  to [-1, 1]; with no curve, `eff_pan = clamp(t.pan + master_pan,
  -1, 1)` controls whether a `|> pan(eff_pan)` is emitted.
- New test `master_pan_folds_into_every_track_pan` asserts the
  emit shape both at +0.5 (pan transform appears) and at 0
  (no spurious transform).
- Sibling `master_pan: 0.0,` appended after every
  `master_volume: 1.0,` struct-literal across `session.rs` /
  `lace_import.rs` / `midi.rs` / `project.rs`.

`daw/src/types.ts`:
- `Session.master_pan?: number`.

`daw/src/components/Mixer.tsx`:
- Two new props: `masterPan`, `onChangeMasterPan`.
- New pan slider div on the master strip with the same UX patterns
  as the per-track pan (dbl-click / right-click to centre).

`daw/src/App.tsx`:
- Wires the two new props at the Mixer call site.

Backend tests: 109 passed (one new — `master_pan_folds_into_every_track_pan`).

## Not done / follow-ups

- Master pan can't be automated yet — the curve composition would
  need the same fold-in logic as master_volume_automation (blocked
  on PL-000019 for the volume case; pan curves *do* work at runtime
  because `pan()` reads a Float and emits a graph node only when
  a curve is present, but the codegen for `|> pan(line { … })`
  still has the same runtime path issue).
- No transport-bar mirror for master pan yet (volume has one, mute
  has the muted pill, but no pan widget). Could fit alongside the
  meter / master volume strip.
- No "swap L/R" gesture; the user can flip the slider but a one-
  click swap would be useful.
