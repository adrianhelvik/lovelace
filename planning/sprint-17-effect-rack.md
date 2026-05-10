# Lovelace DAW — Sprint 17: Per-track effect rack

A device-rack-style UI for adding post-instrument effects to a track, without
hand-editing the synth expression.

## Behaviour

- Each track header has an `fx` / `fx·N` button that opens the Effect Rack modal
  (same modal pattern as the Instrument Library).
- The rack shows the track's effect chain in order; each effect card has a
  description, parameter sliders (double-click resets a param to its default),
  and ↑ / ↓ / ✕ controls. `+ Add effect` picks from a catalog.
- The effect chain is appended to the synth body: `<instrument> -> kind(p1, p2,
  …) -> …`, applied in declaration order *after* the instrument expression
  (including any envelope it ends with).
- Persisted in the `.lvld` project (`track.effects`, serde default `[]`).
- Param tweaks coalesce in undo history; add/remove/reorder is its own step.

## Catalog (v1)

`lpf`, `hpf`, `drive`, `saturate`, `bitcrush`, `chorus`, `tremolo`, `delay`,
`reverb` — all positional-argument calls. Every kind is covered by
`session::tests::catalog_effect_kinds_render_in_a_chain`; if a kind ever stops
rendering, drop it from `daw/src/effects.ts`.

## Implementation

- `daw/src-tauri/src/session.rs`: `EffectSpec { kind, params: Vec<f64> }`,
  `Track.effects: Vec<EffectSpec>` (`#[serde(default)]`), emitter appends
  `EffectSpec::to_call()` to the synth body. Tests: append shape, bare
  instrument when empty, the catalog render check.
- `daw/src/effects.ts`: the catalog (`kind`, `label`, `description`, `params`
  with name/unit/min/max/step/default) + `createDefaultEffect`.
- `daw/src/components/EffectRack.tsx`: the modal.
- `daw/src/types.ts`, `App.tsx`, `Arrangement.tsx`, `TrackHeader.tsx`: the
  `EffectSpec` type, `effectRackTrackId` state, `handleEffectsParamChange` /
  `handleEffectsChainChange`, the `fx` trigger button, prop threading.

## Not done / follow-ups

- No per-effect bypass toggle (just remove it).
- Effects use positional args only — named-arg effects (`eq`, named-vowel
  `formant`, etc.) aren't in the catalog yet.
- The base instrument is still edited as a raw expression (or via the Instrument
  Library); the rack only manages the appended chain — it doesn't parse the
  instrument expression.
- No drag-to-reorder (uses ↑/↓ buttons).
