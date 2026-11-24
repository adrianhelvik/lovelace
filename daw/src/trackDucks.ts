// Ducks that a track takes part in, in a form the track header and the mixer
// strip can show and edit.
//
// A duck lowers its target while its trigger plays. Both ends are names: a bus
// name, a track name, or `t_<id>` for a track. The render turns a track end
// into that track's own lane, so a duck between two tracks needs no bus. A
// duck made here names its tracks as `t_<id>`, which stays right when a track
// is renamed.
//
// A duck can listen to one pad of the kit its trigger track plays, such as
// the kick of a drum kit. It keeps the pad's pitch, which stays right when the
// pad is renamed.

import { padLabel, pitchName, type Pad } from "./kit";
import { formatDb } from "./units";
import type { Bus, Duck, Track } from "./types";

/** The pads of the kit a track plays, in pitch order. Empty when it plays no
 *  kit. */
export type PadsOf = (track: Track) => readonly Pad[];

const noPads: PadsOf = () => [];

/** The pitch of the kick's row, C2. A pad there is the kick of a kit. */
export const KICK_PITCH = 36;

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

/** The words for a pad of `track`: its name, or its pitch when the track's
 *  kit has no such pad. */
function padWords(track: Track | undefined, pitch: number, padsOf: PadsOf): string {
  const pad = track && padsOf(track).find((p) => p.pitch === pitch);
  return pad ? padLabel(pad) : pitchName(pitch);
}

/** The words for a duck's trigger: "Kick", or "Drums · Kick" for one pad of
 *  the kit on the Drums track. */
export function duckTriggerLabel(duck: Duck, tracks: readonly Track[], padsOf: PadsOf = noPads): string {
  const end = duckEndLabel(duck.trigger, tracks);
  if (duck.trigger_pad == null) return end;
  return `${end} · ${padWords(trackOfDuckEnd(duck.trigger, tracks), duck.trigger_pad, padsOf)}`;
}

/** The trigger in the chip's short text: the pad for one pad of a kit, such
 *  as "Kick", else the track. The chip's full name keeps both. */
export function duckChipTrigger(duck: Duck, tracks: readonly Track[], padsOf: PadsOf = noPads): string {
  if (duck.trigger_pad == null) return duckEndLabel(duck.trigger, tracks);
  return padWords(trackOfDuckEnd(duck.trigger, tracks), duck.trigger_pad, padsOf);
}

/** "ducked by Kick −8 dB", or "ducked by Drums · Kick −6 dB" for a pad. */
export function duckChipLabel(duck: Duck, tracks: readonly Track[], padsOf: PadsOf = noPads): string {
  return `ducked by ${duckTriggerLabel(duck, tracks, padsOf)} ${formatDb(duck.amount_db)}`;
}

/** What can make a track duck: a whole track, or one pad of its kit. */
export interface DuckTrigger {
  track: Track;
  /** The pitch of the pad. Absent for the whole track. */
  pad?: number;
}

/** The words for a trigger in a menu: "Drums", or "Drums ▸ Kick" for a pad. */
export function duckTriggerChoiceLabel(choice: DuckTrigger, padsOf: PadsOf = noPads): string {
  return choice.pad == null ? choice.track.name : `${choice.track.name} ▸ ${padWords(choice.track, choice.pad, padsOf)}`;
}

/** The triggers that can make `target` duck: every other track that is not a
 *  folder, each followed by the pads of its kit. */
export function duckTriggerChoices(target: Track, tracks: readonly Track[], padsOf: PadsOf = noPads): DuckTrigger[] {
  return tracks
    .filter((track) => !track.is_group && track.id !== target.id)
    .flatMap((track) => [{ track }, ...padsOf(track).map((pad) => ({ track, pad: pad.pitch }))]);
}

/** The trigger to offer first when a duck is added to `target`: the kick pad
 *  of a kit on another track, when a kit has a pad on the kick's row. */
