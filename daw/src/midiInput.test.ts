import { describe, expect, it } from "vitest";

import {
  activeMidiPort,
  midiTakeLengthBeats,
  midiVelocityToUnit,
  pairMidiNotes,
  pitchBendSemitones,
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
/** Sustain-pedal event: `value` >= 64 is pedal-down, below is pedal-up. */
function pedal(value: number, beat: number): TimedMidiEvent {
  return { kind: "sustain", note: 0, velocity: value, beat };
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

describe("pitchBendSemitones", () => {
  it("maps the 14-bit centre to zero", () => {
    expect(pitchBendSemitones(8192)).toBe(0);
  });
  it("maps the extremes to ±range (default ±2 semitones)", () => {
    expect(pitchBendSemitones(0)).toBeCloseTo(-2, 6);
    // 16383 is one step short of a full +range (symmetric about 8192).
    expect(pitchBendSemitones(16383)).toBeCloseTo(2 * (8191 / 8192), 6);
  });
  it("honours a custom bend range", () => {
    expect(pitchBendSemitones(8192 + 4096, 12)).toBeCloseTo(6, 6); // +half → +6
  });
});

describe("pairMidiNotes — sustain pedal (CC64) lengthens notes", () => {
  it("holds a released note until the pedal lifts", () => {
    // Key 60 down@0, up@1, but the pedal was pressed@0 and lifts@3 → the note
    // ends at 3 (the pedal lift), not at the key-up@1.
    const notes = pairMidiNotes(
      [pedal(127, 0), on(60, 0), off(60, 1), pedal(0, 3)],
      0,
      4,
    );
    expect(notes).toEqual([
      { pitch: 60, start_beats: 0, length_beats: 3, velocity: 100 / 127 },
    ]);
  });

  it("closes a pedal-held note at the clip end if the pedal never lifts", () => {
    const notes = pairMidiNotes([pedal(127, 0), on(60, 0), off(60, 1)], 0, 4);
    expect(notes).toEqual([
      { pitch: 60, start_beats: 0, length_beats: 4, velocity: 100 / 127 },
    ]);
  });

  it("retriggers a re-struck sustained pitch into two notes (no stuck note)", () => {
    // Pedal down@0. C4 down@0, up@1 (now pedal-held). Re-struck@2, up@3.
    // Pedal lifts@4. → note A runs 0..2 (ended by the restrike), note B 2..4.
    const notes = pairMidiNotes(
      [pedal(127, 0), on(60, 0), off(60, 1), on(60, 2), off(60, 3), pedal(0, 4)],
      0,
      5,
    );
    expect(notes).toHaveLength(2);
    expect(notes[0]).toMatchObject({ pitch: 60, start_beats: 0, length_beats: 2 });
    expect(notes[1]).toMatchObject({ pitch: 60, start_beats: 2, length_beats: 2 });
  });

  it("handles multiple pedal cycles independently", () => {
    // Cycle 1: pedal 0..2 holds C4 (down@0,up@1) → ends@2.
    // Cycle 2: pedal 3..5 holds E4 (down@3,up@4) → ends@5.
    const notes = pairMidiNotes(
      [
        pedal(127, 0),
        on(60, 0),
        off(60, 1),
        pedal(0, 2),
        pedal(127, 3),
        on(64, 3),
        off(64, 4),
        pedal(0, 5),
      ],
      0,
      6,
    );
    expect(notes).toEqual([
      { pitch: 60, start_beats: 0, length_beats: 2, velocity: 100 / 127 },
      { pitch: 64, start_beats: 3, length_beats: 2, velocity: 100 / 127 },
    ]);
  });

  it("does not defer a note-off that happens after the pedal already lifted", () => {
    // Pedal down@0, up@1 (nothing held yet). Then a normal note 2..3 — the
    // lifted pedal must not lengthen it.
    const notes = pairMidiNotes(
      [pedal(127, 0), pedal(0, 1), on(60, 2), off(60, 3)],
      0,
      4,
    );
    expect(notes).toEqual([
      { pitch: 60, start_beats: 2, length_beats: 1, velocity: 100 / 127 },
    ]);
  });

  it("treats CC64 value 63 as up and 64 as down (threshold boundary)", () => {
    // value 63 = up: the note ends at its own key-up@1, not held.
    const up = pairMidiNotes([pedal(63, 0), on(60, 0), off(60, 1)], 0, 4);
    expect(up[0]!.length_beats).toBe(1);
    // value 64 = down: the note is held to the clip end@4.
    const down = pairMidiNotes([pedal(64, 0), on(60, 0), off(60, 1)], 0, 4);
    expect(down[0]!.length_beats).toBe(4);
  });

  it("keeps a physically-held key sounding through a pedal lift", () => {
    // Pedal down@0. Key still held (no key-up). Pedal lifts@2. Key up@3.
    // The key was never released while pedal-held, so it ends at its key-up@3.
    const notes = pairMidiNotes(
      [pedal(127, 0), on(60, 0), pedal(0, 2), off(60, 3)],
      0,
      5,
    );
    expect(notes).toEqual([
      { pitch: 60, start_beats: 0, length_beats: 3, velocity: 100 / 127 },
    ]);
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
