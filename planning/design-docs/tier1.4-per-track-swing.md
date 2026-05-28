# Tier 1.4 — Per-track swing (implementation design)

> Status: implemented in DAW sprint 512. Builds on Phase 0 + Tier 1.1.
> Frontend per-track swing control is **out of scope**; closing section
> enumerates what it needs.

## Problem

Swing was global only. The importer lifted the **first** `|> swing(N)` it saw
onto `Session.swing` (`extract_swing` / `session_swing`) and the emitter wrote
that one value onto **every** track. A file where only one track swings — e.g.
`05_switchback.lace`, where `hats_d_track` plays `… |> swing(0.16)` and every
other track plays straight — round-tripped with all tracks swung at 0.16. The
per-track groove distinction was lost.

## Language finding (verified)

Lovelace has **no global-swing construct**. `swing` only ever appears as a
per-track transform — either inside the track's `plays` expression
(`plays (pat |> swing(0.16))`, the sketch form) or piped onto a section's track
reference (`hats_track |> swing(0.16)`, the form our emitter writes). So:

- there is nothing in the language that *is* a song-wide swing; the global was a
  DAW invention that collapsed N per-track values into one;
- the lossless model is **per-track**, with the DAW global kept only as an
  optional convenience default.

## Where it belongs: track, not pattern

The doc offered "track or pattern". **Track**, because:

- the emit model is per-track (each track is a section line; swing is a
  transform on that line) — per-track swing maps 1:1 onto an emit unit;
- a pattern is *shared* across tracks/sections (Tier 1.1); swing is a groove
  property of how a track *plays*, not of the note content, so putting it on the
  shared `Pattern` would force every reuse to swing identically (wrong);
- it matches every other per-track groove control (pan/volume/transpose/delay).

## Model

```rust
#[serde(default)]
pub swing: Option<f64>, // on Track
```

- `None` ⇒ inherit `Session.swing` (the global default, kept for UI convenience
  and back-compat — e.g. a "swing the whole song" slider).
- `Some(n)` ⇒ this track swings by `n`, overriding the global.
- `Session.swing` is **0 on import** (no global-swing construct exists), so a
  straight track emits no swing and a swung track carries its own value.
- `#[serde(default)]` ⇒ older `.lvld` projects load with `None` everywhere
  (every track inherits the global, reproducing the pre-1.4 behaviour exactly).

## Importer

Two entry points, because swing arrives in two source shapes:

1. **Pattern-level** (`plays (pat |> swing(n))`, the sketches): captured by the
   existing `extract_swing` on the segment's `pattern_xforms`, recorded into a
   `track_swing: HashMap<name, f64>` and applied to `Track.swing` after the
   section walk. The global `Session.swing` is **no longer** lifted from it.
2. **Section-level** (`track_ref |> swing(n)`, our emitter's output): handled by
   a new `swing` arm in `apply_section_transform`, which sets `Track.swing`
   directly (first-wins). This is what makes the round trip close.

## Emitter

Both emit paths (single-section + segmented) compute
`t.swing.unwrap_or(self.swing)` and emit `|> swing(value)` only when the
effective value is non-zero — so `None` inherits the global, `Some(0.0)` is
explicit-straight (no transform), and `Some(n>0)` overrides.

## Round-trip / harness

- `per_track_swing_is_preserved_not_collapsed_to_global` (importer): switchback
  imports with `Session.swing == 0`, `hats_d_track.swing == Some(0.16)`, every
  other track `None`; emit + reparse + re-import keeps the swing localised
  (swing does not leak onto the straight tracks).
- `per_track_swing_overrides_global` (emitter): `Some` overrides, `None`
  inherits, `Some(0.0)` emits nothing.

## Consequences

- Enables: real per-track groove; the frontend can expose a swing knob per
  track with an "inherit global" default.
- Backward compatible: `Option<f64>` `#[serde(default)]`; the global still works
  for sessions that want one swing everywhere.
- Note: the swung track may fan into voice lanes on emit (legacy lane path), so
  its track *name* can change on re-import; the swing value is preserved on each
  emitted lane, which is what matters for playback.

## What the frontend needs

- A per-track swing control (slider 0..1) with a tri-state default: empty =
  "inherit global", set = override. Writes `Track.swing = None | Some(n)`.
- Keep the existing global-swing control bound to `Session.swing` as the
  inherited default.