export function suggestedDuckTrigger(target: Track, tracks: readonly Track[], padsOf: PadsOf = noPads): DuckTrigger | undefined {
  return duckTriggerChoices(target, tracks, padsOf).find((choice) => choice.pad === KICK_PITCH);
}

/** The ducks that listen to the pad on `pitch` of the kit `track` plays. */
export function ducksFromPad(track: Pick<Track, "id" | "name">, pitch: number, ducks: readonly Duck[]): IndexedDuck[] {
  return ducks.flatMap((duck, index) => (duck.trigger_pad === pitch && duckEndIsTrack(duck.trigger, track) ? [{ duck, index }] : []));
}

/** "ducks Bass −8 dB": what a duck lowers, from its trigger's side. */
export function duckTargetChipLabel(duck: Duck, tracks: readonly Track[]): string {
  return `ducks ${duckEndLabel(duck.target, tracks)} ${formatDb(duck.amount_db)}`;
}

/** The tracks that `trigger` can make quieter: every other track that is not
 *  a folder. */
export function duckTargetChoices(trigger: Pick<Track, "id">, tracks: readonly Track[]): Track[] {
  return tracks.filter((track) => !track.is_group && track.id !== trigger.id);
}

/** A track name that reads as a bass line: "Bass", "Sub bass", "808". */
const BASS_NAME = /bass|\bsub\b|808/i;

/** The track to offer first when the kick of `trigger` is to duck another
 *  track: the first other track whose name reads as a bass. */
export function suggestedDuckTarget(trigger: Pick<Track, "id">, tracks: readonly Track[]): Track | undefined {
  return duckTargetChoices(trigger, tracks).find((track) => BASS_NAME.test(track.name));
}

/** True when `trigger` already ducks `target`. `pad` is the pitch of the pad
 *  of `trigger` the duck listens to, absent for the whole track. */
export function alreadyDucks(trigger: Track, target: Track, ducks: readonly Duck[], pad?: number): boolean {
  return ducks.some((duck) => duckEndIsTrack(duck.trigger, trigger) && duckEndIsTrack(duck.target, target)
    && (duck.trigger_pad ?? undefined) === pad);
}

/** The duck list with one more duck: `target` gets quieter while `trigger`
 *  plays, or while the pad `pad` of its kit plays. The list comes back
 *  unchanged when that duck exists. */
export function withTrackDuck(ducks: readonly Duck[], target: Track, trigger: Track, pad?: number): Duck[] {
  if (alreadyDucks(trigger, target, ducks, pad)) return [...ducks];
  const duck: Duck = { trigger: duckNameFor(trigger), target: duckNameFor(target), ...NEW_DUCK, modified: true };
  return [...ducks, pad == null ? duck : { ...duck, trigger_pad: pad }];
}

/** The duck list with the duck at `index` changed. An edited duck is
 *  written from its fields from then on. */
export function withDuckChanged(ducks: readonly Duck[], index: number, patch: Partial<Pick<Duck, "amount_db" | "attack_ms" | "release_ms">>): Duck[] {
  return ducks.map((duck, at) => (at === index ? { ...duck, ...patch, modified: true } : duck));
}

/** The duck list without the ducks on a pad that the trigger track's kit no
 *  longer has, as after the pad is removed or the kit replaced by another
 *  sound. Such a duck would listen to nothing. A duck stays while its track
 *  plays a kit whose text cannot be read, so a half-typed kit loses nothing.
 *  `kitUnreadable` tells whether a track plays such a kit. */
export function ducksWithoutPads(ducks: readonly Duck[], tracks: readonly Track[], padsOf: PadsOf, kitUnreadable: (track: Track) => boolean): Duck[] {
  const kept = ducks.filter((duck) => {
    if (duck.trigger_pad == null) return true;
    const track = trackOfDuckEnd(duck.trigger, tracks);
    if (!track || kitUnreadable(track)) return true;
    return padsOf(track).some((pad) => pad.pitch === duck.trigger_pad);
  });
  return kept.length === ducks.length ? [...ducks] : kept;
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
