// The curve a track's automation lane shows.

import { paramRange, type AutoRange } from "./components/AutomationOverlay";
import { effectDef } from "./effects";
import type { AutoPoint, Track } from "./types";

/** Resolve the automation curve a track's `automation_view` key points at:
 *  `"volume"` / `"pan"` (track transforms) or `"fx:<i>:<j>"` (effect `i`'s
 *  param `j`). Returns `null` when the key no longer resolves (e.g. the effect
 *  was removed) — the caller treats that as "no overlay". */
export function resolveAutomationLane(
  track: Track,
  key: string,
): { points: AutoPoint[]; staticValue: number; range: AutoRange } | null {
  if (key.startsWith("fx:")) {
    const [, iStr, jStr] = key.split(":");
    const i = Number(iStr);
    const j = Number(jStr);
    const fx = track.effects?.[i];
    if (!fx) return null;
    const def = effectDef(fx.kind);
    const pdef = def?.params[j];
    if (!pdef) return null;
    const fmt = (v: number) =>
      `${pdef.step >= 1 ? v.toFixed(0) : v.toFixed(2)}${pdef.unit ? ` ${pdef.unit}` : ""}`;
    return {
      points: fx.param_automation?.[j] ?? [],
      staticValue: fx.params[j] ?? pdef.default,
      range: { lo: pdef.min, hi: pdef.max, label: `${def?.label ?? fx.kind} · ${pdef.name}`, fmt },
    };
  }
  return {
    points: track.automation?.[key] ?? [],
    staticValue: key === "pan" ? (track.pan ?? 0) : (track.volume ?? 1),
    range: paramRange(key),
  };
}

