# Tier 2.4 — Curve shapes for DAW automation

## Problem
DAW parameter automation (`Vec<AutoPoint { beat, value }>`) is always emitted as a
linear `line { t: v, … }` envelope. The Lovelace runtime supports non-linear
envelope shapes via `curve(easing) { … }`, but the DAW can neither represent nor
emit them, so non-linear automation is impossible to author from the DAW model.

## Ground truth — what the runtime actually honors
- Surface forms: `line { t: v, … }` (linear) and `curve(easing) { t: v, … }`.
  - `src/parser/ast.rs:564-572`, `src/parser/expr.rs:1200-1233`.
- `curve(...)` easing is a **string** argument resolved by `EnvCurve::from_str`.
  - `src/vm/dispatch.rs:5650-5656`.
- Accepted easing names (`src/stdlib/env.rs:22-28`):
  - `"exp"` / `"exponential"` → Exponential
  - `"log"` / `"logarithmic"` → Logarithmic
  - anything else → Linear (the fallback)
- Granularity: **per-envelope** — `CurveEnvelope { points, easing }`
  (`src/stdlib/env.rs:699-701`). One easing shapes the whole envelope.
- There is **no step/hold and no bezier** at the envelope level. The
  `EasingFn::{Step,EaseIn,EaseOut,EaseInOut,Exponential}` enum
  (`src/runtime/context.rs:13-26`) belongs to `ramp()`/`Transition`, a different
  audio-rate path — NOT to `curve(...)` envelopes. The planning doc's
  "step/bezier" is aspirational relative to the runtime; emitting them would
  produce `.lace` the runtime silently flattens to Linear.

## Decision
`CurveKind` mirrors EXACTLY what the runtime honors for envelopes:
`Linear` (default), `Exponential`, `Logarithmic`. No Step/Bezier — emitting an
unhonored form would be a silent lie (the runtime's `from_str` fallback would
flatten it to Linear with no warning).

Granularity: per-point field `AutoPoint { beat, value, #[serde(default)] curve }`
describing the interpolation FROM this point. The emitter derives the
**envelope-level** easing from the point set (the runtime only supports one
easing per envelope): all-`Linear` → `line { … }` (byte-identical to today);
any non-`Linear` → `curve(easing) { … }` using the first non-Linear kind found.
Per-point storage is chosen over a wrapper struct because it keeps the `.lvld`
JSON map shape (`HashMap<_, Vec<AutoPoint>>`) identical and adds only a defaulted
field — no serialization break, no caller ripple.

## Emitter
`automation_curve_lace` returns `line { … }` when every point is Linear (default),
else `curve(<easing>) { … }`. Linear output stays byte-identical, so every
existing `line { … }` test/golden stays green. `eval_breakpoints` (master+track
pan combine) stays linear: it samples a track curve at the master curve's
breakpoint beats to produce a NEW combined point set; the per-segment shape is
re-derived at emit, and combining two differently-eased curves has no single
correct easing anyway. Documented as an accepted linear-combine.

## Importer
`call_to_transform` (`lace_import.rs:1435`) only extracts numeric literals — it
never imported `line`/`curve` envelopes into AutoPoints (automation curves are
DAW-authored). Out of scope to add full envelope import here; ensured no
regression. Round-trip evidence is emit→reparse(lovelace parser)→render.

## Round-trip / tests
- Linear byte-identical: existing line tests unchanged.
- New: a `curve(exponential)` and `curve(logarithmic)` envelope emit the right
  surface form, parse under the lovelace parser, and render non-silent.

## Frontend (out of scope, enumerated)
- Per-point (or per-curve) shape picker: Linear / Exponential / Logarithmic.
- Curve-editor must draw non-linear segments (exp/log easing) instead of straight
  lines between breakpoints; reuse the runtime's `CurveEnvelope::shape` math.
- `.lvld` already carries `curve` per point (defaulted), so the UI can read/write
  it without a migration.
