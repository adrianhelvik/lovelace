import { effectDef, fitEffectParam, paramAutomated, type EffectParam } from "./effects";
import { equalizerBandResponse, frequencyResponse } from "./effectResponse";
import { BANDS, EQUALIZER_KIND, bandHeard, bandParams, bandText, bandValues, isCut } from "./equalizer";
import { frequencyGrid, type FrequencyPicture, type ParamChange } from "./frequencyPicture";
import { HIGHEST_HZ, LOWEST_HZ, dbToY, freqToX, hzLabel, pathOf, plotHeight, shiftFreq, type PictureFrame } from "./pictureFrame";
import type { EffectSpec } from "./types";

/** The frame of the EQ's picture: as wide as the other frequency pictures
 *  and about twice as tall, so seven points have room. */
export const EQUALIZER_FRAME: PictureFrame = { width: 280, height: 200, left: 24, right: 276, top: 6, bottom: 186 };

/** The dB the EQ's picture shows above and below 0 while every band sits
 *  inside it. */
const USUAL_DB = 18;
/** The steps the range grows by, and the most it grows to. */
const RANGE_STEP_DB = 6;
const WIDEST_DB = 36;

/** One band's point in the picture. */
export interface BandHandle {
  band: number;
  x: number;
  y: number;
  /** The band's number, from 1 at the low cut to 7 at the high cut. */
  number: number;
  color: string;
  on: boolean;
  /** True when curves set both values a drag moves, so the point stays put. */
  locked: boolean;
}

export interface EqualizerPicture extends Pick<FrequencyPicture, "min" | "max" | "freqGrid" | "levelGrid"> {
  /** The response of all bands together, and the y of 0 dB. */
  curve: string;
  zeroY: number;
  /** The response of each band alone, by band. A band that is off has a flat
   *  line. */
  bandCurves: string[];
  handles: BandHandle[];
}

const POINTS = 140;

interface DbRange { min: number; max: number }

function pathOfResponse(frame: PictureFrame, range: DbRange, response: (freq: number) => number): string {
  const points: [number, number][] = [];
  for (let i = 0; i <= POINTS; i++) {
    const freq = LOWEST_HZ * (HIGHEST_HZ / LOWEST_HZ) ** (i / POINTS);
    points.push([freqToX(frame, freq), dbToY(frame, response(freq), range.min, range.max)]);
  }
  return pathOf(points);
}

/** The numbers of an EQ with band `band` on, for drawing where the band
 *  would sit when it is off. */
function withBandOn(effect: EffectSpec, band: number): readonly number[] {
  const params = BANDS.flatMap((_, b) => {
    const v = bandValues(effect, b);
    return [v.freq, v.level, v.shape, v.on ? 1 : 0];
  });
  params[bandParams(band).on] = 1;
  return params;
}

/** The dB of band `band`'s point. A bell's or a shelf's point sits at its
 *  gain. A cut's point sits on its own curve at its frequency, so resonance
 *  lifts it. */
function pointDb(effect: EffectSpec, band: number): number {
  const values = bandValues(effect, band);
  return isCut(values.kind) ? equalizerBandResponse(withBandOn(effect, band), band)(values.freq) : values.level;
}

/** The dB axis of the EQ's picture: ±18 dB, grown in 6 dB steps until every
 *  band's point fits, and never past ±36 dB. */
export function equalizerRange(effect: EffectSpec): DbRange {
  const furthest = Math.max(0, ...BANDS.map((_, b) => Math.abs(pointDb(effect, b))));
  const reach = Math.min(WIDEST_DB, Math.max(USUAL_DB, Math.ceil(furthest / RANGE_STEP_DB) * RANGE_STEP_DB));
  return { min: -reach, max: reach };
}

/** The picture of an EQ: the summed curve, each band's own curve and one
 *  numbered point per band. */
export function equalizerPicture(effect: EffectSpec, frame: PictureFrame = EQUALIZER_FRAME): EqualizerPicture {
  const whole = frequencyResponse(EQUALIZER_KIND, effect.params)!;
  const range = equalizerRange(effect);
  const handles = BANDS.map((_, b): BandHandle => {
    const band = bandValues(effect, b);
    const p = bandParams(b);
    return {
      band: b, x: freqToX(frame, band.freq), y: dbToY(frame, pointDb(effect, b), range.min, range.max),
      number: b + 1, color: band.color, on: band.on,
      locked: paramAutomated(effect, p.freq) && paramAutomated(effect, p.level),
    };
  });
  return {
    ...range,
    curve: pathOfResponse(frame, range, whole),
    zeroY: dbToY(frame, 0, range.min, range.max),
    bandCurves: BANDS.map((_, b) => pathOfResponse(frame, range, equalizerBandResponse(effect.params, b))),
    handles,
    ...frequencyGrid(frame, range.min, range.max, RANGE_STEP_DB),
  };
}

/** The band whose point is nearest to (`x`, `y`) and within `reach` units,
 *  or null. */
export function bandAt(picture: EqualizerPicture, x: number, y: number, reach = 14): number | null {
  let best: number | null = null;
  let bestDistance = reach;
  for (const handle of picture.handles) {
    const distance = Math.hypot(handle.x - x, handle.y - y);
    if (distance <= bestDistance) { bestDistance = distance; best = handle.band; }
  }
  return best;
}

