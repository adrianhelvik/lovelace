import { describe, expect, it } from "vitest";

import {
  activeMidiPort,
  midiTakeLengthBeats,
  midiVelocityToUnit,
  pairMidiNotes,
  recordedMidiClip,
  type TimedMidiEvent,
} from "./midiInput";

/** Terse event builder for the tests. */
function on(note: number, beat: number, velocity = 100): TimedMidiEvent {
  return { kind: "on", note, velocity, beat };
}
function off(note: number, beat: number): TimedMidiEvent {
  return { kind: "off", note, velocity: 0, beat };
}

describe("midiVelocityToUnit", () => {
  it("maps 0..127 into 0..1", () => {
    expect(midiVelocityToUnit(127)).toBeCloseTo(1, 6);
    expect(midiVelocityToUnit(64)).toBeCloseTo(64 / 127, 6);
    expect(midiVelocityToUnit(0)).toBe(0);
  });
  it("clamps out-of-range values", () => {
    expect(midiVelocityToUnit(200)).toBe(1);
    expect(midiVelocityToUnit(-5)).toBe(0);
  });
});

describe("activeMidiPort", () => {
  it("prefers the requested port when present", () => {
    expect(activeMidiPort("IAC", ["Keystation", "IAC"])).toBe("IAC");
  });
  it("falls back to the first available when the request is gone", () => {
    expect(activeMidiPort("Ghost", ["Keystation", "IAC"])).toBe("Keystation");
  });
  it("falls back to the first when nothing is requested", () => {
    expect(activeMidiPort(null, ["Keystation", "IAC"])).toBe("Keystation");
  });
  it("returns null when there are no ports", () => {
    expect(activeMidiPort("Anything", [])).toBeNull();
    expect(activeMidiPort(null, [])).toBeNull();
  });
});

describe("pairMidiNotes — event → note with beat timestamps", () => {
  it("pairs a simple on/off into a note positioned relative to the clip origin", () => {
    // Capture began at beat 4; a middle-C from beat 6 to 8.
    const notes = pairMidiNotes([on(60, 6, 80), off(60, 8)], 4, 8);
    expect(notes).toEqual([
      { pitch: 60, start_beats: 2, length_beats: 2, velocity: 80 / 127 },
    ]);
  });

  it("pairs overlapping same-pitch notes LIFO (a trill / re-triggered key)", () => {
    // Two overlapping C4s: on@0, on@1, off@2, off@3. The first off closes the
    // most-recent on (the @1 one); the second off closes the @0 one.
    const notes = pairMidiNotes([on(60, 0), on(60, 1), off(60, 2), off(60, 3)], 0, 3);
    // Sorted by onset: the @0 note (len 3) then the @1 note (len 1).
    expect(notes).toHaveLength(2);
    expect(notes[0]).toMatchObject({ pitch: 60, start_beats: 0, length_beats: 3 });
    expect(notes[1]).toMatchObject({ pitch: 60, start_beats: 1, length_beats: 1 });
  });

  it("closes a note still held when capture stops at the clip end", () => {
    // On@1 with no matching off; capture ends at beat 5 → note runs 1..5.
    const notes = pairMidiNotes([on(67, 1)], 0, 5);
    expect(notes).toEqual([
      { pitch: 67, start_beats: 1, length_beats: 4, velocity: 100 / 127 },
    ]);
  });

  it("ignores a dangling note-off with no matching note-on", () => {
    // A key already down when arming produces an off with no on — dropped.
    const notes = pairMidiNotes([off(48, 2), on(48, 3), off(48, 4)], 0, 4);
    expect(notes).toEqual([
      { pitch: 48, start_beats: 3, length_beats: 1, velocity: 100 / 127 },
    ]);
  });

  it("clamps a zero-length tap up to the minimum note length", () => {
    // On and off at the same beat (one poll) → a short but audible note.
    const notes = pairMidiNotes([on(72, 2), off(72, 2)], 0, 4);
    expect(notes[0]!.length_beats).toBeGreaterThan(0);
    expect(notes[0]!.length_beats).toBeCloseTo(0.0625, 6);
  });

  it("clamps an event played before the clip origin to start at 0", () => {
    // Event beat 3 with a clip origin of 4 (a straggler from the count-in).
    const notes = pairMidiNotes([on(60, 3), off(60, 6)], 4, 6);
    expect(notes[0]!.start_beats).toBe(0);
    expect(notes[0]!.length_beats).toBe(2);
  });

  it("keeps concurrent different pitches independent (a chord)", () => {
    const notes = pairMidiNotes(
      [on(60, 0), on(64, 0), on(67, 0), off(64, 2), off(60, 2), off(67, 2)],
      0,
      2,
    );
    expect(notes.map((n) => n.pitch)).toEqual([60, 64, 67]);
    expect(notes.every((n) => n.length_beats === 2)).toBe(true);
  });

  it("returns nothing for an empty take", () => {
    expect(pairMidiNotes([], 0, 4)).toEqual([]);
  });
});

describe("midiTakeLengthBeats", () => {
  it("covers the greater of the notes' extent and the capture window", () => {
    const notes = pairMidiNotes([on(60, 0), off(60, 2)], 0, 6);
    // Notes end at 2, but the window ran to 6 → cover 6.
    expect(midiTakeLengthBeats(notes, 0, 6)).toBe(6);
  });
  it("covers a note held past the window end", () => {
    const notes = pairMidiNotes([on(60, 0)], 0, 4); // held → closes at 4
    expect(midiTakeLengthBeats(notes, 0, 4)).toBe(4);
  });
});

describe("recordedMidiClip", () => {
  it("builds a clip placed at the origin bar, sized to whole bars, with notes", () => {
    // Origin beat 8 in 4/4 → bar 2. A note 8..10 → 0..2 within the clip.
    const clip = recordedMidiClip(5, [on(60, 8, 100), off(60, 10)], 8, 10, 4);
    expect(clip).not.toBeNull();
    expect(clip!.id).toBe(5);
    expect(clip!.start_bars).toBe(2);
    expect(clip!.length_bars).toBe(1); // 2 beats rounds up to 1 bar
    expect(clip!.audio).toBeUndefined(); // it's a MIDI clip, not audio
    expect(clip!.notes).toEqual([
      { pitch: 60, start_beats: 0, length_beats: 2, velocity: 100 / 127 },
    ]);
  });

  it("rounds the clip length up to cover a take spanning several bars", () => {
    // A note running to beat 9 from origin 0, 4/4 → ceil(9/4) = 3 bars.
    const clip = recordedMidiClip(1, [on(60, 0), off(60, 9)], 0, 9, 4);
    expect(clip!.length_bars).toBe(3);
  });

  it("returns null when no playable notes were captured", () => {
    expect(recordedMidiClip(1, [], 0, 4, 4)).toBeNull();
    // A lone dangling off yields no notes → no clip.
    expect(recordedMidiClip(1, [off(60, 2)], 0, 4, 4)).toBeNull();
  });
});
