import { menuItem, menuSeparator, openContextMenuAt, type MenuItem } from "./contextMenu";
import { alreadyDucks, duckTriggerChoiceLabel, duckTriggerChoices, suggestedDuckTrigger, type DuckTrigger, type PadsOf } from "./trackDucks";
import type { Duck, Track } from "./types";

/** The rows that pick what makes `target` quieter: each other track, and
 *  under a track with a kit each of its pads, "Drums ▸ Kick plays". The
 *  kick pad of a kit comes first, marked "Suggested", and only there. `onPick` receives the
 *  track and, for a pad, its pitch. */
export function duckTriggerItems(
  target: Track,
  tracks: readonly Track[],
  ducks: readonly Duck[],
  padsOf: PadsOf | undefined,
  onPick: (triggerId: number, pad?: number) => void,
): MenuItem[] {
  const row = (choice: DuckTrigger, hint?: string) => {
    const label = `${duckTriggerChoiceLabel(choice, padsOf)} plays`;
    return alreadyDucks(choice.track, target, ducks, choice.pad)
      ? menuItem(label, () => {}, { disabled: true, hint: "Already" })
      : menuItem(label, () => (choice.pad == null ? onPick(choice.track.id) : onPick(choice.track.id, choice.pad)), hint ? { hint } : undefined);
  };
  const suggested = suggestedDuckTrigger(target, tracks, padsOf);
  const offered = suggested && !alreadyDucks(suggested.track, target, ducks, suggested.pad);
  return [
    ...(offered ? [row(suggested, "Suggested"), menuSeparator] : []),
    ...duckTriggerChoices(target, tracks, padsOf)
      .filter((choice) => !offered || choice.track.id !== suggested.track.id || choice.pad !== suggested.pad)
      .map((choice) => row(choice)),
  ];
}

/** The track-menu row "Duck when another track plays…". Choosing it opens a
 *  second menu at the same point with the tracks, and the pads of their kits,
 *  that can make `target` quieter. */
export function duckWhenPlaysItem(
  target: Track,
  tracks: readonly Track[],
  ducks: readonly Duck[],
  at: { x: number; y: number },
  onPick: (triggerId: number, pad?: number) => void,
  padsOf?: PadsOf,
): MenuItem {
  if (duckTriggerChoices(target, tracks).length === 0) {
    return menuItem("Duck when another track plays…", () => {}, { disabled: true, hint: "No other tracks" });
  }
  return menuItem("Duck when another track plays…", () => openContextMenuAt(at.x, at.y, [
    menuItem(`${target.name} gets quieter while…`, () => {}, { disabled: true }),
    menuSeparator,
    ...duckTriggerItems(target, tracks, ducks, padsOf, onPick),
  ]));
}
