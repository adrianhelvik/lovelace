// Ducks that a track takes part in, in a form the track header and the mixer
// strip can show and edit.
//
// A duck lowers its target while its trigger plays. Both ends are names: a bus
// name, a track name, or `t_<id>` for a track. The render turns a track end
// into that track's own lane, so a duck between two tracks needs no bus. A
// duck made here names its tracks as `t_<id>`, which stays right when a track
// is renamed.

import { formatDb } from "./units";
import type { Bus, Duck, Track } from "./types";

/** How much a new duck lowers its target, and how fast. */
export const NEW_DUCK = { amount_db: -8, attack_ms: 5, release_ms: 150 } as const;

/** The name a duck uses for `track`. */
export const duckNameFor = (track: Pick<Track, "id">) => `t_${track.id}`;

/** True when a duck end called `name` is `track`. A track is reached by its
 *  `t_<id>` name or by its track name, as the render resolves it. */
export function duckEndIsTrack(name: string, track: Pick<Track, "id" | "name">): boolean {
  return name === duckNameFor(track) || name === track.name;
}

/** The track a duck end means, or undefined when it means a bus. */
export function trackOfDuckEnd(name: string, tracks: readonly Track[]): Track | undefined {
  return tracks.find((track) => !track.is_group && name === duckNameFor(track))
    ?? tracks.find((track) => !track.is_group && name === track.name);
}

/** The words for a duck end: the track name, or the bus name. */
export function duckEndLabel(name: string, tracks: readonly Track[]): string {
  return trackOfDuckEnd(name, tracks)?.name ?? name;
}

/** A duck and its place in the song's duck list. */
export interface IndexedDuck { duck: Duck; index: number }

/** The ducks that lower `track` itself, not a bus it plays through. */
export function ducksOnTrack(track: Track, ducks: readonly Duck[]): IndexedDuck[] {
  return ducks.flatMap((duck, index) => (duckEndIsTrack(duck.target, track) ? [{ duck, index }] : []));
}

/** "ducked by Kick −8 dB". */
export function duckChipLabel(duck: Duck, tracks: readonly Track[]): string {
  return `ducked by ${duckEndLabel(duck.trigger, tracks)} ${formatDb(duck.amount_db)}`;
}

/** The tracks that can make `target` duck: every other track that is not a
 *  folder. */
export function duckTriggerChoices(target: Track, tracks: readonly Track[]): Track[] {
  return tracks.filter((track) => !track.is_group && track.id !== target.id);
}

/** True when `trigger` already ducks `target`. */
export function alreadyDucks(trigger: Track, target: Track, ducks: readonly Duck[]): boolean {
  return ducks.some((duck) => duckEndIsTrack(duck.trigger, trigger) && duckEndIsTrack(duck.target, target));
}

/** The duck list with one more duck: `target` gets quieter while `trigger`
 *  plays. The list comes back unchanged when that duck exists. */
export function withTrackDuck(ducks: readonly Duck[], target: Track, trigger: Track): Duck[] {
  if (alreadyDucks(trigger, target, ducks)) return [...ducks];
  return [...ducks, { trigger: duckNameFor(trigger), target: duckNameFor(target), ...NEW_DUCK, modified: true }];
}

/** The duck list with the duck at `index` changed. An edited duck is
 *  written from its fields from then on. */
export function withDuckChanged(ducks: readonly Duck[], index: number, patch: Partial<Pick<Duck, "amount_db" | "attack_ms" | "release_ms">>): Duck[] {
  return ducks.map((duck, at) => (at === index ? { ...duck, ...patch, modified: true } : duck));
}

/** The duck list without the ducks that name a removed track. Such a duck
 *  would name nothing, and the render refuses a name it cannot find. A name
 *  that a bus or a kept track still answers to stays. */
export function ducksWithoutTracks(ducks: readonly Duck[], tracks: readonly Track[], removedIds: ReadonlySet<number>, buses: readonly Bus[]): Duck[] {
  const removed = tracks.filter((track) => removedIds.has(track.id));
  const kept = tracks.filter((track) => !removedIds.has(track.id));
  const busNames = new Set(buses.map((bus) => bus.name));
  const namesNothing = (name: string) => removed.some((track) => duckEndIsTrack(name, track))
    && !busNames.has(name) && !kept.some((track) => duckEndIsTrack(name, track));
  return ducks.filter((duck) => !namesNothing(duck.trigger) && !namesNothing(duck.target));
}
