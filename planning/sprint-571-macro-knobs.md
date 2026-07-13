# Lovelace DAW — Sprint 571: Macro knobs

Sprints 542–553 built the DAW's *see → grab → hear* sound-sculpting surface —
waveform / morph picker, filter XY pad, ADSR handles, per-effect param sliders.
Sprint 570 gave the wavetable its per-note morph drivers. The one piece the
sound-sculpting docs still listed unbuilt: **macro knobs** — a small set of
knobs per track, each mapping one 0..1 position onto one or more underlying
params so a single gesture sweeps a whole timbre. That is this sprint.

A macro is one knob → many params. "Brightness" might open the filter cutoff
`400 → 12000 Hz`, push a shelf-EQ `0 → +6 dB`, and add a touch of drive
`0 → 0.4`, all from one 0..1 sweep. Turn it and every mapped slider moves and
the preview re-voices, exactly as if you'd dragged them by hand.

## Why this is a DAW-layer construct (and the language stays put)

Lovelace has no "macro" concept, and it doesn't need one. A macro **resolves to
concrete param values at knob-turn time** and writes them straight into the same
places a manual edit would — `Track.effects[i].params[j]` for effect targets,
and the instrument expression string (via the sprint-542+ `withChainArg` /
`withEnvelope` / `withMorph` bridges) for synth "sculpt" targets. So by the time
the emitter runs, the resolved numbers already live in the effects / instrument;
the emitter never sees a macro and emits nothing new. The `.lace` output is
byte-identical to hand-dialling those values.

What *does* need to persist is the **abstraction** — the knob positions and the
mappings — so re-opening a project keeps the macros around. That lives in the
session model (`Track.macros`), a pure metadata layer like Tier-1.3 shared
chains or Tier-2.2 sections: it shapes the model, never the language.

This mirrors the arc's own guidance (superset model, DAW-side constructs that
resolve to language primitives) rather than inventing a `macro { … }` syntax the
runtime would have to grow.

## Model

- **`Macro`** = `{ name, value (0..1), mappings }`. **`MacroMapping`** targets
  either an effect param (`kind: "effect"`, `effect` index + `param` index) or a
  synth sculpt param (`kind: "synth"`, `synthParam ∈ {cutoff, resonance, attack,
  decay, sustain, release, morph}`), each with its own `min`/`max` range. Up to
  4 macros per track (`MAX_MACROS`).
- Frontend `daw/src/types.ts`: `Macro` / `MacroMapping` / `SynthMacroParam` +
  `Track.macros?`.
- Rust `daw/src-tauri/src/session.rs`: `Macro` / `MacroMapping` structs +
  `Track.macros: Vec<Macro>` (`#[serde(default)]`, so older `.lvld` files load
  unchanged). The Rust side only carries the data through the save/load
  round-trip — the emitter reads none of it. `synth_param` is
  `#[serde(rename = "synthParam")]` to match the frontend's camelCase JSON.

## Resolution math — `daw/src/macros.ts`

A pure, total module (no Solid, no DOM), so it's unit-testable in isolation:

- `macroValue(pos, min, max) = min + clamp01(pos)·(max − min)` — linear, clamps
  the position, and allows `min > max` (an inverted mapping — the knob up lowers
  the param).
- `resolveMacro(track, macro, pos) → { effects, instrument }` — clones
  `track.effects`, threads the instrument string through each synth mapping's
  `write`, clamps every resolved value to its target's legal range (effect →
  catalog `min/max`; synth → the sculpt param's declared range), and skips stale
  mappings (a removed effect, an out-of-range param) without throwing.
- `applyMacro(track, i, pos)` — the single call the UI makes on a knob move:
  stores the position and resolves every mapping into the track.
- `clampMapping` — clamps a mapping's `min/max` into its target's legal range
  (used whenever a range field is edited or a target is added).
- `pruneMacrosForEffectRemoval(macros, removedIdx)` — the guard rail: drops
  mappings pointing at a removed effect and shifts down the index of mappings
  pointing at a *later* effect, so they keep aiming at the same effect after the
  rack array closes up. Synth mappings are untouched.
- `SYNTH_MACRO_PARAMS` — the sculpt-target catalog (label, range, unit, and the
  `read`/`write` bridge into the instrument string via `synthShape.ts`);
  `availableSynthTargets(expr)` returns only the ones the expression exposes.

## UI — `daw/src/components/MacroPanel.tsx`

A modal (same shell as `EffectRack`), opened from a **macro** button on each
mixer strip (`Mixer.tsx`, next to `fx`). Per macro: a horizontal knob-slider
(consistent with the mixer faders / effect-rack sliders) with a live % readout
and an editable name, plus a mapping list — each row names its target, offers
`min`/`max` number inputs (clamped to the legal range, stepped coarse/fine by
range width, unit-labelled), and a remove button. "Add target" is a dropdown of
every effect param on the rack plus every available synth sculpt param.

Turning the knob calls `onTurnMacro` → `applyMacro`, routed through the same
non-transactional session update the effect-rack / instrument param tweaks use,
so a drag coalesces into one undo step **and** the underlying effect/synth
sliders move and the audio re-voices for free. Add/remove/rename/remap go
through `onChangeMacros` (its own undo step).

### Guard rails, wired in `App.tsx`

- `handleEffectsChainChange` now diffs the effect array by object identity to
  find *removed* effects, and runs `pruneMacrosForEffectRemoval` (highest index
  first) so macro mappings never dangle after a delete. Reorders keep the same
  objects, so they report nothing removed and mappings ride along.
- Deleting a track closes its open macro panel (mirrors the effect rack).
- Range inputs clamp through `clampMapping` on every edit; adding a target seeds
  its range from the param's legal `min/max`.

## Persistence

`Track.macros` serializes with the rest of the session JSON. Save → load through
the Rust `ProjectFile` keeps names, positions, and mappings (the round-trip test
below). Emitted `.lace` carries only the resolved param values — a re-import of
that `.lace` won't reconstruct the macros (there's nothing in the language to
reconstruct from), but re-opening the **project file** keeps them, which is the
contract for every DAW-layer construct in this arc.

## Tests

- **`daw/src/macros.test.ts`** (Vitest, 19 cases): `macroValue` interpolation /
  clamping / inversion; `resolveMacro` writing single + multiple effect targets,
  clamping to the catalog range, skipping stale mappings, not mutating inputs;
  synth targets sweeping cutoff / attack / resonance in the instrument string
  with range clamping; `applyMacro` storing position + resolving in one call and
  no-op on a bad index; `clampMapping` for effect + synth ranges;
  `pruneMacrosForEffectRemoval` dropping + reindexing; `availableSynthTargets`
  listing only present sculpt params.
- **`daw/src-tauri/src/project.rs`**: `track_macros_round_trip_and_default_empty`
  — a track with mixed effect + synth mappings round-trips names / positions /
  mappings; `synthParam` is the camelCase JSON key; a pre-field project loads
  with no macros.

`pnpm test` (137 vitest green), `tsc --noEmit` (clean), and `cargo test` (196
green) all pass.
