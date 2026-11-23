import { menuItem, menuSeparator, menuSubmenu, type MenuItem } from "./contextMenu";
import { effectDef } from "./effects";
import { readSoundExpressionEffects } from "./soundExpressionEffects";
import type { AutoPoint, EffectSpec, Track } from "./types";

/** A value of a track that a curve over its lane can set. `key` is the
 *  track's `automation_view` key for it. */
export interface CurveTarget {
  key: string;
  group: "Mix" | "Macros" | "Sound" | "Effects";
  /** What the person calls it: "Volume", "Reverb · mix". */
  label: string;
  /** A curve sets it now. A curve needs two points. */
  hasCurve: boolean;
}

const drawn = (points: AutoPoint[] | undefined) => (points?.length ?? 0) >= 2;

function effectTargets(effects: readonly EffectSpec[], prefix: "fx" | "sfx", group: CurveTarget["group"]): CurveTarget[] {
  return effects.flatMap((fx, i) => {
    const def = effectDef(fx.kind);
    return (def?.params ?? []).map((param, j) => ({
      key: `${prefix}:${i}:${j}`,
      group,
      label: `${def?.label ?? fx.kind} · ${param.name}`,
      hasCurve: drawn(fx.param_automation?.[j]),
    }));
  });
}

/** Every value of `track` a curve can set: its volume and pan, its macros,
 *  the effects inside its sound, and its own effects. `soundExpression` is
 *  the text of the track's one sound, when it has one. */
export function curveTargets(track: Track, soundExpression?: string): CurveTarget[] {
  return [
    { key: "volume", group: "Mix", label: "Volume", hasCurve: drawn(track.automation?.volume) },
    { key: "pan", group: "Mix", label: "Pan", hasCurve: drawn(track.automation?.pan) },
    ...(track.macros ?? []).map((macro, i): CurveTarget => ({
      key: `macro:${i}`, group: "Macros", label: macro.name, hasCurve: drawn(track.automation?.[`macro:${i}`]),
    })),
    ...(soundExpression == null ? [] : effectTargets(readSoundExpressionEffects(soundExpression).effects, "sfx", "Sound")),
    ...effectTargets(track.effects ?? [], "fx", "Effects"),
  ];
}

/** The menu that shows one of `targets` as a curve over the lane. A dot
 *  marks the values a curve sets. The value shown now hides on a second
 *  pick. */
export function curveMenu(targets: readonly CurveTarget[], shown: string | undefined, show: (key: string | undefined) => void): MenuItem[] {
  const item = (target: CurveTarget) => menuItem(`${target.hasCurve ? "● " : ""}${target.label}`,
    () => show(shown === target.key ? undefined : target.key), { hint: shown === target.key ? "shown" : undefined });
  const group = (name: CurveTarget["group"]) => menuSubmenu(name, targets.filter((t) => t.group === name).map(item),
    { hint: targets.some((t) => t.group === name && t.hasCurve) ? "●" : undefined });
  const items: Array<MenuItem | false | undefined> = [
    shown != null && menuItem("Hide the curve", () => show(undefined), { hint: "Esc" }),
    shown != null && menuSeparator,
    ...targets.filter((t) => t.group === "Mix").map(item),
    group("Macros"),
    group("Sound"),
    group("Effects"),
  ];
  return items.filter((entry): entry is MenuItem => !!entry);
}
