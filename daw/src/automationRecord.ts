// Automation recording — pure helpers (sprint 577).
//
// "Automation write" captures a live control gesture (fader / pan slider) while
// the transport is playing, turning it into an automation curve. Everything in
// this module is pure and total (no Solid, no DOM), so it's unit-testable in
// isolation; the App wiring (arming, sampling the transport clock, applying the
// result) lives in App.tsx.
//
// Touch-write only: we write while the pointer is down and replace exactly the
// beat range the gesture spanned, preserving points outside it. There is no
// latch / read mode (documented as future work in the sprint doc).

import type { AutoPoint } from "./types";

/** One timestamped control reading captured during a gesture. */
export interface RecSample {
  beat: number;
  value: number;
}

/**
 * Convert a raw playback cursor (in interleaved samples) to a beat position.
 * Mirrors `samplesToBeats` in transport.ts — duplicated here as a pure,
 * dependency-free function so the beat-timestamping math is unit-tested. A
 * gesture sample's beat is `sampleToBeat(positionSamples, …)` at pointer-move
 * time.
 */
export function sampleToBeat(
  positionSamples: number,
  channels: number,
  sampleRate: number,
  bpm: number,
): number {
  if (channels <= 0 || sampleRate <= 0 || bpm <= 0) return 0;
  const samplesPerBeat = sampleRate * (60 / bpm);
  return positionSamples / channels / samplesPerBeat;
}

/**
 * Collapse a run of `(beat, value)` samples to the fewest points that still
 * describe the same shape within `tolerance` (in value units). A vertical-error
 * Ramer–Douglas–Peucker: for each candidate segment we keep the sample whose
 * value deviates most from the straight line between the segment's endpoints,
 * and recurse while that deviation exceeds the tolerance. Collinear runs (zero
 * deviation) collapse; the first and last samples are always kept.
 *
 * Deviation is measured in the value axis only (not perpendicular distance in
 * mixed beat/value units) because automation error is a value error — a slow
 * ramp and a fast ramp with the same value envelope should thin identically.
 */
export function thinSamples(samples: RecSample[], tolerance: number): RecSample[] {
  if (samples.length <= 2) return samples.slice();
  const tol = Math.max(0, tolerance);

  const keep = new Array<boolean>(samples.length).fill(false);
  keep[0] = true;
  keep[samples.length - 1] = true;

  const stack: Array<[number, number]> = [[0, samples.length - 1]];
  while (stack.length > 0) {
    const [lo, hi] = stack.pop()!;
    if (hi - lo < 2) continue;
    const a = samples[lo]!;
    const b = samples[hi]!;
    const span = b.beat - a.beat;

    let maxDev = -1;
    let maxIdx = -1;
    for (let i = lo + 1; i < hi; i++) {
      const p = samples[i]!;
      // Value on the straight line a→b at p.beat (flat if the segment has no
      // beat span, e.g. samples captured while the transport was paused).
      const lineVal =
        span === 0 ? a.value : a.value + ((p.beat - a.beat) / span) * (b.value - a.value);
      const dev = Math.abs(p.value - lineVal);
      if (dev > maxDev) {
        maxDev = dev;
        maxIdx = i;
      }
    }

    if (maxIdx !== -1 && maxDev > tol) {
      keep[maxIdx] = true;
      stack.push([lo, maxIdx]);
      stack.push([maxIdx, hi]);
    }
  }

  const out: RecSample[] = [];
  for (let i = 0; i < samples.length; i++) if (keep[i]) out.push(samples[i]!);
  return out;
}

/**
 * Sort samples by beat and drop earlier duplicates at the same beat (keeping the
 * last value written to that instant). A gesture normally advances monotonically
 * in time; this guards against a stalled clock producing several samples at one
 * beat, which would otherwise defeat thinning.
 */
export function dedupeByBeat(samples: RecSample[]): RecSample[] {
  const sorted = samples.slice().sort((a, b) => a.beat - b.beat);
  const out: RecSample[] = [];
  for (const s of sorted) {
    const last = out[out.length - 1];
    if (last && Math.abs(last.beat - s.beat) < 1e-9) out[out.length - 1] = s;
    else out.push(s);
  }
  return out;
}

/**
 * Splice `points` into `existing` over the closed beat range `[startBeat,
 * endBeat]`: every existing point inside the range is replaced, every point
 * strictly outside is preserved, and the result is sorted by beat. `points`
 * carry the gesture's own `curve` shape (defaulting to linear); untouched
 * existing points keep theirs.
 */
export function spliceCurveRange(
  existing: AutoPoint[],
  points: AutoPoint[],
  startBeat: number,
  endBeat: number,
): AutoPoint[] {
  const lo = Math.min(startBeat, endBeat);
  const hi = Math.max(startBeat, endBeat);
  const EPS = 1e-9;
  const kept = existing.filter((p) => p.beat < lo - EPS || p.beat > hi + EPS);
  return [...kept, ...points].sort((a, b) => a.beat - b.beat);
}

/**
 * Full recording pipeline: dedupe + thin the raw gesture samples, then splice
 * them into the parameter's existing curve over the beat range the gesture
 * spanned. Returns the new point array (linear interpolation between recorded
 * points). An empty gesture leaves the curve untouched.
 */
export function recordIntoCurve(
  existing: AutoPoint[],
  samples: RecSample[],
  tolerance: number,
): AutoPoint[] {
  const deduped = dedupeByBeat(samples);
  if (deduped.length === 0) return existing.slice();
  const thinned = thinSamples(deduped, tolerance);
  const points: AutoPoint[] = thinned.map((s) => ({ beat: s.beat, value: s.value }));
  const start = thinned[0]!.beat;
  const end = thinned[thinned.length - 1]!.beat;
  return spliceCurveRange(existing, points, start, end);
}
