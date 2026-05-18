# Lovelace DAW — Sprint 348: Track fx chip parity with master

Sprint 343 added a right-click submenu to the track header's `fx·N ⌇M`
chip with automation-jump entries. Sprint 345 added preset save/append
to the master strip's equivalent. Sprint 346 added bypass toggle on
the master strip. The track chip lagged behind on both — its submenu
only had automation entries + an open-rack fallback.

This sprint brings the track chip's submenu up to parity:

- Save FX chain as preset
- Append preset (one entry per saved chain)
- Bypass / Re-enable chain toggle

Now both surfaces (track + master) expose the same four submenu
sections in the same order: automation, presets, bypass, open-rack.

## Behaviour

Right-click the track header's `fx·N ⌇M` chip. The submenu now layers:

1. **Show / Hide {effect} · {param} automation** — one per automated
   FX param (unchanged from sprint 343).
2. **Save FX chain as preset…** — same handler the track context
   menu uses; only shown when the chain has ≥1 effect.
3. **Append "{preset name}" ({N} fx)** entries — one per saved
   user-effect-chain preset; chain is structuredCloned before
   append (matches the browser-sidebar's apply gesture).
4. **Bypass / Re-enable FX chain** — toggles `track.fx_bypass`;
   only shown when the chain has ≥1 effect.
5. **Open effect rack…** — the existing dead-end-proof fallback.

`menuSeparator` rows are conditional so empty sections don't leave
stacked dividers.

## Implementation

`daw/src/components/TrackHeader.tsx`:
- Three new props: `userEffectChains`, `onAppendEffectChain`, plus
  reuses the existing `onSaveChainAsPreset` and `onToggleFxBypass`
  (already wired through from the broader track context menu).
- Extended the existing fx-chip `onContextMenu` builder with
  `presetItems` + `bypassItem` blocks. Same `MenuItem | typeof
  menuSeparator | false` shape used by the master strip.

`daw/src/components/Arrangement.tsx`:
- Two pass-through props (`userEffectChains`, `onAppendEffectChain`)
  added to the TrackHeader call site.

`daw/src/App.tsx`:
- Passes both props to `Arrangement`. The append handler shares the
  same shape as the master's: read `track.effects`, structuredClone
  the preset chain, write back via `handleEffectsChainChange`.

No backend / schema changes. The preset library already lives in
`localStorage` (sprint 345), and `track.fx_bypass` already exists.

## Not done / follow-ups

- The master and track submenus now share the four-section layout
  but their bodies are duplicated (about 60 LOC each). A shared
  helper builder would de-duplicate, but the two surfaces also differ
  on labels ("master" vs no qualifier), so the abstraction would
  carry small flags. Not worth it yet.
- The track-header *context menu* (right-click anywhere on the
  header, not just the chip) still has its own "Show … automation"
  entries that duplicate what the chip submenu offers. De-dup is a
  separate UX call — the two surfaces serve slightly different
  audiences (chip = "I want a chain action right now"; header = "the
  whole track's menu").
- The append entries don't show a preview of the preset's effect
  list. A nested submenu showing each effect kind could land later.
