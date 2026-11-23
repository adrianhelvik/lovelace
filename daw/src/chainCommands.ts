// Saved effect chains in the command palette.

import { createDefaultEffect, effectCatalog, type UserEffectChain } from "./effects";
import { EQUALIZER_KIND, bandParams } from "./equalizer";
import type { EffectSpec } from "./types";
import type { EffectOwner } from "./patchGraph";
import type { PanelSubject } from "./trackPanel";

/** The place "Add chain" puts a saved chain: the track, bus or master the
 *  Track panel shows, or else the one selected track. Null when there is
 *  neither. */
export function chainDestination(panel: PanelSubject | null, selectedTrackId: number | null): EffectOwner | null {
  if (panel && panel.kind !== "sound") return panel;
  return selectedTrackId == null ? null : { kind: "track", trackId: selectedTrackId };
}

/** One palette entry per saved chain. */
export function chainCommands(chains: readonly UserEffectChain[]): { id: string; label: string; chain: UserEffectChain }[] {
  return chains.map((chain) => ({ id: `add-chain:${chain.name}`, label: `Add chain: ${chain.name}`, chain }));
}

/** One palette entry per effect, and one for an EQ with its low cut on. Each
 *  makes a new effect. `focus` is the accessible name of the control that
 *  gets focus after the effect is added. */
export function addEffectCommands(): { id: string; label: string; keywords: string; effect: () => EffectSpec; focus?: string }[] {
  const lowCut = {
    id: "low-cut", label: "Add low cut", keywords: "eq equalizer high-pass hpf rumble bass filter",
    effect: () => {
      const effect = createDefaultEffect(EQUALIZER_KIND);
      effect.params[bandParams(0).on] = 1;
      return effect;
    },
    focus: "Frequency value",
  };
  const perEffect = effectCatalog().map((def) => ({
    id: def.kind, label: `Add ${def.label}`, keywords: `effect fx ${def.category ?? ""} ${def.kind}`.trim(),
    effect: () => createDefaultEffect(def.kind),
  }));
  return [...perEffect, lowCut];
}
