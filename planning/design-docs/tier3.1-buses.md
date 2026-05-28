# Tier 3.1 — Buses with their own FX (+ master mix-matrix)

Status: implemented (DAW sprint 517). Scope: **buses + master mix-matrix only**.
`send()` (3.2) and `duck` (3.3) remain Phase-0 *preserved* regions; this model is
shaped so they slot in next.

## Problem

`.lace` expresses routing the Session model could not, so Phase 0 sliced each
`bus`/`master` block as an opaque **preserved region** and re-emitted it
verbatim. That made the round trip byte-identical but left buses
*non-introspectable and non-editable* — a future mixer UI has nothing to read.

This sprint makes buses + the master mix-matrix **first-class editable model**
WITHOUT regressing the byte-identical round trip.

## The `.lace` shapes (read structurally from the AST, never re-parsed text)

```
bus NAME { inputs: [track_a, track_b, …]  -> fx(args) -> fx(args) }
master   { mix [bus_a: -1db, bus_b: -11db, …]  -> fx -> fx }
```

- `BusDecl.inputs` parses as `Expr::Array(Expr::Ident…)` — bare track names.
- `BusDecl.effects` is the `-> fx -> fx` arrow chain (`Option<Spanned<Expr>>`),
  same shape `collect_effect_calls` already walks for tracks.
- `MasterDecl.mix` parses as `Expr::Call{ callee: mix, args:[Object([(busName,
  gainExpr)…])] }`; gain is `Decibel(n)` (often inside `Unary{Neg}`), read with
  the existing `eval_numeric`.
- Empty `inputs: []` is valid (a send-only bus, fed later by `send()`).

## Model (all `#[serde(default)]` — older `.lvld` loads unchanged)

On `Session`:

```rust
#[serde(default)] pub buses: Vec<Bus>,
#[serde(default)] pub master_mix: Vec<MasterMixEntry>,
```

```rust
pub struct Bus {
    pub id: u32,
    pub name: String,
    pub inputs: Vec<u32>,          // Track.id of each summed input track
    pub effects: Vec<EffectSpec>,  // the bus FX chain (introspection / model emit)
    /// Verbatim `.lace` source for this `bus { … }` block, captured on import.
    /// While `!modified` this is the EMIT AUTHORITY (byte-identical round trip).
    pub source: Option<String>,
    /// Set true when a (future) UI edits the bus. Flips emit from `source`
    /// (verbatim) to synthesized-from-fields. UI-authored buses have
    /// `source: None` and are always synthesized.
    pub modified: bool,
}

pub struct MasterMixEntry {
    pub bus: String,    // referenced bus name (resolves to Session.buses[].name)
    pub gain_db: f64,
}
```

Why bus name (not id) on `MasterMixEntry`: the master mix references buses, and
the bus's identity in `.lace` is its name. Keeping the name keeps verbatim emit
trivial and survives a bus being renamed by carrying the link the same way the
`.lace` author wrote it. `bus`→id is available via `Session.buses` if a UI needs
it.

## Input track-name → id resolution

`Track.name` already preserves the original `.lace` track identifier verbatim
(set at `lace_import.rs` `build_track`: `name: decl.name.node.clone()`). The
importer builds a `name → Track.id` map from the fully-built `daw_tracks` and
resolves each bus input ident through it. **No new identifier-preservation field
was needed** — the existing `Track.name` IS the routing identifier for the
corpus (track names are 1:1).

Caveat (still open, per the design backlog): if a UI *renames* or *lane-splits*
a track, a bus input naming the old name would fail to resolve. Today there is
no UI editing, so every corpus input resolves. An input that fails to resolve is
dropped from `Bus.inputs` (the verbatim `source` still round-trips it perfectly),
and this is the documented seam for a future stable-track-id routing key.

## The emit rule: unmodified ⇒ verbatim, modified/synthesized ⇒ from model

