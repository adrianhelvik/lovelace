# Lossless shared model — UI ⟷ `.lace` round-trip

> The promise: *build music in a structured format, with tools that let you
> work seamlessly within the UI **and** with the `.lace` files.* That promise
> is only true if the UI and the `.lace` file are two views of one thing. Today
> they are two different models, and crossing between them loses information.

This doc is the backlog for collapsing the two models into one. It is not a
single sprint — it's an arc, graded by effort (**S/M/L** ≈ sprint-weeks) and by
round-trip severity.

## Current state (the gap)

The DAW's real project format is `.lvld` (a JSON `Session` blob). `.lace` is a
**lossy import/export**, not a source of truth:

- `daw/src-tauri/src/lace_import.rs:3` — "`.lace` is more expressive than the
  Session model." Drops `bus`/`master`/`duck`/`send`, multiple synths per
  track, pattern/section-level transforms, mid-song tempo, `random(…)`.
- Patterns are **flattened to per-clip note lists** (`lace_import.rs:11`) — a
  motif reused 8 times becomes 8 independent copies. Reuse, the whole point of
  structured composition, does not survive into the editable surface.
- `to_lace()` regenerates throwaway names — `synth s_{id}`, `pattern p_{id}`,
  `song daw_session`. Even a fully-representable file loses its identity on a
  round trip.

Worse than dropping: some constructs are **silently corrupted**, which destroys
trust faster than any missing feature:

- Graph-form synth bodies → replaced with `saw(@pitch)` (`lace_import.rs:430`).
  Your instrument becomes a buzzy saw, no warning.
- `random(…)` → replaced with the range midpoint. The music changes.
- A track with a section transform in two sections → "first-win"
  (`lace_import.rs:289`). The chorus silently inherits the verse's pan.

The Session model captures ~70% of `.lace` losslessly (tracks, clips, notes,
effects, basic automation, master, groups). The remaining ~30% is the work
below.

## The keystone insight: preserve, don't drop

We do **not** need to make every construct editable to make the round trip
lossless. We need to stop losing things. A `bus` block the UI can't yet edit
should survive import→save *verbatim* as a read-only region — not vanish. That
converts "destructive round-trip" into "non-destructive round-trip with some
not-yet-editable regions", which delivers the promise immediately and lets us
upgrade regions from read-only → editable on our own schedule.

## Architecture decision

**Chosen: a superset semantic model**, not pure projection.

- *Pure projection* (the `.lace` AST is the document, the UI is a view) is the
  elegant ideal but a compiler AST is a poor editing document — spans not
  stable IDs, no place for UI-only state (color, height, collapsed), and AST→text
  loses comments and formatting. It trades one set of losses for another.
- *Superset model* (chosen): one semantic project model that is (a) at least as
  expressive as `.lace` so UI→text is lossless, plus (b) a sidecar for UI-only
  state, plus (c) opaque **preserved nodes** for anything not-yet-first-classed.
  The `.lace` file stays human-authoritative; `.lvld` becomes a cache/sidecar,
  not a competing truth.

---

> **STATUS: the entire arc is implemented (sprints 504–520, all on `main`, full
> test suites green). Each item below is annotated with the sprint that landed
> it; per-item design docs live in `planning/design-docs/`.**

## Phase 0 — Non-destructive round-trip (the keystone). Do this first.

| # | Item | Effort | Severity | Status |
|---|------|--------|----------|--------|
| 0.1 | **Preserved-node passthrough** — parse the full `.lace`, retain unmapped items (`bus`/`master`/`duck`/`send`/graph synths/mid-song tempo) as opaque AST+source spans, re-emit verbatim on save | L | — | ✅ sprint 505 (`PreservedLace` sidecar) |
| 0.2 | **Preserve user identifiers** — carry original `synth`/`pattern`/`track`/`section` names through Session instead of regenerating `s_{id}` etc. | M | high | ✅ sprint 505 (`song`/`synth` names, `Track.source_synth`) |
| 0.3 | **Stop silent corruption** — graph synth must not become `saw(@pitch)`; `random()` must not bake to a midpoint. Both become preserved read-only regions (0.1) | S | critical | ✅ sprint 505 |
| 0.4 | **Golden round-trip harness** over `examples/sketches/*.lace` + `complex.lovelace` | M | — | ✅ sprint 505 (byte-identity + semantic grades; later extended) |

Phase 0 makes the promise *true* even before the UI catches up: nothing is lost,
some regions are read-only.

## Tier 1 — Cheap, high-value, makes structure real