/**
 * The values a drag of band `band`'s point gives, from the values at the
 * drag's start and the pointer's move (`dx`, `dy`) in view box units.
 * Across moves the frequency along the log axis. Up and down moves a bell's
 * or a shelf's gain with the dB axis, or a cut's resonance by its whole range
 * over the picture's height. The dB axis is the one at the drag's start. With `width` set, as Alt does, up and down set
 * the Q instead (a cut: its resonance), and up makes a bell narrower. A value
 * a curve sets does not move.
 */
export function equalizerDrag(start: EffectSpec, band: number, dx: number, dy: number, width = false, frame: PictureFrame = EQUALIZER_FRAME): ParamChange[] {
  const values = bandValues(start, band);
  const p = bandParams(band);
  const changes: ParamChange[] = [];
  const set = (param: number, value: number) => {
    if (!paramAutomated(start, param)) changes.push([param, fitEffectParam(EQUALIZER_KIND, param, value)]);
  };
  if (!width) set(p.freq, shiftFreq(frame, values.freq, dx));
  if (dy === 0) return changes;
  if (isCut(values.kind)) {
    set(p.level, values.level - dy / plotHeight(frame));
  } else if (width) {
    // A Q is heard by ratio, so a move doubles or halves it.
    set(p.shape, values.shape * 2 ** (-dy / 30));
  } else {
    const range = equalizerRange(start);
    set(p.level, values.level - dy * ((range.max - range.min) / plotHeight(frame)));
  }
  return changes;
}

/** Band `band`'s Q after one turn of the mouse wheel over its point: up
 *  makes a bell narrower and a shelf steeper, and raises a cut's resonance.
 *  Null when a curve sets that value. */
export function shapeAfterWheel(effect: EffectSpec, band: number, deltaY: number): ParamChange | null {
  const values = bandValues(effect, band);
  const p = bandParams(band);
  const param = isCut(values.kind) ? p.level : p.shape;
  if (paramAutomated(effect, param)) return null;
  const next = isCut(values.kind) ? values.level - deltaY / 1000 : values.shape * 2 ** (-deltaY / 300);
  return [param, fitEffectParam(EQUALIZER_KIND, param, next)];
}

/** Band `band` switched on or off. Null when a curve switches it. */
export function bandSwitched(effect: EffectSpec, band: number): ParamChange | null {
  const p = bandParams(band);
  if (paramAutomated(effect, p.on)) return null;
  return [p.on, bandValues(effect, band).on ? 0 : 1];
}

/** One value of the selected band, as a control below the picture. */
export interface BandControl {
  param: number;
  spec: EffectParam;
  /** The control's label: "Frequency", "Gain", "Q", "Resonance", "Slope". */
  label: string;
  automated: boolean;
}

/** The controls of band `band`: its name, which says its type ("Low cut",
 *  "Bell 2"), whether it is on, and its three values. */
export interface BandEditor {
  label: string;
  on: boolean;
  onParam: number;
  onAutomated: boolean;
  controls: BandControl[];
}

export function bandEditor(effect: EffectSpec, band: number): BandEditor {
  const values = bandValues(effect, band);
  const p = bandParams(band);
  const specs = effectDef(EQUALIZER_KIND)!.params;
  const labels = isCut(values.kind) ? ["Frequency", "Resonance", "Slope"] : ["Frequency", "Gain", "Q"];
  return {
    label: values.label,
    on: values.on,
    onParam: p.on,
    onAutomated: paramAutomated(effect, p.on),
    controls: [p.freq, p.level, p.shape].flatMap((param, i) => {
      const spec = specs[param], label = labels[i];
      return spec && label ? [{ param, spec, label, automated: paramAutomated(effect, param) }] : [];
    }),
  };
}

/** One chip in the row of bands below the picture. */
export interface BandChip {
  band: number;
  number: number;
  label: string;
  /** The frequency, short: "40", "1k". */
  freq: string;
  /** What the band does, for its tooltip: "Bell 1: 350 Hz −3 dB, on". */
  title: string;
  color: string;
  on: boolean;
  heard: boolean;
}

export function bandChips(effect: EffectSpec): BandChip[] {
  return BANDS.map((_, b) => {
    const values = bandValues(effect, b);
    const rounded = values.freq >= 1000 ? Number((values.freq / 1000).toFixed(values.freq >= 10000 ? 0 : 1)) * 1000 : Math.round(values.freq);
    return {
      band: b, number: b + 1, label: values.label, freq: hzLabel(rounded), color: values.color, on: values.on, heard: bandHeard(values),
      title: `${values.label}: ${bandText(values)}, ${values.on ? "on" : "off"}`,
    };
  });
}

/** The first band that changes the sound, or the low cut when none does, so
 *  a new EQ opens on the band a user reaches for first. */
export function firstBand(effect: EffectSpec): number {
  const heard = BANDS.findIndex((_, b) => bandHeard(bandValues(effect, b)));
  return heard >= 0 ? heard : 0;
}

/** The help text of the picture: what each gesture does, and which values a
 *  curve sets, so a drag leaves them alone. */
export function equalizerTitle(effect: EffectSpec): string {
  const how = "Drag a numbered point across to set its frequency, up and down to set its gain or, for a cut, its resonance. "
    + "Turn the wheel or drag with Alt to set its Q. Double-click a point to switch its band on or off.";
  const specs = effectDef(EQUALIZER_KIND)!.params;
  const locked = specs.map((spec, i) => (paramAutomated(effect, i) ? `A curve sets the ${spec.name}.` : null)).filter(Boolean);
  return [how, ...locked].join(" ");
}
