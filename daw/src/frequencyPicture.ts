import { effectDef, fitEffectParam, paramAutomated } from "./effects";
import { frequencyResponse } from "./effectResponse";
import { effectAtModEnd } from "./modulators";
import { HIGHEST_HZ, LOWEST_HZ, dbToY, freqToX, hzText, pathOf, plotHeight, shiftFreq, type PictureFrame } from "./pictureFrame";
import type { EffectSpec } from "./types";

/** The kinds with a frequency picture. */
export const FREQUENCY_PICTURE_KINDS = new Set(["lpf", "hpf", "bpf", "ladder", "eq", "eq_peak", "tilt", "mono_below", "multiband"]);

/** The frame of a frequency picture: 280 by 112, with room for the dB
 *  labels on the left and the Hz labels below. */
export const FREQUENCY_FRAME: PictureFrame = { width: 280, height: 112, left: 24, right: 276, top: 6, bottom: 98 };

/** A point the user drags. Horizontal moves set setting `freqParam`, vertical
 *  moves set `levelParam`. */
export interface FrequencyHandle {
  id: string;
  x: number;
  y: number;
  freqParam: number;
  /** The setting a vertical move sets: a gain or a resonance. Null when only
   *  horizontal moves do something. */
  levelParam: number | null;
}

/** A crossover: a vertical line the user drags sideways. */
export interface CrossoverLine {
  id: string;
  x: number;
  freqParam: number;
  label: string;
}

export interface FrequencyPicture {
  /** The dB axis, bottom to top. */
  min: number;
  max: number;
  /** The response curve, and the y the fill under it closes at. */
  curve: string | null;
  fillToY: number;
  handles: FrequencyHandle[];
  lines: CrossoverLine[];
  /** For a multiband compressor: each band's left and right x. */
  bands: { left: number; right: number; label: string }[];
  /** The gridlines: frequencies across, levels up. */
  freqGrid: { x: number; label: string | null }[];
  levelGrid: { y: number; label: string }[];
}

/** The dB range of the picture of `kind`. */
function rangeOf(kind: string): { min: number; max: number } {
  switch (kind) {
    case "eq": case "eq_peak": return { min: -24, max: 24 };
    case "tilt": return { min: -15, max: 15 };
    case "mono_below": return { min: -48, max: 12 };
    default: return { min: -48, max: 24 };
  }
}

/** The settings each handle of `kind` moves: [frequency, level]. */
function handleParams(kind: string): { id: string; freq: number; level: number | null }[] {
  switch (kind) {
    case "lpf": case "hpf": case "bpf": case "ladder": return [{ id: "filter", freq: 0, level: 1 }];
    case "eq": return [{ id: "low", freq: 0, level: 1 }, { id: "high", freq: 2, level: 3 }];
    case "eq_peak": return [{ id: "bell", freq: 0, level: 1 }];
    case "tilt": return [{ id: "pivot", freq: 1, level: 0 }];
    default: return [];
  }
}

const CROSSOVER_LABELS = ["Low", "Low mid", "High mid", "High"];

const FREQ_GRID: { freq: number; label: string | null }[] = [
  { freq: 50, label: null }, { freq: 100, label: "100" }, { freq: 200, label: null }, { freq: 500, label: null },
  { freq: 1000, label: "1k" }, { freq: 2000, label: null }, { freq: 5000, label: null }, { freq: 10000, label: "10k" },
];

/** The gridlines of a frequency picture: frequencies across, and levels
 *  every `step` dB from `min` to `max`. Without `step`, a line every 12 dB,
 *  or 24 dB for a range over 50 dB. */
export function frequencyGrid(frame: PictureFrame, min: number, max: number, step = max - min > 50 ? 24 : 12): Pick<FrequencyPicture, "freqGrid" | "levelGrid"> {
  const levelGrid: { y: number; label: string }[] = [];
  for (let db = Math.ceil(min / step) * step; db <= max; db += step) {
    if (db > min) levelGrid.push({ y: dbToY(frame, db, min, max), label: db > 0 ? `+${db}` : db < 0 ? `−${-db}` : "0" });
  }
  return { freqGrid: FREQ_GRID.map(({ freq, label }) => ({ x: freqToX(frame, freq), label })), levelGrid };
}

/** The points of the response curve of `effect`, low to high, or null for
 *  an effect without one. */
