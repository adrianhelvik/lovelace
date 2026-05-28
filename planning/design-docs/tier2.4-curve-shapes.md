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

### Update (Tier 2.4 step half) — Step now honored end-to-end
The runtime gained genuine **step (sample-and-hold)** support, so `CurveKind`
now also carries `Step`:
- Core: `EnvCurve::Step` (`src/stdlib/env.rs`). `from_str` maps `"step"` and the
  alias `"hold"` → Step. `CurveEnvelope::interpolate` short-circuits a step
  segment to return the EARLIER breakpoint's value `v0` for the whole half-open
  interval `[t0, t1)`, jumping to the next value exactly at `t1` (handled by the
  next segment / after-last branches). This is true sample-and-hold: hold
  previous value until the next breakpoint time, then jump — not nearest-neighbor
  and not next-value-early. `Adsr::apply_curve` handles Step too (holds the start
  level for the whole stage, snapping at stage end), and `CurveEnvelope::shape`
  returns `0.0` for Step for exhaustiveness (never reached — `interpolate`
  short-circuits first).
- DAW: `CurveKind::Step` (snake_case serde `"step"`, `#[serde(default)]` keeps
  Linear default — no `.lvld` break). `lace_easing()` → `Some("step")`, so
  `automation_curve_lace` emits `curve("step") { … }`. Linear stays
  byte-identical (`all_linear_points_emit_identical_line_form`).
- Tests: core `test_curve_step_holds_then_jumps` (proves hold-not-interpolate vs
  a Linear control), `test_curve_step_multi_segment`, `test_env_curve_from_str_step`;
  DAW `step_curve_emits_and_renders` + `step_curve_kind_survives_lvld_serde`.

Granularity: per-point field `AutoPoint { beat, value, #[serde(default)] curve }`
describing the interpolation FROM this point. The emitter derives the
**envelope-level** easing from the point set (the runtime only supports one
easing per envelope): all-`Linear` → `line { … }` (byte-identical to today);
any non-`Linear` → `curve(easing) { … }` using the first non-Linear kind found.
Per-point storage is chosen over a wrapper struct because it keeps the `.lvld`
JSON map shape (`HashMap<_, Vec<AutoPoint>>`) identical and adds only a defaulted
field — no serialization break, no caller ripple.

### Bezier — DEFERRED (separable larger item)
Bezier is intentionally NOT implemented. Unlike step/exp/log, it cannot be
expressed within the current envelope model:
- The runtime envelope is `CurveEnvelope { points: Vec<(time, value)>, easing:
  EnvCurve }` — ONE scalar easing for the whole envelope, with only `(t, v)`
  breakpoints. A Bezier segment needs **control points** (handle positions /
  tangents) attached to each segment, which the `(t, v)` point model has nowhere
  to store. So `EnvCurve` cannot gain a meaningful `Bezier` variant the way it
  gained `Step` — `shape(t)` has no access to per-segment handles.
- The `cubic(...)` form seen in some example sketches returns a non-String value
  and is **ignored by the envelope evaluator** (`EnvCurve::from_str` only reads a
  String easing; a non-String falls back to Linear at `dispatch.rs:5651-5653`).
  It is not wired to envelopes today.
- What bezier would require (a real future sprint):
  1. A control-point model on the envelope — e.g. breakpoints carry optional
     `(in_handle, out_handle)` tangents, changing `CurveEnvelope`'s point type
     and the `MakeCurveEnvelope` opcode / parser surface.
  2. A surface syntax to author handles (the existing `curve("easing") { t: v }`
     grammar has no slot for per-point handles).
  3. Cubic-Bezier evaluation in `interpolate` (solve for the curve parameter at a
     given time, then evaluate — De Casteljau or the standard cubic solve).
  4. A DAW model + UI to drag handles, plus serde for the handle data.
  This is a separable, larger item; it is out of scope for the step half and is
  deferred until the envelope gains a control-point representation.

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
