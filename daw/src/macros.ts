// Macro knobs — one 0..1 knob sweeping a whole timbre.
//
// A *macro* maps a single normalized knob position (0..1) onto one or more
// underlying parameters — effect-rack params on the track, or the synth
// "sculpt" params (filter cutoff/resonance, ADSR, wavetable morph) — each with
// its own min/max range. Turning the knob resolves every mapping and writes the
// resolved value straight into the track's `effects` params and `instrument`
// string, so the sliders those params own move with it and the preview
// re-voices exactly as a manual edit would.
//
// Macros are a **pure DAW-layer construct**: they resolve to concrete param
// values at knob-turn time, so the emitted Lovelace already carries the resolved
// numbers. The language is unchanged. The mappings + knob positions persist in
// the session JSON (see `Track.macros`) so the abstraction survives save/load.

import type { AutoPoint, EffectSpec, Macro, MacroMapping, SynthMacroParam, Track } from "./types";
import { readSoundExpressionEffects, writeSoundExpressionEffects } from "./soundExpressionEffects";
import { effectDef } from "./effects";
import {
  extractEnvelope,
  extractFilter,
  extractMorph,
  withChainArg,
  withEnvelope,
  withMorph,
  type Envelope,
} from "./synthShape";

function clamp(n: number, lo: number, hi: number): number {
  return Math.min(hi, Math.max(lo, n));
}
function clamp01(n: number): number {
  return clamp(n, 0, 1);
}

/** Linear interpolation from a 0..1 knob position across [`min`, `max`]. The
 *  position is clamped to [0,1]; `min > max` is allowed (an inverted mapping,
 *  where turning the knob up lowers the param). */
export function macroValue(position: number, min: number, max: number): number {
  return min + clamp01(position) * (max - min);
}

// ── synth sculpt targets ────────────────────────────────────────────────────

/** A synth "sculpt" parameter a macro can drive, with its legal range and the
 *  read/write bridge into the instrument expression string. `read` returns null
 *  when the target isn't present (or is modulated) in the current expression. */
export interface SynthMacroParamDef {
  param: SynthMacroParam;
  label: string;
  /** Legal range — mapping min/max clamp into this. */
  min: number;
  max: number;
  unit?: string;
  read: (expr: string) => number | null;
  write: (expr: string, value: number) => string;
}

function withEnvField(expr: string, field: keyof Envelope, value: number): string {
  const env = extractEnvelope(expr);
  if (!env) return expr;
  return withEnvelope(expr, { ...env, [field]: value });
}

export const SYNTH_MACRO_PARAMS: readonly SynthMacroParamDef[] = [
  {
    param: "cutoff",
    label: "Filter cutoff",
    min: 20,
    max: 20000,
    unit: "Hz",
    read: (e) => extractFilter(e)?.cutoff ?? null,
    write: (e, v) => {
      const f = extractFilter(e);
      if (!f?.srcFn) return e;
      return withChainArg(e, f.srcFn, "freq", 0, v);
    },
  },
  {
    param: "resonance",
    label: "Filter resonance",
    min: 0,
    max: 1,
    read: (e) => extractFilter(e)?.res ?? null,
    write: (e, v) => {
      const f = extractFilter(e);
      if (!f?.srcFn) return e;
      return withChainArg(e, f.srcFn, f.resKey ?? "res", f.resIndex ?? 1, v);
    },
  },
  {
    param: "attack",
    label: "Amp attack",
    min: 0,
    max: 4,
    unit: "s",
    read: (e) => extractEnvelope(e)?.attack ?? null,
    write: (e, v) => withEnvField(e, "attack", v),
  },
  {
    param: "decay",
    label: "Amp decay",
    min: 0,
    max: 4,
    unit: "s",
    read: (e) => extractEnvelope(e)?.decay ?? null,
    write: (e, v) => withEnvField(e, "decay", v),
  },
  {
    param: "sustain",
    label: "Amp sustain",
    min: 0,
    max: 1,
    read: (e) => extractEnvelope(e)?.sustain ?? null,
    write: (e, v) => withEnvField(e, "sustain", v),
  },
  {
    param: "release",
    label: "Amp release",
    min: 0,
    max: 4,
    unit: "s",
    read: (e) => extractEnvelope(e)?.release ?? null,
    write: (e, v) => withEnvField(e, "release", v),
  },
  {
    param: "morph",
    label: "Wavetable morph",
    min: 0,
    max: 1,
    read: (e) => extractMorph(e)?.morph ?? null,
    write: (e, v) => withMorph(e, v),
  },
];