function responsePoints(effect: EffectSpec, frame: PictureFrame): [number, number][] | null {
  const { min, max } = rangeOf(effect.kind);
  const response = frequencyResponse(effect.kind, effect.params);
  if (!response) return null;
  const points: [number, number][] = [];
  const count = 140;
  for (let i = 0; i <= count; i++) {
    const freq = LOWEST_HZ * (HIGHEST_HZ / LOWEST_HZ) ** (i / count);
    points.push([freqToX(frame, freq), dbToY(frame, response(freq), min, max)]);
  }
  return points;
}

/** The response of `effect` at both ends of its modulators' swing, and the
 *  area between the two curves. Null when no modulator moves the effect, or
 *  when it has no curve. */
export function frequencyRange(effect: EffectSpec, frame: PictureFrame = FREQUENCY_FRAME): { low: string; high: string; area: string } | null {
  if (!effect.modulators?.some((m) => m.targets.length > 0)) return null;
  const low = responsePoints(effectAtModEnd(effect, "low"), frame);
  const high = responsePoints(effectAtModEnd(effect, "high"), frame);
  if (!low || !high) return null;
  const back = [...high].reverse().map(([x, y]) => `L${x.toFixed(1)} ${y.toFixed(1)}`).join(" ");
  return { low: pathOf(low), high: pathOf(high), area: `${pathOf(low)} ${back} Z` };
}

/** The picture of `effect`: its response curve, the handles and the lines. */
export function frequencyPicture(effect: EffectSpec, frame: PictureFrame = FREQUENCY_FRAME): FrequencyPicture {
  const { min, max } = rangeOf(effect.kind);
  const response = frequencyResponse(effect.kind, effect.params);
  const at = (freq: number) => dbToY(frame, response ? response(freq) : 0, min, max);
  const points = responsePoints(effect, frame) ?? [];
  const filled = effect.kind === "lpf" || effect.kind === "hpf" || effect.kind === "bpf" || effect.kind === "ladder" || effect.kind === "mono_below";
  const handles = handleParams(effect.kind).map(({ id, freq, level }) => {
    const hz = effect.params[freq] ?? 1000;
    return { id, x: freqToX(frame, hz), y: at(hz), freqParam: freq, levelParam: level };
  });
  const lines: CrossoverLine[] = effect.kind === "mono_below"
    ? [{ id: "below", x: freqToX(frame, effect.params[0] ?? 120), freqParam: 0, label: `Mono below ${hzText(effect.params[0] ?? 120)}` }]
    : effect.kind === "multiband"
      ? [0, 1, 2].map((i) => ({ id: `crossover${i}`, x: freqToX(frame, effect.params[i] ?? 1000), freqParam: i, label: hzText(effect.params[i] ?? 1000) }))
      : [];
  const edges = effect.kind === "multiband" ? [frame.left, ...[...lines].map((l) => l.x).sort((a, b) => a - b), frame.right] : [];
  const bands = edges.slice(0, -1).flatMap((left, i) => {
    const right = edges[i + 1], label = CROSSOVER_LABELS[i];
    return right === undefined || label === undefined ? [] : [{ left, right, label }];
  });
  const step = max - min > 50 ? 24 : 12;
  const levelGrid: { y: number; label: string }[] = [];
  // A multiband compressor draws no curve, so it has no level axis.
  for (let db = Math.ceil(min / step) * step; effect.kind !== "multiband" && db <= max; db += step) {
    if (db > min) levelGrid.push({ y: dbToY(frame, db, min, max), label: db > 0 ? `+${db}` : db < 0 ? `−${-db}` : "0" });
  }
  return {
    min, max,
    curve: response ? pathOf(points) : null,
    fillToY: filled ? frame.bottom : dbToY(frame, 0, min, max),
    handles, lines, bands,
    freqGrid: FREQ_GRID.map(({ freq, label }) => ({ x: freqToX(frame, freq), label })),
    levelGrid,
  };
}

/** What the user grabbed at the start of a drag: a handle or a line. */
export type FrequencyGrab = { handle: FrequencyHandle } | { line: CrossoverLine };

/** The handle or line nearest to (`x`, `y`), or null for a picture with
 *  neither. */
