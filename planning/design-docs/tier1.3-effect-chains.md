# Tier 1.3 — Named / reusable effect chains (implementation design)

> Status: implemented in DAW sprint 513. Builds on Phase 0 + Tier 1.1.
> Frontend chain-rack UI is **out of scope**; closing section enumerates what
> it needs.

## Problem

Effects were a positional `Vec<EffectSpec>` *per track* (`Track.effects`),
regenerated inline per track on emit. Two tracks that want the same processing
(e.g. a shared "vocal bus" reverb+EQ) had to each carry their own copy; editing
the processing meant editing every track. No edit-once-update-all for effects —
the analogue of the pre-Tier-1.1 pattern flattening.

## Language finding (verified, not assumed)

I checked what `.lace` actually offers for shared effects:

- The grammar **does** have a top-level `effect NAME(params) { … }` / `effect
  NAME = expr` construct (`Item::Effect` / `EffectDecl` in
  `src/parser/ast.rs`). But this is a **custom effect *definition*** — a
  user-authored effect *device* with a graph/`@input` body (see
  `examples/scary_monsters/synths/bass.lace`'s `effect formant_filter(…)`),
  akin to a graph synth. It is *not* a "named instance of a chain of built-in
  effects that multiple tracks share and that maps onto `Track.effects`".
- A track's actual effect chain is written **inline** as an arrow tail on its
  `plays` expression: `Synth plays pat -> reverb(…) -> lpf(…)`. The DAW importer
  reads exactly this tail into `Track.effects` (`collect_effect_calls`).
- There is **no** `.lace` construct that lets two tracks *reference one shared
  chain* of built-in effects and re-emit it as a shared decl. Sharing would have
  to be expressed by each track repeating the inline tail.

**Conclusion (matches the task's guidance):** Lovelace has no first-class
shared-effect-chain construct for built-in chains, so we do **not** invent one.
We deliver the DAW-side model: a shared `EffectChain` entity that tracks
reference, with the emitter still emitting the chain **inline per referencing
track** — that inline form is the lossless emission. (The `effect NAME { … }`
definition construct is a separate, graph-form concern; like graph synths it
belongs to Phase-0 preserved regions, not Tier 1.3.)

## Model

```rust
// on Session
#[serde(default)] pub effect_chains: Vec<EffectChain>,

pub struct EffectChain {
    pub id: u32,
    #[serde(default)] pub source_name: Option<String>, // UI label, never emitted
    pub effects: Vec<EffectSpec>,
}

// on Track
#[serde(default)] pub effect_chain_id: Option<u32>,
```

- `Track.effect_chain_id = Some(id)` → the track emits `Session.effect_chains`
  entry `id`'s effects (the shared source of truth). `None` → the track uses its
  own `Track.effects` (every UI-authored track + every older `.lvld` project →
  full backward compat).
- This mirrors Tier 1.1 exactly: one shared entity, N referencing units, edit
  once → update all.

## Emitter

A single resolver, `Session::track_effects(track) -> &[EffectSpec]`:

- `effect_chain_id` resolves → the chain's effects;
- a **dangling** id (no matching chain — shouldn't happen in a consistent
  session) → fall back to the track's own `effects`, so emission never silently
  drops the whole chain;
- no ref → the track's own `effects`.

Both emit paths (single-section + segmented) build the synth body via this
resolver, so a chain-referencing track emits `out = <inst> -> fx1 -> fx2 -> …`
inline, identically to an own-effects track. `Track.effects` keeps working
unchanged for tracks without a ref.

`source_name` is a UI label only — never emitted (no `.lace` construct carries
it), so it cannot affect the round trip.

## Round-trip / harness

- `shared_effect_chain_emits_inline_on_every_referencing_track`: two tracks
  reference one `EffectChain`; the model has 1 chain + 2 refs; the emitted
  `.lace` carries the chain inline on *both* tracks' synth bodies and reparses.
- `effect_chain_ref_takes_precedence_over_own_effects_and_dangling_falls_back`:
  a referenced chain wins over the track's own `effects`; a dangling ref falls
  back to own effects (no silent drop).

The existing golden harness stays green: imported sketches set no
`effect_chain_id`, so every track still emits its own `Track.effects` exactly as
before — the new field is inert until the frontend wires sharing.

## Consequences

- Enables: edit-once-update-all for effect processing; the frontend can offer a
  shared "FX rack / bus" that several tracks point at.
- Backward compatible: `effect_chains` + `effect_chain_id` are
  `#[serde(default)]`; older projects load with no chains and every track
  standalone.
- Constraint: because the `.lace` text repeats the chain inline per track, a
  *re-import* of emitted `.lace` reconstructs per-track `Track.effects`, not the
  shared `EffectChain` (Lovelace has no shared-chain syntax to recover the
  sharing from). The sharing is a `.lvld`-model feature, preserved across
  `.lvld` save/load (serde), not across a `.lace` text round trip — exactly as
  the task frames it ("inline is the lossless emission"). Recovering sharing
  from identical inline tails on re-import is a possible future heuristic, out
  of scope here.

## What the frontend needs

- A chain library/rack UI: create/name/edit an `EffectChain`; assign a track to
  a chain (`effect_chain_id = Some(id)`) or detach it (`None`, copying the
  chain's effects into `Track.effects` if the user wants to then diverge — the
  "make unique" gesture, mirroring Tier 1.1 pattern detach).
- Show which tracks share a chain so an edit's blast radius is visible.
