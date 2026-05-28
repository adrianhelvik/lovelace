# Phase 0 — preserved regions + identifiers (implementation sketch)

## Problem

`.lace → Session → .lace` loses information two ways:

1. **Drops** unmapped top-level items (`bus`/`master`/`duck`/`send`/graph synths/
   mid-song `ctx tempo`/`random(…)` consts) — they vanish on save.
2. **Corrupts** — graph synth bodies become `saw(@pitch)`; `random(…)` bakes to a
   midpoint.
3. **Renames** — emitter regenerates `synth s_{id}`, `pattern p_{id}`,
   `section main`, `song daw_session`.

## Constraint we cannot escape in Phase 0

The emitter *restructures* the editable surface: it voice-lane-decomposes
patterns, flattens patterns into per-clip notes, and collapses every section into
one `section main`. A full byte-identical round trip of the editable surface is
Tier 1+ work (named patterns, per-section storage), explicitly out of scope here.

So Phase 0's two grades land like this:

- **Byte-identical** applies to the *preserved opaque blocks*: each unmapped item
  is sliced verbatim from the source on import and re-emitted character-for-
  character on save. The harness asserts each preserved block reappears as an
  exact substring of the emitted program.
- **Semantic-equivalence** applies to the editable surface: emit → reparse must
  succeed, render non-silent, and the musical note content (pitch/time/length set
  per track) must survive import → emit → re-import.

## Architecture (superset model, per the arc doc)

Add ONE field to `Session`:

```rust
#[serde(default)]
pub preserved: PreservedLace,
```

where

```rust
pub struct PreservedLace {
    /// Verbatim source of unmapped top-level items, in source order, each
    /// tagged with what kind it was (for UI display later) and where it sat
    /// relative to the mapped items so re-emit ordering is sensible.
    pub regions: Vec<PreservedRegion>,
    /// The original `song` name (so we don't regenerate `daw_session`).
    pub song_name: Option<String>,
}

pub struct PreservedRegion {
    pub kind: PreservedKind, // Bus | Master | Duck | Send | GraphSynth | MidSongCtx | RandomConst | Other
    pub source: String,      // verbatim slice, exactly as written
    pub label: Option<String>, // e.g. the bus/synth name, for UI
}
```

`PreservedLace: Default` so every existing `Session { … }` literal adds just
`preserved: Default::default(),`.

### Identifiers (0.2)

- **Song name**: carried on `PreservedLace.song_name`, used by the emitter
  instead of `daw_session`. Falls back to `daw_session` when absent (new
  projects).
- **Synth/pattern/section names**: the emitter's voice-lane decomposition means a
  single track can fan out into `t_3_v0`, `t_3_v1`. We cannot 1:1 preserve a
  pattern name onto N lanes. Decision: preserve the user-facing names where the
  mapping is unambiguous (one lane) and fall back to the synthetic scheme
  otherwise. Track names already survive (`Track.name`). We carry the source
  synth name on the Track so `synth <Name> { … }` keeps the user's identifier
  when the track maps 1:1 to a synth; the per-track instrument synth is renamed
  from `s_{id}` to the preserved name when present and unique.

This keeps 0.2 honest: identifiers survive wherever the model can represent them,
and the synthetic fallback is reserved for the genuinely-fanned-out cases.

### Preserved-node passthrough (0.1)

On import, after indexing, walk `program.items` and for every item the importer
does NOT map into the Session (bus/master/duck/send/graph-synth-decl/random-const/
mid-song ctx) slice its span verbatim and push a `PreservedRegion`. On emit,
append the preserved regions verbatim (after the generated synths/patterns/tracks,
before `play(...)`), so `bus`/`master`/`duck`/`send` still resolve their track and
bus references by name.

### Stop silent corruption (0.3)

- Graph synth: instead of `saw(@pitch)`, the synth decl is preserved verbatim as a
  region AND the track that uses it references it by its real name. No
  `saw(@pitch)` substitution.
- `random(…)` const: preserved verbatim as a region; not baked to a midpoint when
  it is a top-level `const`. (Inline `random()` inside instrument bodies is
  carried by the verbatim instrument slice already.)

## The track-name tension (decision)

Preserved `bus`/`duck`/`send` blocks reference *tracks and buses by their
original names* (`send(sub_track, low_bus)`). But the emitter renames every track
to `t_<id>` and voice-lane-splits it (`t_5_v0`, `t_5_v1`). So a verbatim-re-emitted
`send(sub_track, …)` references a name the emitted program no longer defines.

Phase 0's contract is "nothing is **lost**; some regions are read-only" — NOT
"the emitted file renders the full routing." The arc doc explicitly defers routing
to Tier 3 and says Phase 0 preserves it *verbatim in the meantime*. So:

- **Byte-identity** of preserved regions is the Phase-0 guarantee, and it holds:
  `send(sub_track, low_bus)` round-trips character-for-character.
- The emitted program must still **parse** — `send(…)`/`bus { … }` are ordinary
  call/decl syntax and parse regardless of whether the referenced names resolve.
- It need not **render the routing** until Tier 3. The harness therefore renders
  only the corpus files whose preserved regions don't dangle (the sketches), and
  grades the routing-heavy files (complex / neon_heartbeat) on
  byte-identity + reparse, not on render. This is the honest Phase-0 line and is
  recorded here rather than silently chosen.

A future Tier-1 step (preserve track identifiers, like we now preserve synth /
song names) closes the gap so the routing renders too.

## Consequences

- Enables: bus/master/duck/send/graph/random survive a round trip immediately.
- Constrains: preserved regions are read-only (no UI editing yet) — exactly the
  keystone trade the arc doc calls for.
</content>
