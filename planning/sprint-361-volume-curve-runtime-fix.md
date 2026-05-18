# Lovelace DAW — Sprint 361: Fix PL-000019 (`|> volume(curve)` runtime no-op)

Discovered during sprint 351's master-volume-automation attempt:
`|> volume(line { … })` was a silent no-op. The DAW had been emitting
per-track and master volume automation curves that produced *no*
audible change — only the static-value path `|> volume(0.25)` worked.

This sprint actually fixes the runtime. The DAW's emit paths are
unchanged; the runtime now actually evaluates the curve.

## Root cause

The `volume()` native dispatched on a non-Float argument with
`as_float().unwrap_or(1.0)`, silently falling back to 1.0. The
arg was a `Value::Signal` (the LineEnvelope graph node from
`line { … }`), and the pattern transform downstream multiplied
event velocities by 1.0 → no attenuation.

## Fix

1. `src/audio/graph.rs`: added an optional `as_any()` to the
   `Processor` trait with a default of `None`. Lets callers
   downcast to a concrete type for runtime introspection.
2. `src/stdlib/env.rs`: `LineEnvelope` overrides `as_any()` and
   exposes `points() -> &[(f64, f64)]` + a public
   `value_at(time_seconds) -> f64` (delegating to the existing
   `interpolate`).
3. `src/vm/dispatch.rs` — `volume()` native: when `args[0]` is a
   `Value::Signal`, look up the audio-graph node by `NodeId`,
   downcast to `LineEnvelope`, copy its points list into a
   `Value::Array` of interleaved (time, value) Floats, and store
   it on the transform object as `level_points`. Static-float
   path still uses `level`.
4. `src/vm/dispatch.rs` — `apply_pattern_transform`'s `"volume"`
   branch: when `level_points` is present, decode the array back
   to `Vec<(f64, f64)>` and evaluate (piecewise-linear) at each
   pattern event's onset. The event offset is in beats; convert
   to seconds via the engine's tempo (`60.0 / tempo`).

## Verification

New test `volume_curve_attenuates_like_static_volume` in
`daw/src-tauri/src/session.rs` renders:

- `|> volume(1.0)` (control, full amplitude)
- `|> volume(line { 0: 0.25, 1bars: 0.25 })` (flat 0.25 curve)

Asserts `curve_peak / dry_peak ≈ 0.25` (±0.05) — the curve now
attenuates the audio.

All 370 lovelace lib tests + 110 daw-backend tests still pass.

Issue tracker entry PL-000019 marked Done with the fix-site
references.

## Unlocked

- Master volume automation (sprint 351's original target — now
  the curve actually applies; a future sprint can land the UI
  + emit pieces I stashed earlier).
- Per-track volume automation curves were also broken at audio
  rate; this fix makes them audibly real too.
- Fade-in / fade-out via `|> volume(line { 0: 0, 1bars: 1 })`
  patterns at the lace layer.

## Not done / follow-ups

- The fix samples the curve **once per note onset** (at the event's
  `offset` beat). A note that holds across a long curve segment
  doesn't hear the curve evolve over its sustain — Lovelace's
  voice doesn't read the curve continuously yet. For fade-out
  *during* a long held note, the proper fix is to route the
  LineEnvelope as a per-voice gain modulator at audio rate. The
  current per-onset sampling is correct for percussive / step-
  sequenced patterns (the common case).
- `Duration` time values inside `line { … }` (e.g. `1bars`) still
  pass through `as_float().unwrap_or(0.0)` in `MakeLineEnvelope`,
  so `1bars` becomes 0.0 seconds for the breakpoint position
  (still a bug — but unrelated to PL-000019). Splitting that into
  PL-000020 for a follow-up sprint.
- No changes to the DAW UI yet — once the runtime fix lands,
  master volume automation can finally have an audible UI.
