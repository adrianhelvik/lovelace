# Tier 4.1 — Graph-form synth bodies (structured editable model)

Status: implemented (DAW sprint 520). Scope: **graph-form synth bodies ONLY**
(`synth S { node…; mod…; out = … }`). Chain synths (`synth S = saw -> lpf`) were
already structured enough (the track's `instrument` string) and are untouched.

This is the LAST item in the lossless-shared-model arc. It continues the
**additive model** pattern Tier 3.1/3.2/3.3 established for buses/sends/duck: each
graph synth becomes a first-class, introspectable model entry that ALSO retains
its verbatim preserved-region `source`. While unmodified ⇒ emit the source
byte-identically; modified / UI-authored (source-less) ⇒ synthesize the
`synth NAME { … }` block from the model fields. The Phase-0 byte-identical round
trip stays green because every imported corpus graph synth is unmodified ⇒
verbatim.

## Problem

Phase 0.3 stopped the corruption: a graph synth used to become `saw(@pitch)`
(buzzy saw, no warning). Sprint 505 removed that fallback — the graph `synth`
decl is now preserved VERBATIM as a `PreservedKind::GraphSynth` region and the
referencing track points at it by name (`Track.source_synth`). So graph synths
already round-trip byte-identically and are NOT corrupted.

What was still missing: a **structured, editable** model of the graph. It was an
opaque string blob, so a future node-graph UI had nothing to read or edit. This
sprint adds that model WITHOUT regressing the byte-identical round trip.

## The `.lace` shape (read structurally from the AST, never re-parsed text)

```
synth NAME {
  node osc  = saw(@pitch)            // NodeDecl { name, value: Spanned<Expr> }
  node filt = lpf(osc, 1200hz, 0.4)
  mod  cut  = lfo(2, "sine")          // ModDecl  { name, value: Spanned<Expr> }
  out = filt -> drive(0.3)            // out: Spanned<Expr>
}
```

`SynthBody::Graph(SynthGraph { nodes: Vec<NodeDecl>, mods: Vec<ModDecl>, out:
Spanned<Expr> })`. Each node/mod `value` and the `out` are `Spanned<Expr>`, so we
slice their exact source text from the imported `.lace` via their spans.

Note: `synth X { out = expr }` with NO nodes ALSO parses as `Graph` (empty
nodes/mods). So `pipeline_demo`'s `bass`/`pad`/`lead` are graph-form with zero
nodes — the model represents them as a `GraphSynth` with an empty node list and a
non-trivial `out`, which is correct.

## The source-text-expr decision (and why a full expr AST model is deferred)

**Each node/mod value and the `out` are stored as source-text strings**, not as a
structured `Expr` model. Rationale:

- Lovelace node values are **arbitrary expressions** (`lpf_mod(300, my_lfo, 1500,
  0.7)`, `my_osc -> lpf(...)`, decibels, durations, frequency units, nested
  calls, references to other nodes). Mirroring the full `Expr` AST into the
  Session model — and then re-emitting it losslessly — is a large, separate
  effort (a complete expr emitter that round-trips units, operator precedence,
  arrow chains, named args) with no UI demand yet.
- A node graph editor needs (a) the node NAMES and the graph TOPOLOGY (which is
  recoverable from the names + the value text — node references appear as idents
  in sibling values), and (b) the ability to show/edit each node's expression.
  Source-text-as-the-editable-unit gives both: the names/count drive the node
  list and wiring; the value text is a single editable field per node. This is
  exactly enough for an editable node graph AND a lossless emit.
- Lossless emit is trivial with source text: the synthesized form just writes the
  strings back. With a full AST model we'd have to prove the expr emitter is
  byte-faithful — a strictly harder bar for zero added editing capability today.

So: **name + expr-source per node/mod, expr-source for `out`.** A full structured
expr model is explicitly deferred until a UI (e.g. visual node-wire patching that
needs to splice expressions, not just edit text) demands it. This is the same
"capture the rule a future UI can edit; don't build a speculative engine"
discipline 3.3 used for param-CV routing.

## Model (all `#[serde(default)]` — older `.lvld` loads unchanged)

On `Session`:

```rust
#[serde(default)] pub graph_synths: Vec<GraphSynth>,
```

```rust
pub struct GraphSynth {
    pub name: String,            // the `synth <name>` identifier; matches Track.source_synth
    pub nodes: Vec<GraphNode>,   // `node <name> = <value>` decls, in source order
    pub mods:  Vec<GraphMod>,    // `mod <name> = <value>` decls, in source order
    pub out:   String,           // the `out = <expr>` expression, as source text
    pub source: Option<String>,  // verbatim `synth NAME { … }`; EMIT AUTHORITY while !modified
    pub modified: bool,
}
pub struct GraphNode { pub name: String, pub value: String } // value = expr source text
pub struct GraphMod  { pub name: String, pub value: String }
```

`GraphNode`/`GraphMod` are the same shape; kept as distinct types so the model
preserves the `node` vs `mod` distinction (they emit with different keywords and a
UI shows mod sources differently). Per-graph-synth `source`/`modified`, symmetric
with `Bus`/`Send`/`Duck`.

## Importer

For each `Item::Synth` whose body is `SynthBody::Graph`, in addition to pushing
the existing `PreservedKind::GraphSynth` region (unchanged), build a `GraphSynth`:

- `name` = the synth decl name.
- For each `NodeDecl` / `ModDecl`: `name` = decl name, `value` = the source slice
  of `value.span`.
- `out` = the source slice of `graph.out.span`.
- `source` = the same verbatim slice the preserved region captured (the whole
  `synth NAME { … }`), so the model carries its own emit authority.
- `modified = false` (imported, unmodified).

The referencing track still keeps `source_synth` pointing at it by name
(unchanged). **No double-emit**: the GraphSynth preserved region and the model
`GraphSynth` describe the same synth; emit happens ONCE (see below).

## Emit rule (identical to Tier 3.1)

Every model `GraphSynth` is emitted **FROM THE MODEL**, exactly once, by
`emit_model_graph_synths`, in the **synth-declaration section** (alongside the
generated `synth s_<id>` decls, before the tracks). The matching
`PreservedKind::GraphSynth` region is **SKIPPED** by the preserved-region loop
(it would otherwise double-emit), exactly as Tier 3.1 skips `bus`/`master`
regions. Per graph synth:

- `!modified && source.is_some()` → emit `source` verbatim (byte-identical, as
  Phase 0 did).
- modified / source-less → synthesize:
  ```
  synth NAME {
    node a = <value>
    mod  m = <value>
    out = <out>
  }
  ```

### Emit-position improvement over Phase 0 (intentional)

Phase 0 appended graph-synth regions AFTER the tracks/song (the generic
preserved-region position), so the emitted `synth NAME { … }` decl landed *after*
the `track t_<id> { NAME plays … }` that referenced it — which **parses but does
not render** (`undefined variable: NAME`). That was acceptable under Phase 0's
"byte-identity + reparse, not render" grade for routing-heavy files. Tier 4.1
moves the graph-synth decl into the synth section so the forward reference
resolves and the file **renders**. Byte-identity is unaffected (the harness grades
on the source appearing as a substring, not its position), and this is strictly an
improvement: `dubstep_test.lace` now round-trips AND renders. The synth-decl emit
loop reuses the graph synth's name as the track's ident and skips generating a
duplicate `synth NAME { out = … }` decl (`graph_synth_names` unifies the
preserved-region names + model names for this purpose).

A graph synth with no track referencing it still emits (harmless, unused). A model
graph synth with no matching region (UI-authored) is handled by the same path —
there is no separate "without-region" function; `emit_model_graph_synths` emits
ALL model graph synths and the region loop skips ALL graph-synth regions.

The existing graph-synth de-dup in the synth-decl emit loop is unchanged: a track
whose `source_synth` is a preserved GraphSynth name does NOT also get a generated
`synth s_<id> { out = … }` decl. The model emit replaces only WHERE the verbatim
text came from (region vs model), not the de-dup contract.

## Why byte-identity still holds

Because there is no graph-synth editing UI yet, every imported corpus graph synth
is unmodified with `source: Some(...)` ⇒ the model emit path takes the verbatim
branch ⇒ identical bytes to the Phase-0 region loop. The harness byte-identity
grade stays green for `complex.lovelace` + `neon_heartbeat` + the newly-added
`dubstep_test.lace`.

## Corpus addition

`examples/dubstep_test.lace` is added to the harness `CORPUS`. It imports cleanly
(1 track, 1 graph synth `wobble` with nodes `my_lfo`, `my_osc` and out
`my_osc -> lpf_mod(400, my_lfo, 1200, 0.7)`), so it exercises the structured
graph-synth model AND its byte-identical round trip against real node content.

## Frontend (TS) — out of scope here, enumerated

A node-graph synth editor will need:
- `Session.graph_synths` exposed through the existing session serialization
  (serde-derived; no new IPC).
- A patcher panel per graph synth: one node box per `GraphNode`/`GraphMod`
  (name + an editable expression field bound to `value`), plus an `out` box.
- Wiring inferred from idents: a node value that names a sibling node draws an
  edge. (Topology is read from the value text; no separate edge model yet.)
- On any edit, set `GraphSynth.modified = true` (or clear `source`) so emit
  switches to the synthesized path — the verbatim source is no longer
  authoritative once the user has changed the graph.
- If/when an editor wants to splice expressions structurally (not edit text), a
  full structured expr model + faithful expr emitter is the deferred follow-up
  flagged above.
