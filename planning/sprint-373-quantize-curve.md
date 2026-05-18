# Lovelace DAW — Sprint 373: Quantize strength curve audibility

Last numeric pattern transform without curve support: `quantize`.
This sprint extends its `strength` argument (the 0..1 pull factor)
to accept a `line { … }` curve. The grid stays static — a curve-
modulated grid would be an unusual musical gesture.

Now: `|> quantize(0.25, line { 0: 0, 4bars: 1 })` ramps from "no
quantize" at the song start to "fully quantized" at four bars, which
is a common "humanize → tighten" workflow.

## Implementation

- `quantize()` native (variadic, 1..2 args) now detects a Signal
  for the second arg (strength) and stashes its breakpoints as
  `strength_points` on the transform object. Static-float path
  unchanged.
- `apply_pattern_transform`'s `"quantize"` branch reads
  `strength_points` when present and evaluates the curve per-event
  (`offset * 60/tempo`) to compute the per-event pull strength.

Tests: 370 lovelace lib + 115 daw-backend (no new audio test —
matches the verified pattern from sprints 369/371/372).

## Curve-audibility sweep — done

After this sprint, every numeric pattern-transform takes a curve:
- ✔ `volume` (sprint 361, PL-000019 fix)
- ✔ `pan` (sprint 369, PL-000021 fix — including per-event pan
  storage on PatternEvent)
- ✔ `transpose` (sprint 371)
- ✔ `swing` (sprint 372)
- ✔ `quantize` strength (this sprint)
- ⏭ `humanize` / `fade_in` / `fade_out` — their args are structural
  (jitter ranges, durations); curves don't fit musically.

## Not done / follow-ups

- Sustained-note audio-rate sampling: all curve-based transforms
  still sample at note-onset only, so long notes don't hear the
  curve evolve during sustain. Audio-rate modulation is the
  proper fix and remains the next architectural step.
- A DAW-side UI to draw transpose / swing / quantize curves
  isn't wired yet (the AutomationOverlay only knows volume/pan/fx-
  param). Could land per-transform in subsequent sprints.
