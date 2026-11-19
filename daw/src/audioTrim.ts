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

import { parseSampleEdit, setSampleTrim } from "./warp";

export interface AudioTrim {
  audio: string;
  startBars: number;
  lengthBars: number;
}

/** Longest length (bars) an audio clip can reach from its current source
 *  offset: what remains of the source. `undefined` when the source duration is
 *  not known or `audio` is not a sample expression. */
export function audioClipMaxBars(audio: string, sourceSecs: number | undefined, secondsPerBar: number): number | undefined {
  const edit = parseSampleEdit(audio);
  if (!edit || sourceSecs == null) return undefined;
  return (sourceSecs - Math.max(0, edit.trimStart ?? 0)) / secondsPerBar;
}

/** Earliest start (bars) a left-edge trim can reach for an audio clip that
 *  starts at `startBars`: where the clip would start if it played its source
 *  from the beginning. `undefined` when `audio` is not a sample expression.
 *  {@link trimAudioLeft} stops at the same bar. */
export function audioClipMinStartBars(audio: string, startBars: number, secondsPerBar: number): number | undefined {
  const edit = parseSampleEdit(audio);
  if (!edit) return undefined;
  return startBars - Math.max(0, edit.trimStart ?? 0) / secondsPerBar;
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
}): AudioTrim | null {
  const edit = parseSampleEdit(opts.audio);
  if (!edit) return null;
  const spb = opts.secondsPerBar;
  const minSecs = opts.minBars * spb;
  const ts = Math.max(0, edit.trimStart ?? 0);
  let durSecs = Math.max(minSecs, opts.newLengthBars * spb);
  const maxBars = audioClipMaxBars(opts.audio, opts.sourceSecs, spb);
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
}): AudioTrim | null {
  const edit = parseSampleEdit(opts.audio);
  if (!edit) return null;
  const spb = opts.secondsPerBar;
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
  const audio = setSampleTrim(opts.audio, newTs, te);
  return {
    audio,
    startBars: Math.max(0, opts.startBars + deltaSecs / spb),
    lengthBars: (te - newTs) / spb,
  };
}