export function synthParamDef(param: SynthMacroParam): SynthMacroParamDef | undefined {
  return SYNTH_MACRO_PARAMS.find((p) => p.param === param);
}

/** The sculpt params actually present in `instrument` (a filter/envelope/morph
 *  the expression exposes) — the candidate synth targets for a new mapping. */
export function availableSynthTargets(instrument: string): SynthMacroParamDef[] {
  return SYNTH_MACRO_PARAMS.filter((p) => p.read(instrument) != null);
}

// ── mapping range clamping ──────────────────────────────────────────────────

/** The legal [min, max] for a mapping's target: the effect param's catalog
 *  range, or the synth param's declared range. `null` when the target no longer
 *  resolves (a removed effect / a param out of range). */
export function mappingParamRange(
  mapping: MacroMapping,
  track: Track,
): { min: number; max: number } | null {
  if (mapping.kind === "effect" || mapping.kind === "sound") {
    const fx = (mapping.kind === "sound" ? readSoundExpressionEffects(track.instrument).effects : track.effects ?? [])[mapping.effect ?? -1];
    if (!fx) return null;
    const def = effectDef(fx.kind);
    const pdef = def?.params[mapping.param ?? -1];
    if (!pdef) return null;
    return { min: pdef.min, max: pdef.max };
  }
  const def = mapping.synthParam ? synthParamDef(mapping.synthParam) : undefined;
  return def ? { min: def.min, max: def.max } : null;
}

/** Clamp a mapping's `min`/`max` into its target's legal range. A no-op when the
 *  target can't be resolved (the caller keeps the mapping's stored values). */
export function clampMapping(mapping: MacroMapping, track: Track): MacroMapping {
  const range = mappingParamRange(mapping, track);
  if (!range) return mapping;
  return {
    ...mapping,
    min: clamp(mapping.min, range.min, range.max),
    max: clamp(mapping.max, range.min, range.max),
  };
}

// ── resolution ──────────────────────────────────────────────────────────────

/** Resolve every mapping of `macro` at knob position `position` against
 *  `track`, returning the updated effect params + instrument string. Pure: it
 *  clones `track.effects` and threads the instrument string through the
 *  synth-write bridges. Effect values clamp to the catalog range; synth values
 *  clamp to the sculpt param's range. Stale mappings (a removed effect / an
 *  absent sculpt param) are skipped, never throwing. */
export function resolveMacro(
  track: Track,
  macro: Macro,
  position: number,
): { effects: EffectSpec[]; instrument: string } {
  const effects: EffectSpec[] = (track.effects ?? []).map((fx) => ({
    ...fx,
    params: [...fx.params],
  }));
  let instrument = track.instrument;

  for (const mapping of macro.mappings) {
    const raw = macroValue(position, mapping.min, mapping.max);
    if (mapping.kind === "effect") {
      const ei = mapping.effect ?? -1;
      const pi = mapping.param ?? -1;
      const fx = effects[ei];
      if (!fx || pi < 0 || pi >= fx.params.length) continue;
      const pdef = effectDef(fx.kind)?.params[pi];
      fx.params[pi] = pdef ? clamp(raw, pdef.min, pdef.max) : raw;
    } else if (mapping.kind === "sound") {
      const inSound = readSoundExpressionEffects(instrument).effects;
      const target = inSound[mapping.effect ?? -1];
      const pi = mapping.param ?? -1;
      if (!target || pi < 0 || pi >= target.params.length) continue;
      const pdef = effectDef(target.kind)?.params[pi];
      const params = target.params.map((v, i) => (i === pi ? (pdef ? clamp(raw, pdef.min, pdef.max) : raw) : v));
      instrument = writeSoundExpressionEffects(instrument, inSound.map((e, i) => (i === mapping.effect ? { ...e, params } : e)));
    } else if (mapping.kind === "synth" && mapping.synthParam) {
      const def = synthParamDef(mapping.synthParam);
      if (!def) continue;
      instrument = def.write(instrument, clamp(raw, def.min, def.max));
    }
  }

  return { effects, instrument };
}

