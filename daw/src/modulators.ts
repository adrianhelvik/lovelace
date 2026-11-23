// Modulators on the values of an effect: a moving source, such as an LFO,
// pointed at one or more values with an amount for each.
//
// The engine and the song text use the same rule for an amount as this file
// (`daw/src-tauri/src/modulators.rs`, `unit_of`). A frequency moves in
// octaves, a level in dB, and every other value in percent of its range.

import { EFFECT_CATALOG, type EffectParam } from "./effects";
import { NOTE_LENGTHS } from "./timeEffects";
import type { EffectSpec, LfoShape, ModRate, ModSource, ModTarget, Modulator, Session } from "./types";

/** The unit of an amount: octaves, dB, or percent of the value's range. */
export type ModUnit = "oct" | "db" | "%";

/** The words a person reads for each unit. */
export const MOD_UNIT_LABELS: Record<ModUnit, string> = { oct: "oct", db: "dB", "%": "%" };

/** The amount a new modulator starts with, by unit. */
const MODEST_AMOUNT: Record<ModUnit, number> = { oct: 1, db: 6, "%": 25 };

/** The largest amount either way, by unit. */
export const AMOUNT_LIMIT: Record<ModUnit, number> = { oct: 8, db: 48, "%": 100 };

/** The most values a Steps source holds. */
export const MAX_STEPS = 16;

/** The sources a person can pick, in menu order. */
export const SOURCE_KINDS: readonly { kind: ModSource["kind"]; label: string }[] = [
  { kind: "lfo", label: "LFO" },
  { kind: "random", label: "Random" },
  { kind: "steps", label: "Steps" },
  { kind: "follow", label: "Follow a track" },
];

export const LFO_SHAPES: readonly { shape: LfoShape; label: string }[] = [
  { shape: "sine", label: "Sine" },
  { shape: "triangle", label: "Triangle" },
  { shape: "square", label: "Square" },
  { shape: "saw up", label: "Saw up" },
  { shape: "saw down", label: "Saw down" },
];

/** The attack and release of a new follower, in ms. The song text leaves
 *  these out. */
export const FOLLOW_ATTACK_MS = 10;
export const FOLLOW_RELEASE_MS = 150;

function catalogParam(kind: string, param: number): EffectParam | undefined {
  return EFFECT_CATALOG.find((def) => def.kind === kind)?.params[param];
}

/** The unit an amount on value `param` of a `kind` effect is in, or null for
 *  a value no modulator can move: a choice, the phaser's stages, or a value
 *  of an effect outside the catalog. */
export function modAmountUnit(kind: string, param: number): ModUnit | null {
  const spec = catalogParam(kind, param);
  if (!spec || spec.choices || (kind === "phaser" && param === 2)) return null;
  if (spec.unit === "Hz" && spec.min > 0) return "oct";
  if (spec.unit === "dB" || spec.unit === "dBTP") return "db";
  return "%";
}

/** True when value `param` of `effect` can take a modulator. */
export function canModulate(effect: EffectSpec, param: number): boolean {
  return modAmountUnit(effect.kind, param) != null;
}

/** `base` moved by `offset` amounts of `unit`, inside the value's range. */
function moved(spec: EffectParam, unit: ModUnit, base: number, offset: number): number {
  const value = unit === "oct" ? base * 2 ** offset : unit === "db" ? base + offset : base + (offset / 100) * (spec.max - spec.min);
  return Math.min(spec.max, Math.max(spec.min, value));
}

/** The lowest and highest source value: -1..1 for a repeating source, 0..1
 *  for a follower. */
const sourceSpan = (source: ModSource): [number, number] => (source.kind === "follow" ? [0, 1] : [-1, 1]);

/** The modulators of `effect` that move value `param`, each with its place
 *  in `effect.modulators` and its amount on that value. */
