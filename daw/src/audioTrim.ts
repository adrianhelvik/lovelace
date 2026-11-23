//! Pure geometry for non-destructive edge-trim of a TRUE audio clip.
//!
//! An audio clip plays a sample-valued expression once, linearly, at its
//! recorded pitch — one source-second per real-second. Its position on the
//! timeline is `start_bars`; the slice of source it plays is the `trim(…, START,
//! END)` window (seconds) inside its `audio` expression. Trimming an edge in the
//! arrangement moves BOTH so the change is non-destructive and stays in sync:
//!
//!   - Right edge: hold the start, move the window's END → the clip plays more
//!     or less material from the same offset.
//!   - Left edge: move the start AND advance the window's START by the same
//!     duration, so the audio after the new start plays at the same instant it
//!     did before ("anchored in time").
//!
//! These helpers compute the new `{audio, startBars, lengthBars}`; the caller
//! (App) supplies tempo (`secondsPerBar`) and, when known, the source duration
//! (`sourceSecs`) for source-bounds clamping. They're pure so the clamping math
//! is unit-testable without a running DAW.

import { buildSampleEdit, parseSampleEdit, setSampleTrim } from "./warp";

/** Seconds of the take that play in one bar of the clip. A clip that follows
 *  the tempo plays its take at its own tempo, so a bar holds the take's bar.
 *  Markers bend that within the clip, and a trim reads them as straight. */
function takeSecondsPerBar(audio: string, secondsPerBar: number, songBpm: number | undefined): number {
  const follow = parseSampleEdit(audio)?.follow;
  return follow && songBpm && songBpm > 0 ? (secondsPerBar * songBpm) / follow.tempo : secondsPerBar;
}

export interface AudioTrim {
  audio: string;
  startBars: number;
  lengthBars: number;
}

/** Longest length (bars) an audio clip can reach from its current source
 *  offset: what remains of the source. `undefined` when the source duration is
 *  not known or `audio` is not a sample expression. */
export function audioClipMaxBars(audio: string, sourceSecs: number | undefined, secondsPerBar: number, songBpm?: number): number | undefined {
  const edit = parseSampleEdit(audio);
  if (!edit || sourceSecs == null) return undefined;
  return (sourceSecs - Math.max(0, edit.trimStart ?? 0)) / takeSecondsPerBar(audio, secondsPerBar, songBpm);
}

/** Earliest start (bars) a left-edge trim can reach for an audio clip that
 *  starts at `startBars`: where the clip would start if it played its source
 *  from the beginning. `undefined` when `audio` is not a sample expression.
 *  {@link trimAudioLeft} stops at the same bar. */
export function audioClipMinStartBars(audio: string, startBars: number, secondsPerBar: number, songBpm?: number): number | undefined {
  const edit = parseSampleEdit(audio);
  if (!edit) return undefined;
  return startBars - Math.max(0, edit.trimStart ?? 0) / takeSecondsPerBar(audio, secondsPerBar, songBpm);
}

/** Right-edge trim: keep `startBars`, set the source window END so the retained
 *  span matches `newLengthBars`. Clamped to ≥ `minBars` and, when `sourceSecs`
 *  is known, to what remains of the source after the current offset. Returns
 *  `null` when `audio` isn't a sample expression. */
export function trimAudioRight(opts: {
  audio: string;
  startBars: number;
  newLengthBars: number;
  secondsPerBar: number;
  minBars: number;
  sourceSecs?: number;
  /** The song's tempo. A clip that follows the tempo needs it. */
  songBpm?: number;
}): AudioTrim | null {
  const edit = parseSampleEdit(opts.audio);
  if (!edit) return null;
  const spb = takeSecondsPerBar(opts.audio, opts.secondsPerBar, opts.songBpm);
  const minSecs = opts.minBars * spb;
  const ts = Math.max(0, edit.trimStart ?? 0);
  let durSecs = Math.max(minSecs, opts.newLengthBars * spb);
  const maxBars = audioClipMaxBars(opts.audio, opts.sourceSecs, opts.secondsPerBar, opts.songBpm);
  if (maxBars != null) durSecs = Math.min(durSecs, Math.max(minSecs, maxBars * spb));
  const audio = setSampleTrim(opts.audio, ts, ts + durSecs);
  return { audio, startBars: opts.startBars, lengthBars: durSecs / spb };
}

/** Left-edge trim: move `startBars` to `newStartBars` while holding the right
 *  edge, advancing the source window START by the same duration so the audio
 *  stays anchored in time. Clamped so the offset never goes below the source
 *  start, the clip start never goes below bar 0, and the retained span stays ≥
 *  `minBars`. Returns `null` when `audio` isn't a sample expression. */
export function trimAudioLeft(opts: {
  audio: string;
  startBars: number;
  lengthBars: number;
  newStartBars: number;
  secondsPerBar: number;
  minBars: number;
  sourceSecs?: number;
  /** The song's tempo. A clip that follows the tempo needs it. */
  songBpm?: number;
}): AudioTrim | null {
  const edit = parseSampleEdit(opts.audio);
  if (!edit) return null;
  const spb = takeSecondsPerBar(opts.audio, opts.secondsPerBar, opts.songBpm);
  const minSecs = opts.minBars * spb;
  const ts = Math.max(0, edit.trimStart ?? 0);
  // Current window END (secs): explicit, else the source end, else the window
  // implied by the clip's current length.
  const te = edit.trimEnd ?? opts.sourceSecs ?? ts + opts.lengthBars * spb;
  let deltaSecs = (opts.newStartBars - opts.startBars) * spb; // >0 = trim from left
  // Extending left is bounded by the source start (offset ≥ 0) and bar 0.
  const minDelta = Math.max(-ts, -opts.startBars * spb);
  // Trimming right is bounded by the minimum retained span.
  const maxDelta = te - ts - minSecs;
  deltaSecs = Math.max(minDelta, Math.min(maxDelta, deltaSecs));
  const newTs = ts + deltaSecs;
  let audio = setSampleTrim(opts.audio, newTs, te);
  // The markers of a following clip count from the trim start, so they move
  // back with it, and the clip's beats with them. Each stays on its audio.
  const moved = parseSampleEdit(audio);
  if (moved?.follow && moved.follow.markers.length > 0) {
    const beats = (deltaSecs * moved.follow.tempo) / 60;
    moved.follow = {
      ...moved.follow,
      markers: moved.follow.markers.map((m) => ({ at: m.at - deltaSecs, beat: m.beat - beats })).filter((m) => m.at >= 0),
    };
    audio = buildSampleEdit(moved);
  }
  return {
    audio,
    startBars: Math.max(0, opts.startBars + deltaSecs / spb),
    lengthBars: (te - newTs) / spb,
  };
}
