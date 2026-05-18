# Lovelace DAW — Sprint 349: Mixer strip fx chip parity

Sprint 344 brought the mixer strip's `fx N` button up to par with the
track header on automation cues. Sprint 348 then layered preset save /
append / bypass entries onto the track-header chip's right-click
submenu. The mixer strip's chip lagged behind again — its submenu still
only had automation entries + open-rack.

This sprint copies the four-section layout to the mixer strip so all
three FX surfaces (track header, master strip, mixer strip) carry
identical right-click submenus:

1. Show / Hide {effect} · {param} automation (per automated param)
2. Save FX chain as preset… + Append "{preset}" entries
3. Bypass / Re-enable FX chain
4. Open effect rack…

## Behaviour

Right-click any per-track strip's `fx N ⌇M` button. The submenu now
opens with the same four sections the track header and master strip
expose (sprints 343/345/346/348). The handler shapes match the
track-header chip's exactly so the two surfaces feel like the same
control surfaced twice.

## Implementation

`daw/src/components/Mixer.tsx`:
- Three new props: `onSaveTrackChainAsPreset`,
  `onAppendEffectChainToTrack`, `onToggleTrackFxBypass`.
- Extended the existing per-strip `fx N` `onContextMenu` builder with
  `presetItems` + `bypassItem` blocks. Same `MenuItem | typeof
  menuSeparator | false` shape sprint 348 introduced on the track
  header.

`daw/src/App.tsx`:
- Wires the three new props at the Mixer call site. The save handler
  reuses `handleSaveTrackChainAsPreset` (already exists). The append
  handler reads the track, structuredClones the chain, writes back
  through `handleEffectsChainChange`. The bypass handler patches
  `track.fx_bypass` directly.

No backend / schema changes.

## Not done / follow-ups

- Three surfaces now duplicate the same four-section submenu
  construction (~50 LOC each). A shared helper would clean this up
  — the right shape is probably `buildFxChipSubmenu(opts)` taking
  the four handler families + the current automation-view + a flag
  for "master vs track" wording. Worth extracting once a fourth
  surface lands.
- Sprint 347 added the in-rack bypass banner. The mixer-strip chip
  still shows only "fx N" with line-through; could surface the
  same `· bypassed` suffix if the strip had space. Probably not
  worth the visual noise.
