// Where each beat of a song falls in time.
//
// This follows `daw/src-tauri/src/tempo_map.rs` rule for rule, because the
// engine places beats with that map and the page must read the playhead back
// with the same one:
// - A beat is a bar times the song's starting meter numerator. A change of
//   meter does not change how many beats a bar has.
// - A change takes effect at its bar rounded to a whole bar, with halves
//   rounded away from zero as Rust's `f64::round` does.
// - A change at bar 0 or earlier sets the tempo the song starts with.
// - When two changes fall on the same bar, the one listed last wins.
// - A tempo below 1 BPM, or one that is not a number, counts as 1 BPM.

import type { Session, TempoChange } from "./types";

/** The parts of a song that say where its beats fall in time. A `Session`
 *  and a `SongDocument` both have them. */
export type SongTiming = Pick<Session, "bpm" | "time_signature" | "tempo_changes">;

/** A stretch of constant tempo. It starts at `beat`, which sounds `seconds`
 *  into the song, and runs at `bpm` until the next stretch starts. */
interface Stretch { beat: number; seconds: number; bpm: number }

export interface TempoMap {
  /** Seconds from the start of the song to `beat`. Beats before the start
   *  count as the start. */
  secondsAt: (beat: number) => number;
  /** The beat that sounds `seconds` into the song. Times before the start
   *  count as the start. */
  beatAt: (seconds: number) => number;
  /** The whole sample frame where `beat` sounds, at `sampleRate`. */
  frameAt: (beat: number, sampleRate: number) => number;
}

function usableBpm(bpm: number): number {
  return Number.isFinite(bpm) ? Math.max(1, bpm) : 1;
}

/** Rust's `f64::round`: halves go away from zero. */
function roundHalfAwayFromZero(value: number): number {
  return Math.sign(value) * Math.round(Math.abs(value));
}

/** The index of the first stretch for which `before` is false, as Rust's
 *  `partition_point`. */
function partitionPoint(stretches: readonly Stretch[], before: (stretch: Stretch) => boolean): number {
  let low = 0;
  let high = stretches.length;
  while (low < high) {
    const middle = (low + high) >> 1;
    if (before(stretches[middle]!)) low = middle + 1;
    else high = middle;
  }
  return low;
}

/** The map of a song that starts at `bpm`, has `beatsPerBar` beats in each
 *  bar, and changes tempo at `changes`. */
export function createTempoMap(bpm: number, beatsPerBar: number, changes: readonly TempoChange[] = []): TempoMap {
  const perBar = Number.isFinite(beatsPerBar) ? Math.max(1, beatsPerBar) : 1;
  // `Array.prototype.sort` is stable, so the listed order holds inside a bar.
  const byBar = changes
    .filter((change) => Number.isFinite(change.bar))
    .map((change) => ({ bar: Math.max(0, roundHalfAwayFromZero(change.bar)), bpm: usableBpm(change.bpm) }))
    .sort((a, b) => a.bar - b.bar);

  const first: Stretch = { beat: 0, seconds: 0, bpm: usableBpm(bpm) };
  const stretches: Stretch[] = [first];
  let last = first;
  for (const change of byBar) {
    const beat = change.bar * perBar;
    if (beat === last.beat) {
      last.bpm = change.bpm;
      continue;
    }
    last = { beat, seconds: last.seconds + (beat - last.beat) * 60 / last.bpm, bpm: change.bpm };
    stretches.push(last);
  }
  /** The last stretch for which `before` holds, or the first stretch. */
  const stretchWhere = (before: (stretch: Stretch) => boolean) => stretches[partitionPoint(stretches, before) - 1] ?? first;

  const secondsAt = (beat: number) => {
    const at = Math.max(0, beat);
    const stretch = stretchWhere((s) => s.beat <= at);
    return stretch.seconds + (at - stretch.beat) * 60 / stretch.bpm;
  };
  const beatAt = (seconds: number) => {
    const at = Math.max(0, seconds);
    const stretch = stretchWhere((s) => s.seconds <= at);
    return stretch.beat + (at - stretch.seconds) * stretch.bpm / 60;
  };
  return {
    secondsAt,
    beatAt,
    frameAt: (beat, sampleRate) => Math.round(secondsAt(beat) * sampleRate),
  };
}

/** The map of the song `timing` belongs to. */
export function tempoMapOf(timing: SongTiming): TempoMap {
  return createTempoMap(timing.bpm, timing.time_signature[0], timing.tempo_changes ?? []);
}

/** The beat at an interleaved sample position the engine reports. */
export function beatAtSample(map: TempoMap, samples: number, channels: number, sampleRate: number): number {
  if (channels <= 0 || sampleRate <= 0) return 0;
  return map.beatAt(samples / channels / sampleRate);
}

/** True when two songs place every beat at the same time. */
export function sameTiming(a: SongTiming, b: SongTiming): boolean {
  return a.bpm === b.bpm && a.time_signature[0] === b.time_signature[0] && sameTempoChanges(a.tempo_changes, b.tempo_changes);
}

function sameTempoChanges(a: readonly TempoChange[] | undefined, b: readonly TempoChange[] | undefined): boolean {
  const left = a ?? [];
  const right = b ?? [];
  return left === right || (left.length === right.length && left.every((change, index) => {
    const other = right[index];
    return other !== undefined && change.bar === other.bar && change.bpm === other.bpm
      && change.time_signature?.[0] === other.time_signature?.[0]
      && change.time_signature?.[1] === other.time_signature?.[1];
  }));
}
