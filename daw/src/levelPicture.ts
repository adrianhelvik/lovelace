import { effectDef, fitEffectParam, paramAutomated } from "./effects";
import { compressorSettings, levelCurve } from "./levelCurve";
import { dbToX, dbToY, pathOf, plotHeight, plotWidth, type PictureFrame } from "./pictureFrame";
import type { EffectSpec } from "./types";

/** The kinds with a level picture. */
export const LEVEL_PICTURE_KINDS = new Set(["compress", "gate", "clip", "limit"]);

/** The frame of a level picture: a square with room for the labels. */
export const LEVEL_FRAME: PictureFrame = { width: 150, height: 132, left: 22, right: 146, top: 6, bottom: 118 };

/** The point the user drags: the threshold moves across, a ceiling moves up
 *  and down. */
export interface LevelHandle {
  x: number;
  y: number;
  param: number;
  axis: "across" | "up";
}

export interface LevelPicture {
  /** Input level across, output level up, in dBFS. */
  inMin: number;
  inMax: number;
  outMin: number;
  outMax: number;
  curve: string;
  /** The line where the output equals the input. */
  diagonal: string;
  /** The threshold (a vertical line) or the ceiling (a horizontal line). */
  marker: { x1: number; y1: number; x2: number; y2: number };
  /** The span the curve bends over: the knee of a compressor, the soft part
   *  of a clipper. Null when the bend is sharp. */
  bend: { x: number; y: number; width: number; height: number } | null;
  handle: LevelHandle;
  grid: { x: number; y: number; label: string }[];
}

const minus = (db: number) => (db < 0 ? `−${-db}` : `${db}`);

/** The picture of a steady tone through `effect`, or null for a kind that
 *  has none. */
export function levelPicture(effect: EffectSpec, frame: PictureFrame = LEVEL_FRAME): LevelPicture | null {
  const curveAt = levelCurve(effect.kind, effect.params);
  if (!curveAt) return null;
  const p = effect.params;
  const inMin = effect.kind === "gate" ? -84 : -60;
  const inMax = 0;
  const makeup = effect.kind === "compress" ? compressorSettings(p).makeup : 0;
  const outMin = inMin;
  const outMax = Math.max(0, Math.ceil(makeup / 6) * 6);
  const x = (db: number) => dbToX(frame, db, inMin, inMax);
  const y = (db: number) => dbToY(frame, db, outMin, outMax);
  const points: [number, number][] = [];
  const count = 160;
  for (let i = 0; i <= count; i++) {
    const input = inMin + ((inMax - inMin) * i) / count;
    points.push([x(input), y(curveAt(input))]);
  }
  // A gate's curve falls straight down at the threshold.
  if (effect.kind === "gate") {
    const threshold = p[0] ?? -36;
    const at = points.findIndex(([px]) => px >= x(threshold));
    if (at > 0) points.splice(at, 0, [x(threshold), frame.bottom], [x(threshold), y(curveAt(threshold + 1e-6))]);
  }
  const threshold = effect.kind === "compress" || effect.kind === "gate";
  const level = p[0] ?? (effect.kind === "gate" ? -36 : -1);
  let bend: LevelPicture["bend"] = null;
  if (effect.kind === "compress") {
    const knee = compressorSettings(p).knee;
    if (knee > 0) bend = { x: x(level - knee / 2), y: frame.top, width: x(level + knee / 2) - x(level - knee / 2), height: plotHeight(frame) };
  } else if (effect.kind === "clip") {
    const ceiling = Math.min(level, 0);
    const kneeDb = 20 * Math.log10(Math.max(1 - Math.min(Math.max(p[1] ?? 0.2, 0), 1), 1e-6)) + ceiling;
    if (kneeDb < ceiling - 0.05) bend = { x: frame.left, y: y(ceiling), width: plotWidth(frame), height: y(kneeDb) - y(ceiling) };
  }
  const grid: LevelPicture["grid"] = [];
  const step = inMax - inMin > 60 ? 24 : 12;
  for (let db = -step; db > inMin; db -= step) grid.push({ x: x(db), y: y(db), label: minus(db) });
  return {
    inMin, inMax, outMin, outMax,
    curve: pathOf(points),
    diagonal: pathOf([[x(inMin), y(inMin)], [x(Math.min(inMax, outMax)), y(Math.min(inMax, outMax))]]),
    marker: threshold
      ? { x1: x(level), y1: frame.top, x2: x(level), y2: frame.bottom }
      : { x1: frame.left, y1: y(Math.min(level, 0)), x2: frame.right, y2: y(Math.min(level, 0)) },
    bend,
    handle: threshold
      ? { x: x(level), y: y(curveAt(level)), param: 0, axis: "across" }
      : { x: x(Math.min(level, 0)), y: y(Math.min(level, 0)), param: 0, axis: "up" },
    grid,
  };
}

/** The threshold or ceiling a drag gives, from the effect at its start and
 *  the pointer's move in view box units. Null when a curve sets it. */
export function levelDrag(start: EffectSpec, picture: LevelPicture, dx: number, dy: number, frame: PictureFrame = LEVEL_FRAME): readonly [number, number] | null {
  const { param, axis } = picture.handle;
  if (paramAutomated(start, param)) return null;
  const from = start.params[param] ?? effectDef(start.kind)?.params[param]?.default ?? 0;
  const moved = axis === "across"
    ? from + (dx * (picture.inMax - picture.inMin)) / plotWidth(frame)
    : from - (dy * (picture.outMax - picture.outMin)) / plotHeight(frame);
  return [param, fitEffectParam(start.kind, param, moved)];
}

/** The help text of the picture of `effect`. */
export function levelTitle(effect: EffectSpec): string {
  const name = effectDef(effect.kind)?.params[0]?.name ?? "threshold";
  const how = effect.kind === "compress" || effect.kind === "gate"
    ? `Drag across to set the ${name}.`
    : `Drag up and down to set the ${name}.`;
  return `The output level of a steady tone at each input level. ${how}${paramAutomated(effect, 0) ? ` A curve sets the ${name}.` : ""}`;
}
