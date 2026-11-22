import { effectDef, fitEffectParam, paramAutomated } from "./effects";
import { dbToY, pathOf, plotHeight, plotWidth, type PictureFrame } from "./pictureFrame";
import { NOTE_LENGTHS, QUICK_NOTE_LENGTHS, delayEchoes, noteLengthOf, reverbTail, secondsOf } from "./timeEffects";
import type { EffectSpec } from "./types";

/** The frame of a time picture: a strip with room for the time labels. */
export const TIME_FRAME: PictureFrame = { width: 280, height: 76, left: 4, right: 276, top: 6, bottom: 64 };

/** The quietest level the time pictures show. */
const FLOOR_DB = -48;

/** The seconds a delay picture spans. It does not follow the delay time, so
 *  a longer time moves the echoes apart. */
export const DELAY_SPAN_SECONDS = 3;

const x = (frame: PictureFrame, seconds: number, span: number) => frame.left + (seconds / span) * plotWidth(frame);

/** A time as a value: "363 ms", "1.25 s". */
export const secondsText = (seconds: number) => (seconds < 1 ? `${Math.round(seconds * 1000)} ms` : `${seconds.toFixed(2)} s`);

export interface DelayPicture {
  /** The sound itself at time 0, then each echo, as bars. */
  dry: { x: number; y: number } | null;
  echoes: { x: number; y: number }[];
  /** A faint line on each beat at the song's tempo, stronger on each bar. */
  beats: { x: number; bar: boolean }[];
  /** "1/8 dotted" when the time matches a note length at the tempo. */
  noteLength: string | null;
  time: string;
  /** The note lengths the user can pick, with the one in use marked. */
  quick: { label: string; seconds: number; current: boolean }[];
}

/** The picture of a delay at `bpm`: the echoes of one short sound. */
export function delayPicture(effect: EffectSpec, bpm: number, beatsPerBar = 4, frame: PictureFrame = TIME_FRAME): DelayPicture {
  const echoes = delayEchoes(effect.params, FLOOR_DB, 32).filter((echo) => echo.seconds <= DELAY_SPAN_SECONDS);
  const mix = Math.min(Math.max(effect.params[2] ?? 0.5, 0), 1);
  const dryDb = 20 * Math.log10(Math.max(1 - mix, 1e-12));
  const time = effect.params[0] ?? 0.3;
  const spec = effectDef("delay")!.params[0]!;
  const beats: DelayPicture["beats"] = [];
  if (bpm > 0) for (let beat = 1; beat * 60 / bpm < DELAY_SPAN_SECONDS; beat++) beats.push({ x: x(frame, (beat * 60) / bpm, DELAY_SPAN_SECONDS), bar: beat % beatsPerBar === 0 });
  const current = noteLengthOf(time, bpm);
  return {
    dry: dryDb > FLOOR_DB ? { x: frame.left, y: dbToY(frame, dryDb, FLOOR_DB, 0) } : null,
    echoes: echoes.map((echo) => ({ x: x(frame, echo.seconds, DELAY_SPAN_SECONDS), y: dbToY(frame, echo.db, FLOOR_DB, 0) })),
    beats,
    noteLength: current?.label ?? null,
    time: secondsText(time),
    quick: bpm > 0
      ? QUICK_NOTE_LENGTHS.map((label) => NOTE_LENGTHS.find((length) => length.label === label)!)
        .map((length) => ({ label: length.label, seconds: secondsOf(length, bpm), current: current?.label === length.label }))
        .filter((length) => length.seconds >= spec.min && length.seconds <= spec.max)
      : [],
  };
}

/** The delay time of a note length, as the quick buttons set it: to a tenth
 *  of a millisecond, so the echoes stay on the beat. */
export const noteLengthSeconds = (seconds: number) => Math.round(seconds * 10000) / 10000;

/** The time and the feedback a drag gives, from the delay at its start and
 *  the pointer's move in view box units. Across moves the time, up and down
 *  moves the feedback by its whole range over the picture's height. */
export function delayDrag(start: EffectSpec, dx: number, dy: number, frame: PictureFrame = TIME_FRAME): (readonly [number, number])[] {
  const changes: (readonly [number, number])[] = [];
  if (!paramAutomated(start, 0)) changes.push([0, fitEffectParam("delay", 0, (start.params[0] ?? 0.3) + (dx * DELAY_SPAN_SECONDS) / plotWidth(frame))]);
  if (!paramAutomated(start, 1)) changes.push([1, fitEffectParam("delay", 1, (start.params[1] ?? 0.4) - (dy * 0.95) / plotHeight(frame))]);
  return changes;
}

/** The help text of a delay picture. */
export function delayTitle(effect: EffectSpec): string {
  const locked = [paramAutomated(effect, 0) && "A curve sets the time.", paramAutomated(effect, 1) && "A curve sets the feedback."].filter(Boolean);
  return ["The echoes of one short sound. Drag across to set the time, up and down to set the feedback.", ...locked].join(" ");
}

export interface ReverbPicture {
  /** The seconds the picture spans: a few steps, so the tail grows and
   *  shrinks inside it. */
  span: number;
  ticks: { x: number; label: string }[];
  /** The level of the low end and of the top end as the tail dies away. */
  low: string;
  high: string;
  lowSeconds: number;
  highSeconds: number;
}

/** The picture of a reverb: how the tail of one short sound dies away. */
export function reverbPicture(effect: EffectSpec, frame: PictureFrame = TIME_FRAME): ReverbPicture {
  const tail = reverbTail(effect.params);
  const span = [1, 2, 4, 8, 10].find((s) => s >= tail.lowSeconds * 1.1) ?? 10;
  const line = (seconds: number) => {
    const end = Math.min(span, tail.predelaySeconds + seconds * (-FLOOR_DB / 60));
    const endDb = -((end - tail.predelaySeconds) / seconds) * 60;
    return pathOf([
      [x(frame, 0, span), frame.bottom], [x(frame, tail.predelaySeconds, span), frame.bottom],
      [x(frame, tail.predelaySeconds, span), dbToY(frame, 0, FLOOR_DB, 0)], [x(frame, end, span), dbToY(frame, endDb, FLOOR_DB, 0)],
      [x(frame, end, span), frame.bottom],
    ]);
  };
  const step = span <= 2 ? 0.5 : span <= 4 ? 1 : 2;
  const ticks: ReverbPicture["ticks"] = [];
  for (let s = step; s < span; s += step) ticks.push({ x: x(frame, s, span), label: `${s} s` });
  return { span, ticks, low: line(tail.lowSeconds), high: line(tail.highSeconds), lowSeconds: tail.lowSeconds, highSeconds: tail.highSeconds };
}