| # | `.lace` construct | Current | Needed | Effort | Severity | Status |
|---|-------------------|---------|--------|--------|----------|--------|
| 1.1 | **Named, reusable patterns** | flattened to per-clip `notes` | `Pattern` entity + `pattern_id` on `Clip`; edit-once-update-all | M | **critical** | ✅ sprint 506 (`Session.patterns` + `Clip.pattern_id`, declared-once-referenced-N, detach-on-divergence) |
| 1.2 | Per-note attributes beyond velocity (`humanize`, …) | only `velocity` survives | attribute map on `Note`, emit in pattern | S | medium | ✅ sprint 511 (`Note.attributes: BTreeMap<String,f64>`) |
| 1.3 | Named/reusable effect chains | positional `Vec<EffectSpec>`, per-track | `EffectChain` entity + reference | S–M | medium | ✅ sprint 513 (`Session.effect_chains` + `Track.effect_chain_id`, inline emit) |
| 1.4 | Per-track / per-pattern **swing** | global, first-occurrence only | `swing` field on track or pattern | S–M | medium | ✅ sprint 512 (`Track.swing: Option<f64>`, None=inherit) |

1.1 *is* structured composition — without it the editor flattens exactly the
structure the language exists to express.

## Tier 2 — Structural model gaps

| # | `.lace` construct | Current | Needed | Effort | Severity | Status |
|---|-------------------|---------|--------|--------|----------|--------|
| 2.1 | **Mid-song tempo + time changes** | single initial `bpm` | `Vec<TempoChange{bar,bpm,sig}>`, emit `ctx tempo` per section | M | **critical** | ✅ sprint 510 (`Session.tempo_changes`; emitter splits per-segment sections; switchback 72→144 captured) |
| 2.2 | Section-level transforms with **per-section** values | "first-win" collapse | `SectionTrackRef{track_id, transforms}` — rethink section storage | M–L | high | ✅ sprint 514 (`Session.sections` metadata layer over flat clip timeline; per-track overrides; boundary-union with tempo segments) |
| 2.3 | **`:N` duration semantics** (N beats vs 1/N) | ambiguous; partial workaround | principled fix or explicit visible notation mode | M (cross-cutting) | **foundational** | ✅ sprints 507–509 (chosen: switch default to **musical** `:N`=1/N=4/N beats; core+DAW+tests) |
| 2.4 | Curve shapes (`curve(easing)`, step/bezier) | linear `line{}` only | curve-type enum through parser + emitter + UI | M | medium | ✅ sprints 515–516 (`AutoPoint.curve: CurveKind` Linear/Exp/Log/Step; added `EnvCurve::Step` to core runtime; **bezier deferred** — needs envelope control-point model) |

2.3 touches every pattern. A text-first tool whose notation is ambiguous cannot
be trusted — this moves up the list relative to its size.

## Tier 3 — Routing / mixing (expressive top end)

| # | `.lace` construct | Current | Needed | Effort | Severity | Status |
|---|-------------------|---------|--------|--------|----------|--------|
| 3.1 | **Buses with their own FX** | group tracks fold into members; no FX | extend `is_group` tracks → `Bus` with `effects` + routing | L | high | ✅ sprint 517 (`Session.buses` + `master_mix` matrix; additive — verbatim while unmodified, synthesized when edited) |
| 3.2 | **Sends** (`send(track, bus)`) | none | `Track.sends: Vec<Send>` | M (after 3.1) | high | ✅ sprint 518 (`Track.sends: Vec<Send>`, additive emit) |
| 3.3 | **Sidechain / `duck`** | none | duck rule + param-CV routing | L (after 3.1) | high | ✅ sprint 519 (`Session.ducks: Vec<Duck>`; duck rule round-trips; speculative CV-routing engine deferred) |

Foothold: the existing `group_id` folder-track model is the seam — a bus is a
group that owns an FX chain and a routing matrix. Safely deferred because
Phase 0 preserves these verbatim in the meantime.

## Tier 4 — Synth structure

| # | `.lace` construct | Current | Needed | Effort | Severity | Status |
|---|-------------------|---------|--------|--------|----------|--------|
| 4.1 | **Graph-form synth bodies** (`synth S { node…; out=… }`) | string only; import falls back to saw | structured graph model, not a string blob | L | high (0.1/0.3 already stop the corruption) | ✅ sprint 520 (`Session.graph_synths`: node/mod names + value source-text + out; additive — verbatim while unmodified, synthesized when edited) |

---

## The verification spine

One harness, in CI, graded two ways:

1. **Byte-identical** for preserved regions (Phase 0): import → emit → the
   unmapped block returns character-for-character.
2. **Semantic-equivalent** for editable regions: import → emit → reparse →
   assert AST-equivalence modulo formatting (needs an AST-normalize + compare
   helper).

Corpus = every file in `examples/sketches/` plus `complex.lovelace` (the
90-track stress case). A construct is not "done" until its sketch round-trips
green. This flips the contract at `lace_import.rs:22` from "good enough to load
the sketches" to "lossless against the sketches" and gives a regression net for
Tiers 1–4.

## Recommended sequence

**Phase 0 → 1.1 → 2.3 → 2.1 → 1.2–1.4 → 2.2/2.4 → Tier 3 → 4.1.**

Phase 0 makes the promise true immediately. 1.1 (named patterns) and 2.3 (`:N`)
are the two that make structured composition actually feel structured and
trustworthy. Routing (Tier 3) is the most expressive-but-expensive and is safely
deferred because Phase 0 already preserves it verbatim.
