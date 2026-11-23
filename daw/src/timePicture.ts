import { effectDef, fitEffectParam, paramAutomated } from "./effects";
import { dbToY, pathOf, plotHeight, plotWidth, type PictureFrame } from "./pictureFrame";
import {
  DELAY_MAX_SECONDS, DELAY_NOTE_LENGTH, NOTE_LENGTHS, QUICK_NOTE_LENGTHS, delayBeats, delayEchoes, delaySeconds, noteLengthOf,
  noteLengthOfBeats, reverbTail, secondsOf,
} from "./timeEffects";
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
  /** True when the time is a note length that follows the tempo. */
  follows: boolean;
  /** "1/8 dotted": the note length the delay follows, or the one a free
   *  time matches at the tempo. */
  noteLength: string | null;
  /** The time the echoes wait at the song's tempo: "363 ms". */
  time: string;
  /** True when the time is longer than the delay holds, so it waits 2 s. */
  tooLong: boolean;
  /** The note length buttons, with the one in use marked. Empty for a free time. */
  quick: { label: string; beats: number; seconds: number; current: boolean }[];
  /** Every note length, for the drop-down, with its time at the tempo. */
  lengths: { label: string; beats: number; seconds: number }[];
}

/** The picture of a delay at `bpm`: the echoes of one short sound. */
export function delayPicture(effect: EffectSpec, bpm: number, beatsPerBar = 4, frame: PictureFrame = TIME_FRAME): DelayPicture {
  const following = delayBeats(effect.params);
  const follows = following != null && bpm > 0;
  const wanted = delaySeconds(effect.params, bpm);
  const seconds = Math.min(wanted, DELAY_MAX_SECONDS);
  const echoes = delayEchoes([seconds, effect.params[1] ?? 0.4, effect.params[2] ?? 0.5], FLOOR_DB, 32).filter((echo) => echo.seconds <= DELAY_SPAN_SECONDS);
  const mix = Math.min(Math.max(effect.params[2] ?? 0.5, 0), 1);
  const dryDb = 20 * Math.log10(Math.max(1 - mix, 1e-12));
  const beats: DelayPicture["beats"] = [];
  if (bpm > 0) for (let beat = 1; beat * 60 / bpm < DELAY_SPAN_SECONDS; beat++) beats.push({ x: x(frame, (beat * 60) / bpm, DELAY_SPAN_SECONDS), bar: beat % beatsPerBar === 0 });
  const current = follows ? noteLengthOfBeats(following) : noteLengthOf(wanted, bpm);
  const lengths = bpm > 0 ? NOTE_LENGTHS.map((length) => ({ label: length.label, beats: length.beats, seconds: secondsOf(length, bpm) })) : [];
  return {
    dry: dryDb > FLOOR_DB ? { x: frame.left, y: dbToY(frame, dryDb, FLOOR_DB, 0) } : null,
    echoes: echoes.map((echo) => ({ x: x(frame, echo.seconds, DELAY_SPAN_SECONDS), y: dbToY(frame, echo.db, FLOOR_DB, 0) })),
    beats,
    follows,
    noteLength: current?.label ?? (follows ? `${Number(following.toFixed(3))} beats` : null),
    time: secondsText(seconds),
    tooLong: wanted > DELAY_MAX_SECONDS,
    quick: follows
      ? lengths.filter((length) => QUICK_NOTE_LENGTHS.includes(length.label)).map((length) => ({ ...length, current: current?.label === length.label }))
      : [],
    lengths,
  };
}

/** The settings that turn a delay's following of the tempo on or off at
 *  `bpm`, so the echoes stay where they are. On, the time becomes the note
 *  length nearest to it, or 1/8 dotted when none is near. Off, the free time
 *  becomes the time the delay waited, inside the time setting's range. */
export function delayFollowChanges(effect: EffectSpec, on: boolean, bpm: number): (readonly [number, number])[] {
  const seconds = delaySeconds(effect.params, bpm);
  if (!on) {
    // To a tenth of a millisecond, not to the slider's step, so the echoes
    // stay on the beat.
    const range = effectDef("delay")?.params[0];
    const free = Math.round(seconds * 10000) / 10000;
    return [[0, range ? Math.min(range.max, Math.max(range.min, free)) : free], [DELAY_NOTE_LENGTH, 0]];
  }
  const near = bpm > 0 ? noteLengthOf(seconds, bpm) : null;
  return [[DELAY_NOTE_LENGTH, near?.beats ?? 0.75]];
}

/** The time and the feedback a drag gives, from the delay at its start and
 *  the pointer's move in view box units. Across moves the time, up and down
 *  moves the feedback by its whole range over the picture's height. A delay
 *  that follows the tempo moves to the note length nearest the new time. */
export function delayDrag(start: EffectSpec, dx: number, dy: number, bpm = 0, frame: PictureFrame = TIME_FRAME): (readonly [number, number])[] {
  const changes: (readonly [number, number])[] = [];
  const moved = delaySeconds(start.params, bpm) + (dx * DELAY_SPAN_SECONDS) / plotWidth(frame);
  if (delayBeats(start.params) != null && bpm > 0) {
    const beats = (Math.max(moved, 1e-3) * bpm) / 60;
    const nearest = NOTE_LENGTHS.reduce((best, length) => (Math.abs(Math.log(length.beats / beats)) < Math.abs(Math.log(best.beats / beats)) ? length : best));
    changes.push([DELAY_NOTE_LENGTH, nearest.beats]);
  } else if (!paramAutomated(start, 0)) changes.push([0, fitEffectParam("delay", 0, moved)]);
  if (!paramAutomated(start, 1)) changes.push([1, fitEffectParam("delay", 1, (start.params[1] ?? 0.4) - (dy * 0.95) / plotHeight(frame))]);
  return changes;
}

/** Whether the delay's controls below the picture leave out setting `param`.
 *  The picture sets the note length, and a delay that follows the tempo has
 *  no free time to set. */
export function delayHidesParam(effect: EffectSpec, param: number): boolean {
  return param === DELAY_NOTE_LENGTH || (param === 0 && delayBeats(effect.params) != null);
}

/** The help text of a delay picture. */
export function delayTitle(effect: EffectSpec): string {
  const follows = delayBeats(effect.params) != null;
  const locked = [!follows && paramAutomated(effect, 0) && "A curve sets the time.", paramAutomated(effect, 1) && "A curve sets the feedback."].filter(Boolean);
  const across = follows ? "Drag across to pick a note length" : "Drag across to set the time";
  return [`The echoes of one short sound. ${across}, up and down to set the feedback.`, ...locked].join(" ");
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