/** Apply a macro at `position`: return a new `track` with the knob position
 *  stored on the macro and every mapping resolved into `effects` + `instrument`.
 *  The single call the UI uses when a macro knob moves. */
export function applyMacro(track: Track, macroIndex: number, position: number): Track {
  const macros = track.macros ?? [];
  const macro = macros[macroIndex];
  if (!macro) return track;
  const pos = clamp01(position);
  const { effects, instrument } = resolveMacro(track, macro, pos);
  const nextMacros = macros.map((m, i) => (i === macroIndex ? { ...m, value: pos } : m));
  return { ...track, macros: nextMacros, effects, instrument };
}

// ── guard rails ─────────────────────────────────────────────────────────────

/** Rewrite a track's macros after the effect at `removedIndex` is deleted from
 *  the rack: drop every mapping that pointed at it, and shift down the effect
 *  index of mappings that pointed at a later effect (so they keep pointing at
 *  the same effect after the array closes up). Synth mappings are untouched. */
export function pruneMacrosForEffectRemoval(macros: Macro[], removedIndex: number): Macro[] {
  return macros.map((macro) => ({
    ...macro,
    mappings: macro.mappings
      .filter((m) => !(m.kind === "effect" && m.effect === removedIndex))
      .map((m) =>
        m.kind === "effect" && (m.effect ?? 0) > removedIndex
          ? { ...m, effect: (m.effect ?? 0) - 1 }
          : m,
      ),
  }));
}

/** A fresh macro with a sensible default name and no mappings. */
export function emptyMacro(index: number): Macro {
  return { name: `Macro ${index + 1}`, value: 0, mappings: [] };
}

// ── MIDI CC learn (sprint 579) ────────────────────────────────────────────────

/** The sustain-pedal controller — never bindable to a macro (it drives the
 *  live-play sustain logic; a knob would fight the pedal). Learn ignores it. */
export const RESERVED_CC = 64;

/** Map a raw 0..127 MIDI CC value to a 0..1 knob position: `value / 127`,
 *  clamped. 0 → 0, 64 → ~0.504, 127 → 1. */
export function ccToPosition(value: number): number {
  return clamp01(value / 127);
}

/** The index of the macro bound to controller `cc`, or `-1` if none is. */
export function macroBoundToCc(macros: readonly Macro[], cc: number): number {
  return macros.findIndex((m) => m.cc === cc);
}

/** Bind controller `cc` to the macro at `macroIndex`, **stealing** it from any
 *  other macro on the same track that already held it (a CC drives at most one
 *  macro per track — the conflict rule). Returns a new array; a no-op (same
 *  reference contents) when the index is out of range or the CC is reserved. */
export function bindMacroCc(macros: Macro[], macroIndex: number, cc: number): Macro[] {
  if (cc === RESERVED_CC) return macros;
  if (macroIndex < 0 || macroIndex >= macros.length) return macros;
  return macros.map((m, i) => {
    if (i === macroIndex) return { ...m, cc };
    // Steal: any *other* macro holding this CC loses it.
    if (m.cc === cc) {
      const { cc: _drop, ...rest } = m;
      return rest;
    }
    return m;
  });
}

/** One coalesced macro move: the latest position for a `(trackId, macroIndex)`. */
export interface MacroCcMove {
  trackId: number;
  macroIndex: number;
  position: number;
}

/** Coalesces a dense incoming CC stream into at most one move per macro per
 *  flush. A hardware knob emits many CC messages per animation frame; resolving
 *  every one would thrash the audio graph. `push` overwrites the pending value
 *  for a macro so the **latest** wins, and `drain` returns and clears the batch.
 *  The final value is never dropped — whatever's pending at flush time is
 *  returned, and the caller flushes every frame. Pure (no rAF, no DOM) so the
 *  last-value-wins contract is unit-testable; App.tsx owns the rAF that flushes
 *  it. */