export function modulatorsOn(effect: EffectSpec, param: number): { index: number; modulator: Modulator; amount: number }[] {
  const out: { index: number; modulator: Modulator; amount: number }[] = [];
  (effect.modulators ?? []).forEach((modulator, index) => {
    for (const target of modulator.targets) if (target.param === param) out.push({ index, modulator, amount: target.amount });
  });
  return out;
}

/** The lowest and highest value that value `param` of `effect` reaches, or
 *  null when no modulator moves it. Several modulators add their swings. */
export function modRange(effect: EffectSpec, param: number): { low: number; high: number } | null {
  const unit = modAmountUnit(effect.kind, param);
  const spec = catalogParam(effect.kind, param);
  const on = modulatorsOn(effect, param);
  if (!unit || !spec || on.length === 0) return null;
  let low = 0, high = 0;
  for (const { modulator, amount } of on) {
    const [a, b] = sourceSpan(modulator.source).map((s) => s * amount) as [number, number];
    low += Math.min(a, b);
    high += Math.max(a, b);
  }
  const base = effect.params[param] ?? spec.default;
  return { low: moved(spec, unit, base, low), high: moved(spec, unit, base, high) };
}

/** `effect` with every moved value where it is when each source stands at
 *  its lowest (`low`) or its highest (`high`), for a picture of the swing. */
export function effectAtModEnd(effect: EffectSpec, end: "low" | "high"): EffectSpec {
  const offsets = new Map<number, number>();
  for (const modulator of effect.modulators ?? []) {
    const s = sourceSpan(modulator.source)[end === "low" ? 0 : 1];
    for (const target of modulator.targets) offsets.set(target.param, (offsets.get(target.param) ?? 0) + s * target.amount);
  }
  const params = effect.params.map((value, param) => {
    const unit = modAmountUnit(effect.kind, param);
    const spec = catalogParam(effect.kind, param);
    const offset = offsets.get(param);
    return unit && spec && offset != null ? moved(spec, unit, value, offset) : value;
  });
  return { ...effect, params };
}

// ── Sources ─────────────────────────────────────────────────────────────

/** A new source of `kind` at its starting settings. `rate` carries over from
 *  the source it replaces. A follower starts on `follow`. */
export function newModSource(kind: ModSource["kind"], options: { rate?: ModRate; follow?: { track?: number; bus?: string } } = {}): ModSource {
  switch (kind) {
    case "lfo": return { kind, rate: options.rate ?? { beats: 1 }, shape: "sine", phase: 0, free: false };
    case "random": return { kind, rate: options.rate ?? { beats: 1 }, smooth_ms: 0, seed: 1 };
    case "steps": return { kind, rate: options.rate ?? { beats: 0.25 }, values: [1, 0, -1, 0] };
    case "follow": return { kind, ...options.follow, attack_ms: FOLLOW_ATTACK_MS, release_ms: FOLLOW_RELEASE_MS };
  }
}

/** The rate of a source that has one. A follower has none. */
export function rateOf(source: ModSource): ModRate | undefined {
  return source.kind === "follow" ? undefined : source.rate;
}

/** The note lengths a synced rate offers, shortest first. */
export const RATE_NOTE_LENGTHS: readonly { label: string; beats: number }[] = [
  ...NOTE_LENGTHS.map((length) => ({ label: length.label, beats: length.beats })),
  { label: "2/1", beats: 8 },
  { label: "4/1", beats: 16 },
];

/** The name of a note length of `beats`, such as "1/4 dotted", or null. */
export function noteLengthOfRate(beats: number): string | null {
  return RATE_NOTE_LENGTHS.find((length) => Math.abs(beats / length.beats - 1) < 1e-4)?.label ?? null;
}

/** A rate in Hz at `bpm`. */
export function rateInHz(rate: ModRate, bpm: number): number {
  return "hz" in rate ? rate.hz : bpm / 60 / rate.beats;
}

