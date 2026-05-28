# Tier 1.2 — Per-note attributes beyond velocity (implementation design)

> Status: implemented in DAW sprint 511. Builds on Phase 0 + Tier 1.1. Frontend
> UI for editing arbitrary note attributes is **out of scope**; the closing
> section enumerates what the frontend needs.

## Problem

A `.lace` note may carry `(name: value, …)` attributes. The importer kept only
`velocity` (`note_velocity` / `chord_velocity` in `lace_import.rs`) and dropped
every other attribute. So a note authored as `F1:1/8(dirt: 0.3)` (real, in
`examples/electronic/track.lace`) imported as a plain `F1` and the `dirt`
intent vanished on the very first round trip.

## Language finding (verified, not assumed)

What the `.lace` toolchain actually does with note attributes:

- **Parser** (`src/parser/mod.rs::parse_note_attributes`): accepts an
  *arbitrary* list of `ident: expr` pairs after a note/chord. Any name parses.
- **HIR lowering** (`src/hir/lower.rs`): pulls `velocity` into its own field and
  keeps **all other** attributes in a generic `attributes: HashMap` on the note.
- **Codegen** (`src/codegen/emit.rs`): of the lowered attribute map it only
  reads **`pan`** (per-note stereo override); `velocity` is its own path.
- **VM** (`src/vm/dispatch.rs`): honours `velocity` and `pan` on a note object.

So the genuinely *runtime-honoured* per-note attributes are `velocity` and
`pan`. Everything else (e.g. `dirt`) is parsed and lowered but **silently
ignored at render time** — it is authored intent / forward-compat metadata. The
language has no fixed enum of note attributes: the set is open.

**Consequence for the DAW:** the lossless thing to do is *preserve every
attribute the author wrote*, not first-class a hand-picked few. Velocity already
has a typed field (load-bearing for gain/fade/MIDI). Every other numeric
attribute — `pan`, `dirt`, and anything a future Lovelace version honours —
belongs in an open map that round-trips verbatim. This mirrors the Phase-0
"preserve, don't drop" keystone at the note granularity.

## Model

`Note` gains:

```rust
#[serde(default)]
pub attributes: std::collections::BTreeMap<String, f64>,
```

- `velocity` stays its own typed `f32` field (unchanged) — it scales gain/fades
  and maps to MIDI velocity, so it is not "just another attribute".
- `attributes` holds every **non-velocity numeric** attribute, keyed by name.
- `BTreeMap` (not `HashMap`) so emit order is deterministic → stable round trips
  and stable golden tests.
- `#[serde(default)]` → older `.lvld` projects load with an empty map.

Non-numeric attribute *values* (the parser allows arbitrary expressions; none
occur in the corpus) are skipped on import — they'd need the Phase-0
preserved-region machinery and are out of scope here.

## Importer

`note_attributes(&attrs)` collects every numeric `(name: value)` pair except
`velocity` into the `BTreeMap`. It is called wherever a `NoteEvent` is built
(plain note, chord — every chord pitch shares the chord's attributes —, and the
`PatternRef` expansion copies them). The map flows through `NoteEvent` into both
the shared `Pattern.notes` (Tier 1.1) and the per-clip note cache.

## Emitter

A single helper, `note_attribute_suffix(velocity, attributes)`, renders the
combined `(velocity: …, name: …, …)` list (velocity first, only when non-default
0.8; then the BTreeMap entries in key order). Both emit paths use it:

- shared-pattern path: `note_or_chord_token` (chord grouping now keys on the
  attribute map too, so two notes that share start/length/velocity but differ in
  attributes are *not* merged into one chord token);
- legacy lane path: `lane_pattern_body`, via a new attribute-aware
  `clip_note_events_attr` (the MIDI exporter keeps the leaner `clip_note_events`
  4-tuple — it has no use for `dirt`).

## Round-trip / harness

`note_attributes_survive_import_emit_reparse` (importer test) +
`note_attributes_emit_alongside_velocity_and_parse` (emitter test): a note with
a non-velocity attribute (`dirt`) survives import → emit → reparse → re-import
intact, and `velocity` stays out of the attribute map. The existing golden
harness stays green (attribute-free corpus notes emit byte-for-byte as before,
because an empty map yields an empty suffix).

## Consequences

- Enables: lossless preservation of authored per-note metadata (`pan`, `dirt`,
  future runtime-honoured attributes) and the frontend can expose them.
- Backward compatible: `attributes` is `#[serde(default)]`; an empty map emits
  nothing, so the round trip is unchanged for the common no-attribute note.

## What the frontend needs

- Surface a per-note attribute editor (key → numeric value) in the piano roll's
  note inspector. `velocity` keeps its existing dedicated control; the new map
  is the "advanced attributes" list.
- When the runtime first-classes more attributes (e.g. `pan`), the frontend can
  add typed controls that read/write the same map keys — no model change.
