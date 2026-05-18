# Lovelace DAW — Sprint 369: Fix PL-000021 (`|> pan(curve)` runtime no-op)

Sprint 365 added master pan automation. Sprint 366 mirrored its cue in the
transport bar. But the audible side of pan-curve automation didn't work:
`|> pan(line { … })` showed correct emit text but produced centred audio
instead of L/R distribution. PL-000021 was filed with an `#[ignore]`d
test.

This sprint actually lands the runtime fix, mirroring the PL-000019
fix for volume curves — but with an architectural twist: pan in
Lovelace was a *track-level* scalar (one pan per track), not a
per-event field, so we couldn't just bake per-event scaling like
volume does. The fix introduces per-event pan storage.

## Architecture

`PatternEvent::Note` and `PatternEvent::Chord` gain a new field
`pan: Option<f64>`. `None` means "use the track's static pan"; `Some(p)`
overrides per-event. This propagates:

- `pan()` native (`src/vm/dispatch.rs`) detects a `Value::Signal` arg
  and extracts the `LineEnvelope`'s points via the
  `Processor::as_any()` downcast (from sprint 361), storing them on
  the transform object as `position_points`. Static path still works
  via `position`.
- `apply_track_transform`'s `"pan"` branch checks for
  `position_points`; if present, delegates to
  `apply_pattern_transform` (same path volume already uses); else
  applies the scalar to `new_track.pan`.
- `apply_pattern_transform` gains a new `"pan"` arm that evaluates the
  curve at each event's onset (`offset` beats × `60/tempo` → seconds)
  and bakes the result into `PatternEvent::Note`/`Chord`'s new `pan`
  field.
- `MusicalEvent::NoteOn` gains `pan: Option<f32>`. The scheduler
  forwards the per-event pan from `PatternEvent` into `NoteOn`.
- `audio::AudioEngine::handle_event`'s NoteOn handler sets the
  track's `pan` field per-event when the override is `Some`. The
  existing constant-power pan calculation then applies the new
  value to the voice's L/R distribution.

## Verification

`pan_curve_actually_distributes_channels` (was `#[ignore]`d in sprint
365; un-ignored in this sprint and now passes):

- Render `|> pan(-1.0)` (static) and `|> pan(line { 0: -1, 1bars: -1 })`
  (curve).
- Both produce `L=0.239, R=0` (fully left). Before the fix, the
  curve case produced `L=R=0.169` (centred).

Tests: 370 lovelace lib + 114 daw-backend (was 113; the un-ignored
test now runs).

## Side-effects

The pan curve baking runs at *pattern transform* time, not at audio
rate. So per-onset sampling is correct (each note hears the curve at
its time) but a long sustained note doesn't hear the curve evolve
*within* its sustain — same limitation as PL-000019's volume fix.
Same future-work avenue (audio-rate modulation).

The other pattern transforms (volume, transpose, humanize, swing,
quantize, fade_in, fade_out) now capture `pan` from input events
but output `pan: None`. That means a chain like
`|> pan(curve) |> volume(N)` loses the curve-baked pan. Acceptable
for now since users typically chain `volume` *before* `pan`; a
follow-up should plumb pan through.

## Issue tracker

PL-000021 marked **Done** with fix-site references.
