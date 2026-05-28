# Tier 3.2 — Sends, Tier 3.3 — Sidechain / `duck`

Status: implemented (DAW sprints 518 + 519). Continues the **additive model**
pattern Tier 3.1 (sprint 517) established for buses + master mix-matrix: each
routing construct becomes a first-class, introspectable model entry that ALSO
retains its verbatim preserved-region `source`. While unmodified ⇒ emit the
source byte-identically; modified / UI-authored (source-less) ⇒ synthesize from
the model fields. The Phase-0 byte-identical round trip stays green because every
imported corpus send/duck is unmodified ⇒ verbatim.

Sends and ducks reference buses (and tracks) **by name**, which the Tier 3.1
`Session.buses` model now anchors — same name-key rationale as `MasterMixEntry`.

## The `.lace` shapes (read structurally from the AST, never re-parsed text)

```
send(track_ident, bus_ident)            // a top-level CALL expression (Item::Expr)

duck {
  trigger: <bus/track ident>
  target:  <bus/track ident>
  amount:  -4db
  attack:  6ms                          // optional
  release: 120ms                        // optional
}
```

- **Send** parses as `Item::Expr(Expr::Call { callee: send, args: [Ident, Ident] })`
  — exactly two positional idents (track, bus), no gain in the corpus.
- **Duck** parses as `Item::Duck(DuckDecl { trigger, target, amount, attack,
  release })` where trigger/target are `Spanned<Expr>` idents, `amount` is a
  `Decibel` (often inside `Unary{Neg}`), and attack/release are `Option<Spanned<
  Expr>>` durations (`6ms`). All numeric exprs evaluate through the existing
  `eval_numeric` (it already handles `Decibel`, `Duration`, and `Unary{Neg}`).

## 3.2 model — `Track.sends: Vec<Send>`

```rust
pub struct Send {
    pub bus: String,            // referenced bus NAME (matches a Bus.name)
    pub gain_db: Option<f64>,   // send gain in dB; None for the corpus (no gain syntax)
    pub source: Option<String>, // verbatim `send(...)`; EMIT AUTHORITY while !modified
    pub modified: bool,
}
```

A send lives on the SOURCE track (`send(track, bus)` routes an aux copy of
`track`'s signal into `bus`). The importer resolves the `track` ident → the
`Track.id` it belongs on and pushes a `Send` onto that track's `sends`; `bus` is
kept as a NAME reference into `Session.buses` (1:1 with the `.lace` identity,
same convention as `MasterMixEntry`/duck). A send whose track ident doesn't
resolve is dropped from the model (the verbatim `source` still round-trips it) —
the same documented seam Tier 3.1 has for unresolved bus inputs.

**Where the "modified" flag lives: per-send.** Each `Send` carries its own
`source`/`modified`, mirroring `Bus` exactly. This is the clean choice: a UI that
adds/removes one send on one track flips only that send to synthesized, leaving
every other corpus send byte-identical.

## 3.3 model — `Session.ducks: Vec<Duck>`

```rust
pub struct Duck {
    pub trigger: String,        // bus/track NAME that drives the gain reduction
    pub target: String,         // bus/track NAME whose level is ducked
    pub amount_db: f64,         // gain reduction in dB (e.g. -4db -> -4.0)
    pub attack_ms: Option<f64>, // envelope attack in ms
    pub release_ms: Option<f64>,// envelope release in ms
    pub source: Option<String>, // verbatim `duck { … }`; EMIT AUTHORITY while !modified
    pub modified: bool,
}
```

trigger/target stay NAMES (not ids): that is their `.lace` identity, and a duck
can reference either a bus or a track by the same name space — keeping the name
is the lossless, resolution-agnostic key (a UI resolves name → `Bus`/`Track` via
`Session.buses` / `Session.tracks` when it needs the object). Per-duck
`source`/`modified`, symmetric with `Bus` and `Send`.

### param-CV routing scope (explicit)

The arc doc lists 3.3 as "duck rule + param-CV routing". The corpus needs ONLY a
duck *rule* that round-trips and an editable model. We deliberately do NOT build
a speculative control-voltage routing engine: there is no `.lace` CV-routing
syntax in the corpus, and the runtime already realises `duck` itself. The model
captures the rule (trigger/target/amount/attack/release) a future sidechain UI
can edit; wiring a generic param-CV graph is out of scope until a corpus file or
UI demands it.

## Emit rule (identical to Tier 3.1)

- **Send / Duck preserved regions are emitted FROM THE MODEL**, exactly once, in
  source-order position via `emit_preserved_region`:
  - **Send region**: matched to its model `Send` by verbatim `source` equality
    (a send region's source is the unique `send(t, b)` line). `!modified &&
    source.is_some()` → emit `source` verbatim (byte-identical). Else synthesize
    `send(t_<track_id>, <bus_name>)` — `t_<id>` because the DAW emitter declares
    every track `track t_<id>`, so a synthesized send must use that ident (same
    load-bearing reason Tier 3.1 synthesizes bus inputs as `t_<id>`).
  - **Duck region**: matched to its model `Duck` by verbatim `source` equality.
    `!modified` → verbatim. Else synthesize a `duck { trigger: … target: …
    amount: …db attack: …ms release: …ms }` block from the fields (attack/release
    omitted when `None`).
- UI-authored sends/ducks (no preserved region) emit AFTER the regions, guarded
  so a send/duck that already has a region is never double-emitted (the
  `emit_model_*_without_region` analogue of Tier 3.1's bus path).

Because there is no send/duck editing UI yet, every corpus send/duck is
unmodified with `source: Some(...)` ⇒ verbatim emit ⇒ the Phase-0 byte-identity
grade for `complex.lovelace` (7 sends + 6 ducks) + `neon_heartbeat` stays green.

## Frontend (TS) — out of scope here, enumerated

- `Track.sends` + `Session.ducks` exposed through the existing session
  serialization (serde-derived; no new IPC).
- Mixer send knobs: a per-track list of sends, each a (bus picker, optional gain)
  row. Adding/removing a send sets that `Send.modified = true` (or clears
  `source`) so emit switches to the synthesized `send(t_<id>, bus)` path.
- A sidechain panel: per `Duck`, trigger/target bus-or-track pickers + amount /
  attack / release controls; editing sets `Duck.modified = true`.
- Name→object resolution helpers (bus name → `Bus`, track name → `Track`) and the
  same future stable-id routing key Tier 3.1 flagged for renamable tracks.
```
