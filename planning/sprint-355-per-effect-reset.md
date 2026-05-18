# Lovelace DAW — Sprint 355: Per-effect reset to defaults

The Effect Rack already supports per-param double-click reset (the
slider drops back to its catalog default). Resetting every param on
a single effect meant double-clicking each slider in turn — fine for
2-param effects, tedious for 6+-param ones (the ladder filter,
deesser, reverb…). This sprint adds a ↺ button on each effect row
that snaps every param back to its factory default in one click,
preserving the effect's enabled flag and any automation curves.

## Behaviour

- New ↺ chip-button between the existing ⇄ (replace) and ✕ (remove)
  buttons in the per-effect header row.
- Click resets every param on that effect to `createDefaultEffect(kind)`
  — same defaults the catalog uses when adding a fresh effect.
- `enabled` flag and `param_automation` map are preserved. (Automation
  curves keep overriding the static values they already overrode;
  the reset only affects the slider-controlled static path.)
- One undo step (routed through `onChangeChain` so the param-vector
  change is grouped as a single coalescable history entry).

## Implementation

`daw/src/components/EffectRack.tsx`:
- New `resetEffect(idx)` helper: builds a fresh
  `createDefaultEffect(old.kind)`, copies its `params` array onto the
  existing effect (keeping `enabled` / `param_automation`).
- Header row gains a ↺ button calling `resetEffect(idx())`.
- The length guard (`fresh.params.length !== old.params.length`)
  defensively skips the reset if the catalog shape for `old.kind`
  changed since the effect was created — same approach the replace-
  mode swap uses to decide whether to keep `param_automation`.

No backend / schema changes. ~25 LOC.

## Not done / follow-ups

- The button doesn't ask for confirmation. For a single effect this
  is fine (undo recovers it); a "reset every effect on this rack"
  bulk action *should* confirm.
- The reset doesn't clear the effect's `param_automation` — that's
  intentional (curves are bigger investments than slider tweaks).
  Could grow a Shift-click variant that also drops automation.
