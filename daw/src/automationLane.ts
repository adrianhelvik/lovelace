// The curve a track's automation lane shows.

import { paramRange, type AutoRange } from "./components/AutomationOverlay";
import { effectDef } from "./effects";
import { readSoundExpressionEffects } from "./soundExpressionEffects";
import type { AutoPoint, EffectSpec, Track } from "./types";

/** Resolve the automation curve a track's `automation_view` key points at:
 *  `"volume"` / `"pan"` (track transforms) or `"fx:<i>:<j>"` (effect `i`'s
 *  param `j`). Returns `null` when the key no longer resolves (e.g. the effect
 *  was removed) — the caller treats that as "no overlay". */
export function resolveAutomationLane(
  track: Track,
  key: string,
  /** The text of the track's one sound, for a `"sfx:<i>:<j>"` key: value `j`
   *  of effect `i` inside the sound. */
  soundExpression?: string,
): { points: AutoPoint[]; staticValue: number; range: AutoRange } | null {
  const macro = /^macro:(\d+)$/.exec(key);
  if (macro) {
    const knob = track.macros?.[Number(macro[1])];
    if (!knob) return null;
    return {
      points: track.automation?.[key] ?? [],
      staticValue: knob.value,
      range: { lo: 0, hi: 1, label: `Macro · ${knob.name}`, fmt: (v: number) => `${Math.round(v * 100)}%` },
    };
  }
  if (key.startsWith("fx:") || key.startsWith("sfx:")) {
    const [, iStr, jStr] = key.split(":");
    const i = Number(iStr);
    const j = Number(jStr);
    const effects: EffectSpec[] | undefined = key.startsWith("sfx:")
      ? (soundExpression == null ? undefined : readSoundExpressionEffects(soundExpression).effects)
      : track.effects;
    const fx = effects?.[i];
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

