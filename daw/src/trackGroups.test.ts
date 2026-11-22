import { describe, expect, it } from "vitest";
import type { Track } from "./types";
import { dropTracks, groupsToMoveTo, moveTracksToGroup } from "./trackGroups";

const track = (id: number, name: string, extra: Partial<Track> = {}): Track => ({ id, name, instrument: "saw()", clips: [], ...extra });
const drums = track(10, "Drums", { is_group: true, instrument: "" });
const kick = track(1, "Kick", { group_id: 10 });
const snare = track(2, "Snare", { group_id: 10 });
const bass = track(3, "Bass");
const pad = track(4, "Pad");
const list = [drums, kick, snare, bass, pad];

/** Each track as "name" or "name in group". */
const shape = (tracks: Track[]) =>
  tracks.map((t) => (t.group_id != null ? `${t.name} in ${tracks.find((g) => g.id === t.group_id)?.name}` : t.name));

describe("dropping a track in the track list", () => {
  it("joins a group when dropped among its members", () => {
    expect(shape(dropTracks(list, new Set([4]), { overId: 2, half: "upper" })))
      .toEqual(["Drums", "Kick in Drums", "Pad in Drums", "Snare in Drums", "Bass"]);
  });

  it("joins a group as its last member when dropped on the lower half of the last member", () => {
    expect(shape(dropTracks(list, new Set([4]), { overId: 2, half: "lower" })))
      .toEqual(["Drums", "Kick in Drums", "Snare in Drums", "Pad in Drums", "Bass"]);
  });

  it("joins a group as its first member when dropped on the lower half of the group", () => {
    expect(shape(dropTracks(list, new Set([4]), { overId: 10, half: "lower" })))
      .toEqual(["Drums", "Pad in Drums", "Kick in Drums", "Snare in Drums", "Bass"]);
  });

  it("leaves a group when dropped next to a track outside it", () => {
    expect(shape(dropTracks(list, new Set([1]), { overId: 3, half: "lower" })))
      .toEqual(["Drums", "Snare in Drums", "Bass", "Kick", "Pad"]);
  });

  it("leaves a group when dropped on the upper half of the group", () => {
    expect(shape(dropTracks(list, new Set([2]), { overId: 10, half: "upper" })))
      .toEqual(["Snare", "Drums", "Kick in Drums", "Bass", "Pad"]);
  });

  it("leaves a group when dropped below every track", () => {
    expect(shape(dropTracks(list, new Set([1]), { end: true })))
      .toEqual(["Drums", "Snare in Drums", "Bass", "Pad", "Kick"]);
  });

  it("moves several selected tracks together", () => {
    expect(shape(dropTracks(list, new Set([3, 4]), { overId: 1, half: "upper" })))
      .toEqual(["Drums", "Bass in Drums", "Pad in Drums", "Kick in Drums", "Snare in Drums"]);
  });

  it("never puts a group inside a group", () => {
    const keys = track(11, "Keys", { is_group: true, instrument: "" });
    expect(shape(dropTracks([...list, keys], new Set([11]), { overId: 1, half: "lower" })))
      .toEqual(["Drums", "Kick in Drums", "Keys", "Snare in Drums", "Bass", "Pad"]);
  });

  it("changes nothing when a track is dropped on itself", () => {
    expect(dropTracks(list, new Set([4]), { overId: 4, half: "upper" })).toEqual(list);
  });
});

describe("moving a track to a group from its menu", () => {
  it("adds the track as the group's last member", () => {
    expect(shape(moveTracksToGroup(list, new Set([4]), 10)))
      .toEqual(["Drums", "Kick in Drums", "Snare in Drums", "Pad in Drums", "Bass"]);
  });

  it("offers every group but the one the track is in", () => {
    const keys = track(11, "Keys", { is_group: true, instrument: "" });
    expect(groupsToMoveTo([...list, keys], kick).map((g) => g.name)).toEqual(["Keys"]);
    expect(groupsToMoveTo([...list, keys], pad).map((g) => g.name)).toEqual(["Drums", "Keys"]);
  });
});
