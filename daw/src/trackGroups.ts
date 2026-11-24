import type { Track } from "./types";
import { omit } from "./omit";

/** The drag data type of a track dragged in the arrangement's track list. */
export const TRACK_MIME = "application/x-lovelace-track";

/** Where a dragged track lands in the arrangement's track list: on the upper
 *  or lower half of another row, or below every row. */
export type TrackDrop =
  | { overId: number; half: "upper" | "lower" }
  | { end: true };

/** Take the tracks `ids` out of the list and insert them at the index that
 *  `at` picks in the remaining list. Each moved track gets `groupId`, or no
 *  group when it is undefined. */
function placeTracks(tracks: readonly Track[], ids: ReadonlySet<number>, at: (rest: Track[]) => number, groupId: number | undefined): Track[] {
  const moved = tracks
    .filter((t) => ids.has(t.id))
    .map((t) => (groupId == null ? withoutGroup(t) : { ...t, group_id: groupId }));
  const rest = tracks.filter((t) => !ids.has(t.id));
  const index = Math.max(0, Math.min(rest.length, at(rest)));
  return [...rest.slice(0, index), ...moved, ...rest.slice(index)];
}

function withoutGroup(track: Track): Track {
  if (track.group_id == null) return track;
  return omit(track, "group_id");
}

function isGroup(tracks: readonly Track[], id: number | undefined): boolean {
  return id != null && tracks.some((t) => t.id === id && t.is_group);
}

/** The group a track joins when it is dropped at `drop`, or undefined when
 *  it lands outside every group.
 *
 *  - Upper half of a group's row: before the group, outside it.
 *  - Lower half of a group's row: the group's first member.
 *  - Either half of a member's row: before or after it, in the same group.
 *  - Either half of a plain track's row: before or after it, outside any group.
 *  - Below every row: the last track, outside any group. */
export function groupOfDrop(tracks: readonly Track[], drop: TrackDrop): number | undefined {
  if ("end" in drop) return undefined;
  const over = tracks.find((t) => t.id === drop.overId);
  if (!over) return undefined;
  if (over.is_group) return drop.half === "lower" ? over.id : undefined;
  return isGroup(tracks, over.group_id) ? over.group_id : undefined;
}

/** The track list after dropping the tracks `ids` at `drop`. The tracks join
 *  the group that `groupOfDrop` gives. A group is never dropped into a group.
 *  Dropping a track on itself changes nothing. */
export function dropTracks(tracks: readonly Track[], ids: ReadonlySet<number>, drop: TrackDrop): Track[] {
  const movable = new Set([...ids].filter((id) => tracks.some((t) => t.id === id)));
  if (movable.size === 0) return [...tracks];
  if ("end" in drop) return placeTracks(tracks, movable, (rest) => rest.length, undefined);
  if (movable.has(drop.overId)) return [...tracks];
  const over = tracks.find((t) => t.id === drop.overId);
  if (!over) return [...tracks];
  const movesGroup = tracks.some((t) => movable.has(t.id) && t.is_group);
  const groupId = movesGroup ? undefined : groupOfDrop(tracks, drop);
  const indexOf = (rest: Track[], id: number) => rest.findIndex((t) => t.id === id);
  if (over.is_group && groupId === over.id) {
    return placeTracks(tracks, movable, (rest) => {
      const firstMember = rest.findIndex((t) => t.group_id === over.id);
      return firstMember >= 0 ? firstMember : indexOf(rest, over.id) + 1;
    }, groupId);
  }
  return placeTracks(tracks, movable, (rest) => indexOf(rest, over.id) + (drop.half === "upper" ? 0 : 1), groupId);
}

/** The track list after moving the tracks `ids` into the group `groupId`, as
 *  its last members. Groups among `ids` stay where they are. */
export function moveTracksToGroup(tracks: readonly Track[], ids: ReadonlySet<number>, groupId: number): Track[] {
  if (!isGroup(tracks, groupId)) return [...tracks];
  const members = new Set(tracks.filter((t) => ids.has(t.id) && !t.is_group).map((t) => t.id));
  if (members.size === 0) return [...tracks];
  return placeTracks(tracks, members, (rest) => {
    let last = rest.findIndex((t) => t.id === groupId);
    rest.forEach((t, i) => { if (t.group_id === groupId) last = i; });
    return last + 1;
  }, groupId);
}

/** The groups a track can move to: every group except the one it is in. */
export function groupsToMoveTo(tracks: readonly Track[], track: Track): Track[] {
  if (track.is_group) return [];
  return tracks.filter((t) => t.is_group && t.id !== track.group_id);
}
