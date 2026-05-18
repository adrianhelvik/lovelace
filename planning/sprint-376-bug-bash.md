# Sprint 376 — Bug bash

Three verified bugs from a code-level audit, fixed in one batch. The
per-event pan limitation (PL-000022) was the fourth finding but needs an
architectural change (per-voice pan plumbing) and is deferred.

## PL-000023 — Master FX chain shared state across L/R

`AudioEngine::process` ran the master FX chain twice per block — once on
`track_mix_left_buffer`, once on `track_mix_right_buffer` — using the
same `Vec<Box<dyn Processor>>`. Stateful FX (delay, reverb, compressor,
limiter) advance internal state on `process()`, so the L pass wrote into
the same delay-line / envelope detector / etc. that the R pass then read
from. Two observable effects: (1) delay-line writes from L leaked into
R, (2) time-based state advanced at 2× the real sample rate.

**Fix.** `set_master_effects()` now clones the chain into a parallel
`master_effects_right` (via `Processor::clone_processor`). The stereo
branch of `process()` runs the L chain on the L buffer and the R chain
on the R buffer independently. If any FX in the chain returns `None`
from `clone_processor`, the right chain is left empty and the engine
falls back to sharing the L chain — same as before, no regression.

**Test.** `test_master_fx_stateful_chain_isolates_left_from_right`:
hard-left panned source through a 0.25s master delay. R peak now <10% of
L (pre-fix R picked up L's delay tap via shared state).

## PL-000024 — `curve { … }` envelopes silently ignored in pattern transforms

The pattern-transform natives (`volume`, `pan`, `transpose`, `swing`,
`quantize`) extract a curve's breakpoints by downcasting the
`Value::Signal` arg to `LineEnvelope`. That worked for `line { … }` but
fell through silently for `curve(easing) { … }` because (1) the natives
didn't try the `CurveEnvelope` downcast and (2) `CurveEnvelope` didn't
override `as_any()` so the downcast couldn't succeed even if attempted.

**Fix.** `CurveEnvelope` now overrides `as_any()` + `points()` to mirror
`LineEnvelope`. New `VM::extract_envelope_points` helper downcasts to
either envelope type. All five native bodies refactored to use it
(~150 LoC removed; behaviour for `line { … }` unchanged).

**Test.** `test_curve_envelope_works_in_volume_transform` — `volume(curve
("linear") { 0: 0.25, 1bars: 0.25 })` now attenuates by ~4× the same as
the `line { … }` form. Pre-fix the curve render matched the dry render.

## DAW locked/group destination guards

Three frontend handlers in `daw/src/App.tsx` accepted clip drops on
tracks that should refuse them:

- `handleClipMoveEnd` cross-track drag skipped folder rows (`is_group`)
  but not `locked` rows. Dragging a clip onto a locked track silently
  succeeded.
- `handlePasteClips` (⌘V at playhead) and `handlePasteClipsAt`
  (right-click empty lane → Paste here) didn't check the destination
  for either flag, so clips could land on folder headers (which emit no
  audio) or locked tracks (violating the lock contract).

**Fix.** Cross-track drag now skips both flags when searching for an
eligible row, and falls through to the next eligible row in the drag
direction. Paste-at-playhead silently skips ineligible per-clip
destinations (preserves the partial paste). Paste-at-anchor refuses
outright when the user explicitly clicked an ineligible row.

## Sprint reflection

- `extract_envelope_points` is a small, well-typed helper that
  collapsed five copies of the same code. Sprint 374 already DRYed the
  consumer side; the producer side stayed dup'd until this sprint
  surfaced the bug that motivated it.
- The PL-000023 fix is "best effort": if a future master-bus FX
  doesn't implement `clone_processor`, the engine falls back to the
  shared-state bug. All shipping FX implement it, but a hardening
  follow-up could refuse `set_master_effects` if any clone fails and
  surface an error rather than silently degrade.
- PL-000022 (per-event pan mutates track state) wasn't fixed because
  it needs per-voice pan in the scheduler / voice mixer — a meaningful
  refactor that deserves its own sprint with focused thinking about
  whether to ship a stereo voice mixer (Lovelace is mono-per-voice
  today) or store pan on the Voice and apply at the track-buffer
  level via a different mechanism.
- Frontend changes weren't verified through dev-browser this sprint —
  the surface is small and the TS compile + code reading caught the
  shape. Worth a quick visual pass next session to confirm the
  fallthrough drag behaviour feels right.
