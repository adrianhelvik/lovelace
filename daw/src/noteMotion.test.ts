import { describe, expect, it } from "vitest";
import type { Note, Session } from "./types";
import { DEFAULT_TREMOLO, DEFAULT_VIBRATO, withPeriodicExpression } from "./noteExpression";
import { transformTrackNotes } from "./noteMotion";

function note(overrides: Partial<Note> = {}): Note {
  return {
    pitch: 67,
    start_beats: 3.5,
    length_beats: 2,
    velocity: 0.73,
    attributes: { pan: -0.2 },
    expression: {
      bend: { from: -2, to: 5, curve: "ease_in_out" },
      tremolo: { ...DEFAULT_TREMOLO, depth: { from: 0.1, to: 0.6, curve: "ease_out" } },
      vibrato: { ...DEFAULT_VIBRATO, depth: { from: 11, to: 37, curve: "ease_in" } },
    },
    ...overrides,
  };
}

describe("track note motion", () => {
  it("edits each selected shared pattern once, updates every instance, and leaves unrelated clips alone", () => {
    const sharedNote = note({ pitch: 60, start_beats: 0 });
    const otherPatternNote = note({ pitch: 72, start_beats: 1 });
    const untouchedNote = note({ pitch: 55, start_beats: 2 });
    const session: Session = {
      bpm: 120,
      time_signature: [4, 4],
      patterns: [
        { id: 7, notes: [sharedNote], length_beats: 4 },
        { id: 8, notes: [otherPatternNote], length_beats: 4 },
      ],
      tracks: [
        {
          id: 1, name: "Lead", instrument: "sine(@pitch)", clips: [
            { id: 11, start_bars: 0, length_bars: 1, notes: [untouchedNote] },
            { id: 12, start_bars: 1, length_bars: 1, pattern_id: 7, notes: [sharedNote] },
            { id: 13, start_bars: 2, length_bars: 1, pattern_id: 7, notes: [sharedNote] },
            { id: 14, start_bars: 3, length_bars: 1, pattern_id: 8, notes: [otherPatternNote] },
            { id: 15, start_bars: 4, length_bars: 1, audio: 'file("kick.wav")', notes: [] },
          ],
        },
        {
          id: 2, name: "Harmony", instrument: "saw(@pitch)", clips: [
            { id: 21, start_bars: 0, length_bars: 1, pattern_id: 7, notes: [sharedNote] },
          ],
        },
      ],
    };

    let calls = 0;
    const edited = transformTrackNotes(session, 1, new Set([12, 13, 15]), (n) => {
      calls++;
      return withPeriodicExpression(n, "vibrato", { ...n.expression!.vibrato!, depth: { ...n.expression!.vibrato!.depth, from: 64 } });
    });
    expect(calls).toBe(1);
    const target = edited.tracks[0]!;
    const sibling = edited.tracks[1]!;

    expect(edited.patterns?.find((p) => p.id === 7)?.notes[0]?.expression?.vibrato?.depth.from).toBe(64);
    expect([target.clips[1], target.clips[2], sibling.clips[0]]
      .map((clip) => clip!.notes[0]?.expression?.vibrato?.depth.from)).toEqual([64, 64, 64]);
    expect(target.clips[0]).toBe(session.tracks[0]!.clips[0]);
    expect(target.clips[3]).toBe(session.tracks[0]!.clips[3]);
    expect(target.clips[4]).toBe(session.tracks[0]!.clips[4]);
    expect(edited.patterns?.find((p) => p.id === 8)).toBe(session.patterns?.find((p) => p.id === 8));
  });
});
