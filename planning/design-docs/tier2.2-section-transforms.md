# Tier 2.2 — Section-level transforms with per-section values

Status: implemented (DAW sprint 514). Severity: **high**. Effort: M–L ("rethink
section storage"). Part of the `lossless-shared-model` arc (Tier 2.2).

## Problem

A `.lace` `section` applies per-section transforms to a track ref:

```
section dnb_drop {
  stack_track |> pan(-0.08)
  hats_d_track |> pan(0.20)
}
section dnb_belt_section {
  stack_track |> pan(-0.08)
  hats_d_track |> pan(0.20)
}
```

(`examples/sketches/05_switchback.lace`.) A track can be panned/levelled
differently in the chorus than in the verse — that *is* per-section mixing
intent.

The importer's `apply_section_transform` was **first-win**: the FIRST section's
pan/volume/transpose/swing for a track was written onto the `Track`, and every
later section's different value was silently dropped — "the chorus inherits the
verse's pan." For switchback the values happen to be equal across the two DnB
sections, but the *model could not represent a difference*, and the transforms
also bled onto the track default so they couldn't be scoped to "only the DnB
half" (the ballad sections never reference `stack_track`/`hats_d_track`, yet a
track default pan would apply for the whole song extent — including any later
re-introduction).

## The keystone insight: a section is metadata over the flat timeline

The DAW arrangement is a **flat timeline of clips at bar positions** — the UI's
source of truth. It MUST NOT become a section tree. So sections are added as a
**metadata layer**:

- A `Section` is `name + (start_bar, length_bars) + per-track transform
  overrides keyed by track id`. The clips stay flat exactly as today; the
  section only records "in bars `[start, start+len)`, track `T` has `pan=p`,
  `volume=v`, `transpose=k`, `swing=s`".
- `Track.pan` / `volume` / `transpose` / `swing` remain the **track-level
  defaults** (used where no section overrides). A `SectionTransforms` field is
  `Option`: `None` = "no override here, use the track default."

This composes cleanly with Tier 2.1, because a **tempo segment and a section are
both bar ranges**. The Tier 2.1 emitter already partitions the timeline at
tempo-change bars and emits one `section seg_<k>` per segment with each track's
pan/volume/transpose/swing folded onto its section line. Per-section transforms
generalise that: the timeline is partitioned at the **union** of section
boundaries and tempo-change boundaries, and within each segment a track's
pan/volume/transpose/swing is resolved as `section_override ?? track_default`.

## Model

```rust
pub struct Session {
    …
    #[serde(default)]
    pub sections: Vec<Section>,
}

/// A named region of the arrangement (metadata over the flat clip timeline).
pub struct Section {
    pub name: String,
    pub start_bar: f64,     // 0-based, matches Clip.start_bars / TempoChange.bar
    pub length_bars: f64,
    /// Per-track transform overrides, keyed by Track.id. A track absent from
    /// the map (or with all-None fields) uses its track-level defaults here.
    #[serde(default)]
    pub track_overrides: std::collections::HashMap<u32, SectionTransforms>,
}

/// Per-section overrides of a track's mix transforms. `None` = no override,
/// fall back to the Track-level default for this section's bar range.
pub struct SectionTransforms {
    #[serde(default)] pub pan: Option<f64>,
    #[serde(default)] pub volume: Option<f64>,
    #[serde(default)] pub transpose: Option<i32>,
    #[serde(default)] pub swing: Option<f64>,
}
```

- `#[serde(default)]` ⇒ older `.lvld` files (no `sections`) load with an empty
  vec, exactly the pre-2.2 behaviour.
- `Section.start_bar` is 0-based to match `Clip.start_bars`, `Marker.bar`,
  `TempoChange.bar`.
- Keyed by `Track.id` (not name) so overrides survive a rename and match how the
  rest of the model references tracks.

### Why not store transforms on the clip?

A clip is a piece of musical content placed on the timeline; the same pattern
instance can be reused (Tier 1.1). A `pan` belongs to *where the track plays in
this section*, not to the content — two sections that reuse the same pattern can
pan it differently. Putting the override on the section keeps the clip/pattern
reuse model intact and matches the `.lace` grammar (`section { track |> pan }`).

## Composition with Tier 2.1 tempo segments (no duplication)