Buses and the master block are now emitted **from the model**, exactly once:

- `bus` / `master` preserved regions are **skipped** by the verbatim-region loop
  (they would otherwise double-emit). Duck / Send / GraphSynth / RandomConst /
  MidSongCtx regions still flow through that loop unchanged.
- For each `Bus`:
  - `!modified && source.is_some()` → emit `source` verbatim (byte-identical).
  - else → synthesize `bus NAME { inputs: [t_<id>, …] -> fx -> fx }` from fields,
    reusing `EffectSpec::to_call` for the chain.
- Master: if an original `master` region was preserved and the mix is unmodified
  → emit it verbatim. Else synthesize `master { mix [name: gaindb, …] -> fx }`
  from `master_mix` + `master_effects`.

Because there is no frontend editing yet, EVERY corpus bus/master is unmodified
with `source: Some(...)` ⇒ verbatim emit ⇒ the Phase-0 byte-identity grade for
`complex.lovelace` + `neon_heartbeat` stays green. The model is populated purely
for introspection/future editing.

### Synthesized form (the future-edit path)

A model bus with no source (or `modified`) emits:

```
bus NAME {
  inputs: [t_3, t_7]
  -> compress(2.0, -12.0)
}
```

Inputs are emitted as `t_<track_id>` — and this is **load-bearing, not a
fallback**: the DAW emitter declares every track as `track t_<id>`, so a bus
referencing the human `Track.name` would dangle (`undefined variable: lead`) at
render time. The synthesized form must use the same `t_<id>` ident the emitted
program declares. Master synthesizes `master { mix [busname: gaindb] -> fx }`.
The synthesized output is valid `.lace` that parses + renders (covered by a
focused test: `tier31_synthesized_bus_emits_parses_and_renders`).

**Emit dispatch.** Buses with a preserved region emit in-place at the region's
position (`emit_preserved_region`) so they interleave correctly with
duck/send regions; source-less (UI-authored) buses emit afterwards
(`emit_model_buses_without_region`), guarded by bus name so a bus is never
double-emitted.

**Master `modified` asymmetry (known, deferred).** `Bus` has a `modified` flag;
the master block does not yet. While a preserved `master` region exists it always
emits verbatim; the synthesized `master { mix […] }` path is reached only for a
UI-authored session with no preserved master (covered indirectly). A future
master-edit UI will need a `master_modified` flag (or to clear the preserved
master region on edit) symmetric with `Bus::modified`.

## How Send / Duck slot in next (3.2 / 3.3)

- **Send (3.2):** add `Bus.sends: Vec<Send>` or a `Track.sends: Vec<Send{ bus,
  gain }>`. A send is a routing edge into a bus's input set; the empty-`inputs`
  send-only bus (`low_bus` in the corpus) is already representable. Sends emit as
  `send(track, bus)` statements; while unmodified they stay verbatim preserved
  regions exactly as today.
- **Duck (3.3):** a `Duck{ trigger_bus, target_bus, amount_db, attack, release }`
  list on `Session`. References buses by name (same as `master_mix`), so the bus
  model is the anchor. Stays a preserved region until first-classed.

Both reference buses by name, which is why `MasterMixEntry` / future duck use the
bus *name* as the key.

## Frontend (TS) — out of scope here, enumerated

A mixer / bus UI will need:
- `Session.buses` + `Session.master_mix` exposed through the existing session
  serialization (already serde-derived; no new IPC needed).
- A mixer panel: one channel strip per bus (name, input list, FX rack reusing the
  existing per-track FX-rack component bound to `Bus.effects`).
- The master strip reads `master_mix` (per-bus gain faders) + `master_effects`.
- On any edit, set `Bus.modified = true` (or clear `source`) so emit switches to
  the synthesized path — the verbatim source is no longer authoritative once the
  user has changed the bus.
- Track-id-based routing key if/when tracks become renamable (the open caveat).