export class MacroCcBatch {
  private pending = new Map<string, MacroCcMove>();

  /** Queue a move, overwriting any earlier pending value for the same macro. */
  push(trackId: number, macroIndex: number, position: number): void {
    this.pending.set(`${trackId}:${macroIndex}`, { trackId, macroIndex, position });
  }

  /** Whether anything is queued (App.tsx uses this to arm one rAF). */
  get empty(): boolean {
    return this.pending.size === 0;
  }

  /** Return the coalesced moves and clear the batch. */
  drain(): MacroCcMove[] {
    const out = [...this.pending.values()];
    this.pending.clear();
    return out;
  }
}

/** Remove any CC binding from the macro at `macroIndex`. Returns a new array. */
export function unbindMacroCc(macros: Macro[], macroIndex: number): Macro[] {
  if (macroIndex < 0 || macroIndex >= macros.length) return macros;
  return macros.map((m, i) => {
    if (i !== macroIndex || m.cc === undefined) return m;
    const { cc: _drop, ...rest } = m;
    return rest;
  });
}

/** Human label for a mapping's target (for the mapping list). */
export function describeMapping(mapping: MacroMapping, track: Track): string {
  if (mapping.kind === "effect" || mapping.kind === "sound") {
    const fx = (mapping.kind === "sound" ? readSoundExpressionEffects(track.instrument).effects : track.effects ?? [])[mapping.effect ?? -1];
    if (!fx) return "(removed effect)";
    const def = effectDef(fx.kind);
    const pname = def?.params[mapping.param ?? -1]?.name ?? `arg ${(mapping.param ?? 0) + 1}`;
    return `${mapping.kind === "sound" ? "Sound · " : ""}${def?.label ?? fx.kind} · ${pname}`;
  }
  return synthParamDef(mapping.synthParam!)?.label ?? String(mapping.synthParam);
}

export const MAX_MACROS = 4;

/** The automation key of macro `index`'s curve on its track. */
export const macroCurveKey = (index: number) => `macro:${index}`;

/** `track` with macro `macroIndex` following `points`, positions from 0 to 1.
 *  The macro's curve is kept on the track, and each effect target and each
 *  target inside the sound gets the matching curve of its own values. A synth
 *  target has no curve, so it keeps the knob's value. No points takes the
 *  curves off again. */
export function withMacroCurve(track: Track, macroIndex: number, points: AutoPoint[]): Track {
  const macro = track.macros?.[macroIndex];
  if (!macro) return track;
  const key = macroCurveKey(macroIndex);
  const automation: Record<string, AutoPoint[]> = { ...(track.automation ?? {}) };
  if (points.length === 0) delete automation[key];
  else automation[key] = points;
  const curveFor = (mapping: MacroMapping) => points.map((point) => ({ ...point, value: macroValue(point.value, mapping.min, mapping.max) }));
  const withCurve = (effect: EffectSpec, param: number, mapping: MacroMapping): EffectSpec => {
    const curves: Record<number, AutoPoint[]> = { ...(effect.param_automation ?? {}) };
    if (points.length === 0) delete curves[param];
    else curves[param] = curveFor(mapping);
    return { ...effect, param_automation: Object.keys(curves).length > 0 ? curves : undefined };
  };
  let effects = track.effects;
  let inSound = readSoundExpressionEffects(track.instrument).effects;
  let soundChanged = false;
  for (const mapping of macro.mappings) {
    const param = mapping.param ?? -1;
    if (mapping.kind === "effect" && effects?.[mapping.effect ?? -1]) {
      effects = effects.map((effect, i) => (i === mapping.effect ? withCurve(effect, param, mapping) : effect));
    } else if (mapping.kind === "sound" && inSound[mapping.effect ?? -1]) {
      inSound = inSound.map((effect, i) => (i === mapping.effect ? withCurve(effect, param, mapping) : effect));
      soundChanged = true;
    }
  }
  return {
    ...track,
    automation: Object.keys(automation).length > 0 ? automation : undefined,
    effects,
    instrument: soundChanged ? writeSoundExpressionEffects(track.instrument, inSound) : track.instrument,
  };
}