`tempo_changes` stays a flat sidecar timeline on `Session`, deliberately
independent of `sections` (as Tier 2.1's design doc anticipated: "a `TempoChange`
is naturally a property of a section boundary … for now `tempo_changes` is a
flat sidecar … so 2.2 can later subsume it without a data migration"). Tier 2.2
does **not** subsume it — it *reconciles at emit time*:

- The emitter computes its segment boundaries as the **sorted union** of:
  - `0` and `max_bars` (always),
  - every in-range `tempo_changes[i].bar`,
  - every in-range `Section.start_bar` (and the `start+length` end).
- Each emitted `section seg_<k>` carries the `ctx tempo`/`ctx time` in force at
  its start (from `tempo_changes`, unchanged from Tier 2.1) AND, per track, the
  pan/volume/transpose/swing resolved for that bar range (the Tier 2.2 layer:
  the override from whichever `Section` covers the segment, else the track
  default).

So a tempo boundary that falls inside a section, or a section boundary that
falls inside a tempo segment, simply produces an extra split — the two concerns
never fight, and neither is duplicated in storage.

### When are emitted segments needed at all?

Three trigger conditions now drive the **segmented** emit path (previously only
the first):

1. `!tempo_changes.is_empty()` (Tier 2.1), OR
2. any `Section` carries a non-empty `track_overrides` whose values *differ from
   the track defaults* (Tier 2.2) — i.e. there's a real per-section transform to
   honour.

When neither holds, the single-section `section main` path is taken unchanged —
so a session with no per-section transforms and no tempo changes round-trips
**byte-for-byte** as before (the legacy + Tier 1.1 reuse paths are untouched).

## Composition with Tier 1.1 pattern reuse

The reuse path (one `track t_<id>` playing a `>>`-sequence of shared patterns)
only runs in the **single-section** emitter. The moment per-section transforms
(or tempo changes) force the segmented path, every track falls back to the
per-segment lane emission (each segment slices the track's events to its bar
window and emits its own pattern/track). This is the same fallback Tier 2.1
already documented ("a pattern instance that straddles a … boundary can't be a
single shared-pattern reference"). Note placement is unaffected: a segment slice
is a clean partition of the track's events by absolute bar, re-based to the
segment start — bar boundaries never move.

## Importer

`lace_import.rs` Pass 3 already walks the song order computing each section's
`current_bars` start and its `section_length_bars`. The changes:

1. For each section, build a `Section { name, start_bar: current_bars,
   length_bars: section_length_bars, track_overrides }`.
2. For each track ref in the section, capture its `|> pan/volume/transpose`
   transforms (from the already-extracted `split_track_ref` output) into a
   `SectionTransforms` under that track's id. (`swing` continues to flow through
   the Tier 1.4 per-track path AND is recorded as a section override when it
   differs — but in practice swing is uniform per track, so the track default
   carries it.)
3. **Stop collapsing.** `apply_section_transform` no longer mutates the track
   first-win. Instead, the *first* section a track appears in still seeds the
   `Track`-level default (so a track panned identically everywhere keeps a clean
   default and the common case emits no per-section override), but every section
   records its own override, and a section whose value DIFFERS from the seeded
   default is retained verbatim in `track_overrides`.
4. Section bookkeeping is skipped for the bare round-tripped reuse form only
   when there are genuinely no transforms (so a UI-authored or transform-free
   file keeps `sections` empty and stays on the byte-identical path).

## Emitter

`session.rs`. The single-section `emit` is unchanged. The segmented emitter
(`emit_segmented`) is generalised:

- Boundaries = union of tempo-change bars AND section boundaries (start + end).
- Per segment, per track, resolve `(pan, volume, transpose, swing)` by finding
  the `Section` covering the segment's start bar and reading its override for
  that track id; absent → the `Track` default. The resolved values fold onto the
  segment's section line exactly as Tier 2.1 already folds the track defaults.
- Emitted section names: when sections are authored we emit the **section's own
  name** (sanitised to a valid ident, deduped if a section is split) instead of
  `seg_<k>`, so a round trip keeps `dnb_drop` etc. (Phase-0-style identifier
  preservation). A tempo-only split with no authored section falls back to
  `seg_<k>` as before.

## Round-trip evidence (switchback)

- Import captures four sections; `dnb_drop` and `dnb_belt_section` each record
  `track_overrides` with `stack_track → pan(-0.08)` and `hats_d_track →
  pan(0.20)`; the ballad sections record no pan overrides.
- The track defaults for `stack_track` / `hats_d_track` stay un-panned (0.0) —
  the pan lives in the DnB sections only, NOT bled onto the whole-song default.
- Emit produces the DnB-segment section lines carrying `|> pan(-0.08)` /
  `|> pan(0.20)` while the ballad-segment lines carry none.
- Re-import reconstructs the same per-section overrides; the differing pan is
  retained per section, never collapsed.

## What the frontend (TS) needs (out of scope here, enumerated)

- A read of `session.sections` to draw section regions on the arrangement ruler
  (each at `start_bar`, `length_bars`, with `name`).
- A per-section mixer overlay: when a section is selected, show each track's
  effective pan/volume/transpose/swing (override ?? default) and let the user
  set/clear an override (writing into `Section.track_overrides[track_id]`).
- Edit gestures: rename a section, drag its boundaries (keep `start_bar` sorted,
  non-overlapping), add/remove a section, set/clear a per-track override.
- The arranger already maps bar→pixel; sections are pure overlay metadata, so no
  change to clip layout or the existing tempo-lane work — sections and tempo
  markers are independent bar-range overlays that the emitter reconciles.
