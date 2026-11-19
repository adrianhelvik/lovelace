import { menuItem, menuSeparator, openContextMenuAt, type MenuItem } from "./contextMenu";
import { alreadyDucks, duckTriggerChoices } from "./trackDucks";
import type { Duck, Track } from "./types";

/** The track-menu row "Duck when another track plays…". Choosing it opens a
 *  second menu at the same point with the tracks that can make `target`
 *  quieter. `onPick` receives the track chosen. */
export function duckWhenPlaysItem(
  target: Track,
  tracks: readonly Track[],
  ducks: readonly Duck[],
  at: { x: number; y: number },
  onPick: (triggerId: number) => void,
): MenuItem {
  const choices = duckTriggerChoices(target, tracks);
  if (choices.length === 0) {
    return menuItem("Duck when another track plays…", () => {}, { disabled: true, hint: "No other tracks" });
  }
  return menuItem("Duck when another track plays…", () => openContextMenuAt(at.x, at.y, [
    menuItem(`${target.name} gets quieter while…`, () => {}, { disabled: true }),
    menuSeparator,
    ...choices.map((trigger) => alreadyDucks(trigger, target, ducks)
      ? menuItem(`${trigger.name} plays`, () => {}, { disabled: true, hint: "Already" })
      : menuItem(`${trigger.name} plays`, () => onPick(trigger.id))),
  ]));
}
