# Lovelace DAW — Sprint 370: Pattern transforms preserve pan

Sprint 369 added per-event `pan: Option<f64>` to `PatternEvent` and
made the `pan` pattern-transform bake per-event pan from a curve.
But all the *other* pattern transforms (transpose, volume, humanize,
swing, quantize, fade_in, fade_out) emitted `pan: None` on their
output events — losing any per-event pan that had been baked
upstream.

Concretely, a chain like `|> pan(line { … }) |> volume(0.8)` would
have the pan curve evaluated and baked, then the volume transform
would discard it. This sprint fixes that propagation.

## Implementation

Every pattern transform's output that captures `pan` from the input
event now emits `pan: *pan` instead of `pan: None`. Twelve sites in
`src/vm/dispatch.rs` updated via targeted perl regex (each
transform's `PatternEvent::Note`/`Chord` output literal):

- transpose
- volume
- humanize (Note + Chord events through `events.push`)
- swing
- quantize
- fade_in / fade_out (share a single match arm)

Codegen sites (`MakeNote` / `MakeChord` opcodes that build events
from scratch) keep `pan: None` because no upstream event exists.
Test fixture literals keep `pan: None` too.

## Verification

- `pan_curve_actually_distributes_channels` still passes (sprint 369
  regression).
- All 370 lovelace lib tests + 114 daw-backend tests pass.
- Chain-preservation is structural — no new audio test needed; the
  field is propagated and the audio side already reads it.

## Not done / follow-ups

- The `pan` field in `PatternEvent` is *replaced* (not multiplied)
  when a later transform also runs `pan(curve)`. Two stacked
  `|> pan(c1) |> pan(c2)` will see only c2 — same as how the
  pre-sprint behaviour replaced the track-level scalar. Could
  switch to additive composition with clamping if the use case
  arises.
- Volume curve sampling is still per-onset; held notes don't hear
  the curve evolve during sustain. Same limitation noted from
  sprint 361. The proper fix is audio-rate modulation, which is
  out of scope for this propagation sprint.
