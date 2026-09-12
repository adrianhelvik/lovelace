import { expect, it } from "vitest";
import { assignPlacementSound } from "./placementSound";
import type { Session } from "./types";

const source: Session = { bpm: 120, time_signature: [4, 4], instruments: [
  { id: 1, name: "Old", expression: "sine(@pitch)", kind: "melodic" },
  { id: 2, name: "New", expression: "saw(@pitch)", kind: "melodic" },
], patterns: [{ id: 7, name: "Shared", length_beats: 4, notes: [], instrument_id: 1 }], tracks: [
  { id: 3, name: "A", instrument: "", clips: [{ id: 10, start_bars: 0, length_bars: 1, notes: [], pattern_id: 7 }] },
  { id: 4, name: "B", instrument: "", clips: [{ id: 11, start_bars: 1, length_bars: 1, notes: [], pattern_id: 7 }] },
] };

it("revoices only the clicked placement and returns its independent phrase", () => {
  const before = structuredClone(source);
  const result = assignPlacementSound(source, 10, 2, "placement")!;
  const first = result.session.tracks[0]!.clips[0]!;
  expect(first.pattern_id).toBe(result.phraseId);
  expect(result.phraseId).not.toBe(7);
  expect(result.session.tracks[1]!.clips[0]!.pattern_id).toBe(7);
  expect(result.session.patterns?.find((phrase) => phrase.id === 7)?.instrument_id).toBe(1);
  expect(result.session.patterns?.find((phrase) => phrase.id === result.phraseId)?.instrument_id).toBe(2);
  expect(source).toEqual(before);
});

it("returns the shared phrase ID and updates every placement through that phrase", () => {
  const result = assignPlacementSound(source, 10, 2, "shared")!;
  expect(result.phraseId).toBe(7);
  expect(result.session.patterns?.find((phrase) => phrase.id === 7)?.instrument_id).toBe(2);
  expect(result.session.tracks.flatMap((track) => track.clips).map((clip) => clip.pattern_id)).toEqual([7, 7]);
});

it("rejects a stale or locked placement without changing the session", () => {
  expect(assignPlacementSound(source, 999, 2, "shared")).toBeNull();
  expect(assignPlacementSound({ ...source, tracks: [{ ...source.tracks[0]!, locked: true }] }, 10, 2, "shared")).toBeNull();
});
