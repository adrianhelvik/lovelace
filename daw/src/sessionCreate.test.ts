import { describe, expect, it } from "vitest";
import { addEmptyClip, appendAudioTrack, appendDrumTrack, appendInstrumentTrack, clipAddBlockedReason } from "./sessionCreate";
import type { Session, Track } from "./types";

function session(track: Partial<Track> = {}): Session {
  return {
    bpm: 120,
    time_signature: [4, 4],
    tracks: [{ id: 1, name: "Piano 1", instrument: "sine(@pitch)", clips: [], ...track }],
  };
}

describe("addEmptyClip", () => {
  it("adds a four-bar clip where the user asked", () => {
    const result = addEmptyClip(session(), 1, 2);
    expect(result?.session.tracks[0]!.clips).toEqual([
      { id: result!.clipId, start_bars: 2, length_bars: 4, notes: [] },
    ]);
  });

  it("stops the new clip where the next clip on the track starts", () => {
    const later = { id: 5, start_bars: 4, length_bars: 2, notes: [] };
    const result = addEmptyClip(session({ clips: [later] }), 1, 2);
    expect(result?.session.tracks[0]!.clips.find((clip) => clip.id === result!.clipId)).toMatchObject({ start_bars: 2, length_bars: 2 });
  });

  it("adds a one-bar clip to a drum track", () => {
    const result = addEmptyClip(session({ drum_view: true }), 1, 2);
    expect(result?.session.tracks[0]!.clips[0]).toMatchObject({ length_bars: 1 });
  });

  it("leaves a locked track unchanged", () => {
    expect(addEmptyClip(session({ locked: true }), 1, 2)).toBeNull();
  });

  it("refuses a track that does not exist", () => {
    expect(addEmptyClip(session(), 99, 0)).toBeNull();
  });
});

describe("clipAddBlockedReason", () => {
  it("explains why a locked track takes no new clips", () => {
    expect(clipAddBlockedReason({ id: 1, name: "Piano 1", instrument: "", clips: [], locked: true })).toBe("Track is locked");
  });

  it("allows an unlocked track", () => {
    expect(clipAddBlockedReason({ id: 1, name: "Piano 1", instrument: "", clips: [] })).toBeNull();
  });
});

describe("new tracks are named after their sound", () => {
  const blank = (): Session => ({ bpm: 120, time_signature: [4, 4], tracks: [] });
  const lastName = (s: Session) => s.tracks[s.tracks.length - 1]!.name;

  it("numbers tracks of the same sound instead of using the internal id", () => {
    const one = appendInstrumentTrack(blank(), "saw(@pitch) -> lpf(800, 0.5)");
    const two = appendInstrumentTrack(one.session, "saw(@pitch) -> lpf(800, 0.5)");
    expect(lastName(one.session)).toBe("Saw 1");
    expect(lastName(two.session)).toBe("Saw 2");
  });

  it("numbers drum and audio tracks the same way", () => {
    const drums = appendDrumTrack(blank());
    const audio = appendAudioTrack(appendAudioTrack(drums.session).session);
    expect(lastName(drums.session)).toBe("Drums 1");
    expect(audio.session.tracks.map(({ name }) => name)).toEqual(["Drums 1", "Audio 1", "Audio 2"]);
  });
});
