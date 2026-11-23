//! Warp markers of an audio clip that follows the tempo.
//!
//! A warp marker pins a place in the audio, `at` in seconds, to a beat of
//! the clip. The audio between two markers is stretched to fit. These helpers
//! keep the markers in order and never let two meet, as the engine requires
//! (`FollowTempo::new` in `src/audio/follow.rs`).

import { followBeatAt, type FollowEdit } from "./warp";

/** Markers closer than this, in seconds, are on the same place. */
const SAME_PLACE = 0.005;
/** The least distance between the beats of two markers. */
const MIN_BEATS = 1 / 64;

const sorted = (f: FollowEdit): FollowEdit => ({ ...f, markers: [...f.markers].sort((a, b) => a.at - b.at) });

/** A marker at `at` seconds, on the beat that plays there now, so adding it
 *  changes nothing that plays. */
export function addWarpMarker(f: FollowEdit, at: number): FollowEdit {
  if (!(at >= 0) || f.markers.some((m) => Math.abs(m.at - at) < SAME_PLACE)) return f;
  const beat = Math.round(followBeatAt(f, at) * 1e6) / 1e6;
  return sorted({ ...f, markers: [...f.markers, { at, beat }] });
}

/** Marker `index`, in time order, moved to `beat`, held between the beats of
 *  its neighbours. */
export function moveWarpMarker(f: FollowEdit, index: number, beat: number): FollowEdit {
  const s = sorted(f);
  const m = s.markers[index];
  if (!m) return f;
  const before = s.markers[index - 1], after = s.markers[index + 1];
  const low = before ? before.beat + MIN_BEATS : -Infinity;
  const high = after ? after.beat - MIN_BEATS : Infinity;
  const held = Math.min(high, Math.max(low, beat));
  return { ...s, markers: s.markers.map((x, i) => (i === index ? { ...x, beat: held } : x)) };
}

export function removeWarpMarker(f: FollowEdit, index: number): FollowEdit {
  const s = sorted(f);
  return { ...s, markers: s.markers.filter((_, i) => i !== index) };
}

export function resetWarpMarkers(f: FollowEdit): FollowEdit {
  return { ...f, markers: [] };
}

/** The beat of the clip where each hit plays. `hits` are seconds in the file,
 *  and the audio given to `warp` starts `offset` seconds into the file. */
export function hitBeats(f: FollowEdit, hits: readonly number[], offset: number): number[] {
  return hits.map((h) => Math.round(followBeatAt(f, h - offset) * 1e6) / 1e6);
}

/** `beat` on the nearest line of a grid `grid` beats apart. */
export function snapBeat(beat: number, grid: number): number {
  return Math.round(beat / grid) * grid;
}
