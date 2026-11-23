// Saved effect chains in the command palette.

import type { UserEffectChain } from "./effects";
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
