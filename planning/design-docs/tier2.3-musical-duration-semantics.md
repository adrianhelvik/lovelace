# Tier 2.3 — `:N` duration semantics: switch the default to musical notation

## Problem

The bare-number note-duration form `:N` was ambiguous. Historically `:N` meant
**N beats** (integer) while the ratio form `:a/b` meant **`(a/b)·4` beats** (i.e.
already musical: `:1/4` = 1 beat = a quarter note). The two notations disagreed
about what a "quarter note" is:

- `C4:4` played for **4 beats** (a whole note's worth) — surprising, because in
  every other notation system `:4` reads as "a quarter note".
- `C4:1/4` played for **1 beat** — the musically-correct quarter note.

A text-first composition tool whose core duration token reads backwards from
standard music notation cannot be trusted. This is foundational and cross-cutting:
it touches every pattern in the corpus and both the runtime and the DAW.

## Decision (made by the project owner — not re-litigated here)

**Switch the language default to musical notation.** Integer durations flip;
ratio durations are unchanged.

- Integer `:N` ⇒ a **1/N note** ⇒ **`4/N` beats**.
  - `:1` = 4 beats (whole note), `:2` = 2 beats (half), `:4` = 1 beat (quarter),
    `:8` = 0.5 beats (eighth), `:16` = 0.25 beats (sixteenth).
  - Previously `:N` = N beats.
- Ratio `:a/b` ⇒ **`(a/b)·4` beats** — **UNCHANGED** (already musical).
  - `:1/4` = 1 beat, `:1/8` = 0.5 beats.
- **Net effect:** `:4` and `:1/4` now coincide at 1 beat, as a musician expects.

### Float `:x` (rare)

**Decision: floats follow the same `4/x` rule as integers**, with a guard against
`x == 0`.

Rationale: consistency beats a hidden escape hatch. A reader who knows `:4` = a
quarter note should not have to learn that `:4.0` secretly means 4 *beats*. The
"escape hatch for raw beats" already exists and is *explicit and self-documenting*:
the unit-suffixed form `:Nbeats` (`DurationRepr::Beats`), which is untouched. So
`:1.5` now means a 1/1.5 note = `4/1.5` ≈ 2.667 beats (a dotted-half feel), and a
composer who genuinely wants 1.5 raw beats writes `:1.5beats`. `:0` (and `:0.0`)
is guarded: it yields `None`/`unwrap_or(1.0)` rather than dividing by zero into an
infinite/`NaN` duration. A test pins `:0` and `:4.0` behaviour.

### Not affected (carry explicit units)

`:Nbars`, `:Nbeats`, `:Nms`, `:Ns`, sample counts, ADSR/envelope times, and the
DAW clip-length `:Nbars` emitter all carry explicit units and keep their meaning.
Only the **bare-number note-duration form** changes.

## The conversion sites (every place a bare-number duration becomes beats)

Traced from the parser (`:` postfix → `Expr::Integer`/`Expr::Ratio`/`Expr::Float`,
kept as bare `HirExpr::Int`/`Ratio`/`Float` through HIR — they are *not* lowered to
`DurationLiteral`, which is reserved for unit-suffixed forms) through to audio. The
authoritative render path is the VM: `render_to_samples` → `render_chunk_to_samples`
(dispatch.rs). `runtime/pattern.rs` is a secondary/legacy interpreter (only
instantiated in its own tests) but is `pub`-exported, so it is changed too for
consistency.

| # | Site | Role | Old | New |
|---|------|------|-----|-----|
| 1 | `src/vm/dispatch.rs` `duration_value_to_beats` (~:3880) | **Authoritative** runtime scheduler conversion | `Int(n)=>n`, `Float(f)=>f` | `Int(n)=>4/n`, `Float(f)=>4/f` (guard 0); Ratio unchanged |
| 2 | `src/codegen/emit.rs` `estimate_duration_beats_from_expr` (~:2333) | Compile-time **offset advancement** (must match #1 or notes overlap/gap) | `Int(n)=>n`, `Float=>f` | `Int(n)=>4/n`, `Float=>4/f` (guard 0); Ratio unchanged |
| 3 | `src/runtime/pattern.rs` `value_to_beats` (~:127) | Secondary interpreter (exported) | `Int(n)=>n`, `Float=>f` | `Int(n)=>4/n`, `Float=>4/f` (guard 0) |
| 4 | `daw/src-tauri/src/lace_import.rs` `duration_to_beats` (~:894) | DAW importer (`.lace` note dur → beats) | `Integer(n)=>n`, `Float=>f` | `Integer(n)=>4/n`, `Float=>4/f` (guard 0); Ratio unchanged |
| 5 | `daw/src-tauri/src/session.rs` `beats_to_dur` (~:1450) | DAW emitter (beats → `.lace` token) — inverse of #4 | whole beats `:N`, else `/4` ratio | prefer integer `:N` when `N=4/X` clean, else reduced ratio `a/b=X/4` |

`DurationRepr::Beats`/`DurationLiteral::Beats` (sites at value.rs:349, emit.rs:876,
pattern.rs:139, lower.rs:1117) are the explicit `Nbeats` unit and are **left alone**.

## DAW round-trip invariant

`beats_to_dur(x)` then re-evaluating (importer #4) yields `x`.

- Emit integer `:N` when `N = 4/X` is a clean positive integer
  (`X ∈ {4, 2, 1, 0.5, 0.25, 0.125, …}` → `:1, :2, :4, :8, :16, :32`).
- Otherwise emit the reduced ratio `:a/b` with `a/b = X/4` (so importer's `·4`
  recovers `X`). Covers triplets and odd lengths (e.g. 3 beats → `3/4`, 1/3 beat
  → `1/12`).

The Phase 0 golden round-trip harness and Tier 1.1 pattern-reuse tests stay green
because importer (#4) and emitter (#5) still agree — they just agree on the new
convention. "Render non-silent" tests stay green: durations are still positive.

## Consequences

- **Breaking, intentional.** Existing sketches reinterpret: a note written `:4`
  now lasts 1 beat instead of 4. Per owner guidance the corpus is not precious and
  is not migrated by ear — it must only still parse and render non-silent.
- Core-crate duration tests that hard-coded the old beat counts are updated to the
  new musical truth (deliberately, with rationale), never by asserting known-wrong
  values.
- New `examples/` sketches demonstrate the correct notation (a 4/4 bar of quarter
  notes `C4:4 D4:4 E4:4 F4:4` lasting exactly one bar).