/** A rate as the nearest note length at `bpm`, in beats. */
export function rateInBeats(rate: ModRate, bpm: number): number {
  if ("beats" in rate) return rate.beats;
  const beats = bpm / 60 / Math.max(rate.hz, 1e-6);
  let best = RATE_NOTE_LENGTHS[0]!.beats;
  for (const { beats: length } of RATE_NOTE_LENGTHS) {
    if (Math.abs(Math.log(length / beats)) < Math.abs(Math.log(best / beats))) best = length;
  }
  return best;
}

/** The tracks and buses a follower can follow, by name. */
export interface FollowChoices {
  tracks: readonly { id: number; name: string }[];
  buses: readonly string[];
}

/** Every track and bus of `session` a modulator on an effect of `owner` can
 *  follow: all of them but the owner itself. */
export function followChoices(session: Session, owner: { kind: string; trackId?: number; busId?: number }): FollowChoices {
  return {
    tracks: session.tracks.filter((t) => !(owner.kind === "track" && t.id === owner.trackId)).map((t) => ({ id: t.id, name: t.name })),
    buses: (session.buses ?? []).filter((b) => !(owner.kind === "bus" && b.id === owner.busId)).map((b) => b.name),
  };
}

// ── Edits ───────────────────────────────────────────────────────────────

function withModulators(effect: EffectSpec, modulators: Modulator[]): EffectSpec {
  const { modulators: _old, ...rest } = effect;
  return modulators.length > 0 ? { ...rest, modulators } : rest;
}

function changeModulator(effect: EffectSpec, index: number, change: (modulator: Modulator) => Modulator | null): EffectSpec {
  const list = effect.modulators ?? [];
  if (!list[index]) return effect;
  const next = list.flatMap((modulator, i) => {
    if (i !== index) return [modulator];
    const changed = change(modulator);
    return changed && changed.targets.length > 0 ? [changed] : [];
  });
  return withModulators(effect, next);
}

/** The amount a new modulator gets on value `param`. */
export function modestAmount(kind: string, param: number): number {
  const unit = modAmountUnit(kind, param);
  return unit ? MODEST_AMOUNT[unit] : 0;
}

/** `effect` with a new LFO on value `param`: a quarter note, sine, at a
 *  modest amount. The new modulator is the last one. */
export function addModulator(effect: EffectSpec, param: number, source: ModSource = newModSource("lfo")): EffectSpec {
  if (!canModulate(effect, param)) return effect;
  const target: ModTarget = { param, amount: modestAmount(effect.kind, param) };
  return withModulators(effect, [...(effect.modulators ?? []), { source, targets: [target] }]);
}

/** `effect` with modulator `index` also moving value `param`. */
export function addModulatorTarget(effect: EffectSpec, index: number, param: number): EffectSpec {
  const modulator = effect.modulators?.[index];
  if (!modulator || !canModulate(effect, param) || modulator.targets.some((t) => t.param === param)) return effect;
  return changeModulator(effect, index, (m) => ({ ...m, targets: [...m.targets, { param, amount: modestAmount(effect.kind, param) }] }));
}

/** `effect` with modulator `index` no longer moving value `param`. A
 *  modulator that moves nothing goes. */
export function removeModulatorTarget(effect: EffectSpec, index: number, param: number): EffectSpec {
  return changeModulator(effect, index, (m) => ({ ...m, targets: m.targets.filter((t) => t.param !== param) }));
}

export function setModulatorAmount(effect: EffectSpec, index: number, param: number, amount: number): EffectSpec {
  return changeModulator(effect, index, (m) => ({ ...m, targets: m.targets.map((t) => (t.param === param ? { ...t, amount } : t)) }));
}

export function setModulatorSource(effect: EffectSpec, index: number, source: ModSource): EffectSpec {
  return changeModulator(effect, index, (m) => ({ ...m, source }));
}

export function removeModulator(effect: EffectSpec, index: number): EffectSpec {
  return changeModulator(effect, index, () => null);
}
