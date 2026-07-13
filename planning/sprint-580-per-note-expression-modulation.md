# Sprint 580 — Per-note expression modulation (`@velocity` in param expressions)

## Goal

Make `@velocity` inside a synth *param expression* actually per-note, so

```
synth s = saw(@pitch) -> lpf(500 + @velocity * 4000, 0.3)
synth s = saw(@pitch) -> amp(@velocity)
```

open the filter / scale the amplitude differently for each note's velocity —
**without** a dedicated special-cased native (`lpf_vel`, `morph_vel`, …).

## The problem (why it was baked)

A synth chain body is compiled to a closure and **executed once** at track
setup (`setup_synth_voices` in `src/vm/dispatch.rs`). The closure receives
`@pitch`, `@gate`, `@velocity` as parameters (slots 1–3, see
`compile_synth` in `src/codegen/emit.rs`). Previously `@velocity` was passed as
a constant `Float(0.8)` placeholder, so an expression like `500 + @velocity*4000`
was fully evaluated by the VM's `Add`/`Mul` opcodes to a single `f32` **before**
the `lpf` native ever saw it. The resulting `Lpf` node had a fixed cutoff; every
voice cloned that fixed node. `@velocity` never varied per note.

The engine clones the whole signal chain once per voice (`SynthVoice::from_template`),
and the only per-note hook is `note_on` pushing `set_param("velocity", v)` /
per-block `set_param("env_mod", …)` into every processor. The shipped workaround
was dedicated natives (`lpf_vel`, `lpf_env`, `morph_vel`, `morph_env`) that store
a coefficient and read those pushes.

## Mechanism chosen: affine `NoteParam` threaded through the VM

Rather than fold `@velocity` to a constant, we thread a symbolic **affine form**
through arithmetic and let the consuming native decompose it into the *existing*
per-note `set_param("velocity")` plumbing.

1. **New value** `Value::NoteParam { base, vel }` (`src/vm/value.rs`) representing
   `base + vel * velocity`, where `velocity` (0..1) is only known at note-on.
   Helpers: `as_affine() -> Option<(base, vel)>` (scalars decompose as
   `(v, 0.0)`), `is_note_param()`, `from_affine(base, vel)` (collapses to plain
   `Float` when `vel == 0`).

2. **Build-time seed**: `setup_synth_voices` now passes
   `@velocity = NoteParam { base: 0.0, vel: 1.0 }` instead of `Float(0.8)`.

3. **Affine arithmetic**: the VM `Add`, `Sub`, `Mul`, `Div`, `Neg` opcodes
   (`src/vm/dispatch.rs`) handle `NoteParam` operands:
   - `Add`/`Sub`: combine coefficients (`base ± base`, `vel ± vel`).
   - `Mul`/`Div` by a scalar: scale both coefficients.
   - The result collapses back to a plain `Float` whenever the velocity
     coefficient is zero, so nothing downstream that expects a scalar changes.

4. **Consuming natives** detect a `NoteParam` argument and wire the velocity
   coefficient into a processor's per-note velocity hook:
   - `lpf(freq_expr, res)`: if `freq_expr` is affine in velocity, build
     `Lpf::new(base, res).with_vel_depth(vel)` — i.e. it becomes *exactly* an
     `lpf_vel` filter, reusing the existing `set_param("velocity")` path.
   - `amp(x)` (new native + `VelGain` processor in `src/audio/graph.rs`): a
     velocity-aware amplitude scaler `gain = base + vel_depth * velocity`,
     recomputed at note-on. `amp(@velocity)` ⇒ `base 0, vel_depth 1`.

The `->` arrow (Signal→Signal connect) wires the upstream oscillator into these
nodes' audio input as usual, so no chain-topology changes were needed.

## What gained the capability, and what didn't

- **Simple-chain synths** (`synth s = ... -> lpf(...)`) — the `Chain` path
  through `setup_synth_voices` — gained per-note `@velocity` in any param
  expression consumed by a velocity-aware native (`lpf`, `amp`). Adding the same
  three lines (`as_affine` → `with_vel_depth`-style wiring) to another native
  extends it there too (e.g. `hpf`, `bpf`, `wavetable` morph position — left for
  a follow-up; the mechanism is ready).
- **`@pitch`** is intentionally *not* made symbolic. It already re-applies per
  note on the oscillator via `note_on`'s `set_param("freq")`, and turning it into
  a `NoteParam` would break oscillator natives (`saw`/`sine`) that expect a
  `Frequency`. Key-tracking a filter off `@pitch` in an arbitrary param remains
  unsupported (documented limit), unchanged from before.
- **Instrument graph path** (`instrument … { … }`) was not touched this sprint;
  it uses a separate lowering (`lower_instrument_body`) and its own per-node
  build. The simple-chain path is what the DAW's synths and the debug tools use,
  and is what the sprint targeted.

## Limits

- **Affine in velocity only.** `500 + @velocity*4000` works; `@velocity*@velocity`
  (nonlinear) cannot be represented and collapses to its value at full velocity
  (`velocity = 1`), a documented degradation rather than an error, so programs
  don't crash.
- Per-note (note-on) resolution, not per-sample — same granularity as `lpf_vel`.
- No regression to the dedicated natives: `lpf_vel`/`lpf_env`/`morph_vel`/
  `morph_env` are untouched and still work (regression test included).

## Verification

- `debug_graph 'saw(440hz) -> lpf(500 + @velocity * 4000)'` builds a real
  `Lpf` node (not a folded constant) wired after the oscillator.
- Rust integration tests (`tests/expressivity.rs`):
  - `velocity_expression_in_lpf_opens_the_cutoff` — vel 1.0 markedly brighter
    than 0.2 (spectra differ).
  - `velocity_expression_in_amp_scales_amplitude` — louder note is louder.
  - `constant_lpf_expression_is_velocity_independent` — no `@velocity` ⇒
    velocity-independent tone (baking regression guard).
  - `lpf_vel_native_still_tracks_velocity` — special-native regression.
- Unit tests for the affine helpers in `src/vm/value.rs`.
- `cargo test` (all green), `pnpm test` + `tsc --noEmit` in `daw/` (unchanged;
  frontend untouched — the sculpting UI could later drop `lpf_vel` in favor of
  emitting the plain-expression form, noted but not refactored this sprint).

## Files touched

- `src/vm/value.rs` — `NoteParam` variant + affine helpers + unit tests.
- `src/vm/dispatch.rs` — affine arithmetic in `Add`/`Sub`/`Mul`/`Div`/`Neg`;
  `NoteParam` seed for `@velocity`; `lpf` + new `amp` native.
- `src/audio/graph.rs` — `VelGain` processor.
- `src/audio/mod.rs` — re-export `VelGain`.
- `src/hir/resolve.rs` — register `amp` builtin.
- `tests/expressivity.rs` — 4 integration tests.
