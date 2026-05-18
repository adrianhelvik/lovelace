# Lovelace DAW — Sprint 345: Master FX chain presets

The DAW has supported per-track FX-chain presets for a while: right-
click a track header → "Save FX chain as preset…" stores the chain
under `userEffectChains`, and the browser sidebar's preset list can
append any saved chain back to a track. The master rack had no
counterpart — a hand-tuned limiter / EQ / glue-compressor on the
master had to be rebuilt every project.

This sprint adds master-FX-chain preset save + apply, reusing the same
`userEffectChains` storage so the per-track library and the master
library are one set. The surface is the existing right-click submenu
on the mixer's master FX button (sprint 342), so nothing new appears
in the UI tree — the right gestures grow more entries.

## Behaviour

Right-click the mixer's master `FX · N ⌇M` button. The submenu now also
contains:

- **Save master FX chain as preset…** (only when the chain has ≥1
  effect). Prompts for a name, saves the current `master_effects`
  array under `userEffectChains` (default name "Master chain").
- **Append "{preset name}" ({N} fx)** entries — one per saved preset.
  Appends the preset's chain to `master_effects`. The chain is
  `structuredClone`d so the saved version stays immutable.
- The existing automation-jump submenu items (sprint 342) and
  `Open master rack…` fallback remain at the top / bottom of the
  menu, with `menuSeparator` rows splitting the three sections.

The presets are persisted to `localStorage` via the existing
`addUserEffectChain` / `loadUserEffectChains` helpers — the same
library shared with per-track presets, so the user only maintains one
collection.

## Implementation

`daw/src/components/Mixer.tsx`:
- Three new props: `userEffectChains: UserEffectChain[]`,
  `onSaveMasterChainAsPreset: () => void`,
  `onAppendMasterEffectChain: (chain: EffectSpec[]) => void`.
- Extended the existing FX-button context-menu builder with a
  `presetItems` block. Separators are conditional so the menu doesn't
  end up with stacked `———` rows when one of the three sections is
  empty.

`daw/src/App.tsx`:
- Wires the three props at the existing Mixer call site. The save
  handler reuses `addUserEffectChain` (already imported). The append
  handler patches `session.master_effects` directly through
  `setSession`.

No backend / schema changes. The `userEffectChains` array is
`localStorage`-only; persistence is unchanged.

## Not done / follow-ups

- The submenu only **appends** a preset — it doesn't offer "replace
  master chain with…". The per-track menu has the same shape, but a
  "replace" option could be a useful one-click overwrite when the
  user wants to swap chains rather than stack them.
- The save flow uses `window.prompt`. A nicer modal with a
  description field would match how the pattern-manager save UI
  works, but the prompt-only flow is what per-track presets use too,
  so the consistency is intentional for now.
- No way yet to see, from the master submenu, *which* presets have
  been saved from a master chain vs a track chain. That meta is not
  recorded in `UserEffectChain` — they're chain blobs either way. A
  small "(master)" suffix on master-saved presets would require a
  schema change.
