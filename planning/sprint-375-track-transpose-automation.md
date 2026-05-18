# Lovelace DAW — Sprint 375: Track transpose automation emit

The runtime accepts `|> transpose(line { … })` as of sprint 371. The
DAW's emit pipeline still only handled the static `track.transpose`
field. This sprint wires `track.automation.transpose` curves through
emit so a user-drawn transpose curve produces the runtime-audible
shape.

## Behaviour

When `track.automation.transpose` carries a curve (≥2 breakpoints),
the emit produces `|> transpose(line { 0: v0, b1bars: v1, … })` and
the static `track.transpose` is ignored. With no curve, the static
value emits as before (`|> transpose(N)` when non-zero).

This mirrors how `track.automation.volume` and `track.automation.pan`
have always worked.

## Implementation

`daw/src-tauri/src/session.rs`:
- The emit's transpose section now checks `t.automation.get("transpose")`
  first via the shared `automation_curve_lace` helper. Static path
  unchanged.
- New test `track_transpose_curve_emits_line_envelope`: sets both
  static (5) and curve (0→12 over 8 beats), asserts the emit
  contains `|> transpose(line {` and *not* `|> transpose(5)`.

Tests: 116 daw-backend (was 115; one new) + 370 lovelace lib pass.

## Not done / follow-ups

- The DAW UI's AutomationOverlay still doesn't list transpose as an
  automatable param. Adding a track-level "Automate transpose" entry
  to the track-header context menu would expose this end-to-end. The
  emit path lands first so any tool emitting transpose curves (lace
  authoring, scripts) can already produce them.
- Same story for swing / quantize automation (curves work at the
  runtime, no DAW emit path yet).
- Per-clip transpose still emits at note-bake time (not via a
  `|> transpose(N)` track transform), so this curve fix doesn't
  affect clip-level transpose.