export function grabAt(picture: FrequencyPicture, x: number, y: number): FrequencyGrab | null {
  let best: FrequencyGrab | null = null;
  let bestDistance = Infinity;
  for (const handle of picture.handles) {
    const distance = Math.hypot(handle.x - x, (handle.y - y) * 0.5);
    if (distance < bestDistance) { bestDistance = distance; best = { handle }; }
  }
  for (const line of picture.lines) {
    const distance = Math.abs(line.x - x);
    if (distance < bestDistance) { bestDistance = distance; best = { line }; }
  }
  return best;
}

/** A change of one setting: its index and its new value. */
export type ParamChange = readonly [param: number, value: number];

/**
 * The settings a drag gives, from the settings at its start and the pointer's
 * move (`dx`, `dy`) in view box units. Across, a handle or a line moves its
 * frequency along the log axis. Up and down, a handle moves its gain with the
 * dB axis, or its resonance by the whole range over the picture's height. A
 * band-pass's Q doubles for every 30 units up.
 * With `width` set, as Alt does, up and down set the width of a bell instead.
 * A setting a curve sets does not move.
 */
export function frequencyDrag(start: EffectSpec, grab: FrequencyGrab, dx: number, dy: number, width = false, frame: PictureFrame = FREQUENCY_FRAME): ParamChange[] {
  const kind = start.kind;
  const changes: ParamChange[] = [];
  const set = (param: number, value: number) => {
    if (!paramAutomated(start, param)) changes.push([param, fitEffectParam(kind, param, value)]);
  };
  const freqParam = "handle" in grab ? grab.handle.freqParam : grab.line.freqParam;
  if (!width) set(freqParam, shiftFreq(frame, start.params[freqParam] ?? 1000, dx));
  const level = "handle" in grab ? grab.handle.levelParam : null;
  if (width && kind === "eq_peak") {
    set(2, (start.params[2] ?? 1) * 2 ** (-dy / 30));
  } else if (kind === "bpf" && level != null) {
    // A Q is heard by ratio, so a move doubles or halves it.
    set(level, Math.max(start.params[level] ?? 0.7, 0.1) * 2 ** (-dy / 30));
  } else if (level != null) {
    const spec = effectDef(kind)?.params[level];
    const isGain = spec?.unit === "dB";
    const { min, max } = rangeOf(kind);
    const perUnit = isGain ? (max - min) / plotHeight(frame) : ((spec?.max ?? 1) - (spec?.min ?? 0)) / plotHeight(frame);
    set(level, (start.params[level] ?? spec?.default ?? 0) - dy * perUnit);
  }
  return changes;
}

/** The width of a bell after one turn of the mouse wheel: up makes it
 *  narrower. Null when a curve sets the width. */
export function widthAfterWheel(effect: EffectSpec, deltaY: number): ParamChange | null {
  if (effect.kind !== "eq_peak" || paramAutomated(effect, 2)) return null;
  return [2, fitEffectParam("eq_peak", 2, (effect.params[2] ?? 1) * 2 ** (-deltaY / 300))];
}

/** The help text of the picture of `effect`: what a drag does, and which
 *  settings a curve sets, so the drag leaves them alone. */
export function frequencyTitle(effect: EffectSpec): string {
  const def = effectDef(effect.kind);
  const name = (i: number) => def?.params[i]?.name ?? `value ${i + 1}`;
  const moved = new Set<number>();
  for (const { freq, level } of handleParams(effect.kind)) { moved.add(freq); if (level != null) moved.add(level); }
  if (effect.kind === "mono_below") moved.add(0);
  if (effect.kind === "multiband") [0, 1, 2].forEach((i) => moved.add(i));
  if (effect.kind === "eq_peak") moved.add(2);
  const how: Record<string, string> = {
    lpf: "Drag across to set the cutoff, up and down to set the resonance.",
    hpf: "Drag across to set the cutoff, up and down to set the resonance.",
    bpf: "Drag across to set the centre, up and down to set the Q. Up makes the band narrower.",
    ladder: "Drag across to set the cutoff, up and down to set the resonance.",
    eq: "Drag a point across to set its frequency, up and down to set its gain.",
    eq_peak: "Drag across to set the frequency, up and down to set the gain. Turn the wheel or drag with Alt to set the width.",
    tilt: "Drag across to set the pivot, up and down to set the amount.",
    mono_below: "Drag the line to set the frequency.",
    multiband: "Drag a line to set a crossover.",
  };
  const locked = [...moved].filter((i) => paramAutomated(effect, i)).map(name);
  return [how[effect.kind] ?? "", ...locked.map((n) => `A curve sets the ${n}.`)].filter(Boolean).join(" ");
}
