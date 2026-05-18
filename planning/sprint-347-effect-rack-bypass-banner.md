# Lovelace DAW — Sprint 347: Bypass banner inside the EffectRack

Sprint 346 added `master_fx_bypass` with a `line-through` cue on the
mixer's master FX button. But once you opened the master rack to inspect
the chain, nothing in the rack told you the chain was bypassed — the
effects looked fully enabled. The same gap was already true for
per-track `fx_bypass`: the track header's `fx·N` chip had the
line-through cue, but the rack itself did not.

This sprint closes the loop on both surfaces: the EffectRack header now
shows a `· bypassed` suffix when the chain is bypassed, and a one-click
"Bypass chain" / "Re-enable chain" button lives in the rack header next
to the existing "Disable all" button.

## Behaviour

- Open any rack with the chain's bypass flag set (`track.fx_bypass`
  for per-track, `session.master_fx_bypass` for master). The rack
  title now reads `Effect Rack · {name} · bypassed`, with the
  bypassed suffix in muted-text + small caps. The tooltip explains
  "the whole chain is bypassed at emit time — audio currently runs
  dry through this rack".
- A new "Bypass chain" button sits in the rack header (next to
  "Disable all"), toggling the flag without dismantling individual
  effects. When bypassed, the same button reads "Re-enable chain"
  and gets the active-panel background tint.
- Per-effect `enabled` flags inside the chain are untouched by the
  bypass toggle — flipping bypass off restores the chain exactly as
  it was.
- The button + banner appear only when the parent passes
  `onSetChainBypass` (track and master both do now). Older / partial
  call sites without those props still render the rack unchanged.

## Implementation

`daw/src/components/EffectRack.tsx`:
- Two new optional props: `chainBypass?: boolean`,
  `onSetChainBypass?: (bypass) => void`.
- `· bypassed` suffix added to the rack title via `<Show when=…>`.
- New button appended to the rack header, conditional on
  `onSetChainBypass != null`. The "Disable all" button's `ml-auto`
  shifts to it when the bypass button is hidden, so the layout
  doesn't reflow.

`daw/src/App.tsx`:
- Both EffectRack call sites (per-track and master) wire the two
  props: per-track reads `track.fx_bypass` and writes it through
  `setSession`'s track map; master reads `master_fx_bypass` and
  writes it through the existing `setSession` patch.

No backend / schema changes. Both bypass flags already exist
(`Track.fx_bypass` since long ago; `Session.master_fx_bypass` since
sprint 346).

## Not done / follow-ups

- The banner could include an inline button to *click to re-enable*,
  but the same one-click toggle lives in the header right next to
  it. Could add a redundant "click here" affordance if user testing
  shows it's missable.
- No keyboard shortcut for the rack-level bypass yet. Per-track
  bypass has one via the track-header context menu's hotkey scope;
  the rack-internal button is mouse-only.
- The chain-bypass toggle does not undo-coalesce with neighbouring
  param tweaks — each press is its own undo entry. Per-track
  `fx_bypass` lives in the same world, so behavior is consistent.
