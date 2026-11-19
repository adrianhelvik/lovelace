import { describe, expect, it } from "vitest";

import dropFixtures from "./vocalDropFixtures.json";
import fixtures from "./vocalFixtures.json";
import {
  addBendPoint,
  addCurvePoint,
  clearNote,
  constantCurve,
  curveValueAt,
  defaultVocalEdit,
  deleteCurvePoint,
  findNoteEdit,
  formatKey,
  formatPitch,
  formatVocalArgs,
  formatVocalNumber,
  holdToShiftLimit,
  isNeutral,
  keyContains,
  moveBendPoint,
  moveCurvePoint,
  parseKey,
  parseVocalArgs,
  pruneCurve,
  removeBendPoint,
  pitchToWrite,
  setNoteDrift,
  setNotePitch,
  setNoteTimes,
  setNoteVibrato,
  snapToKey,
  soundingPitch,
  splitNote,
  stepInKey,
  type Curve,
  type VocalEdit,
} from "./vocal";

/** The argument text of a fixture, after `vocal(file("take.wav"), `. */
function argsOf(text: string): string {
  const match = /^vocal\(file\("take\.wav"\), (.*)\)$/.exec(text);
  if (!match) throw new Error(`fixture text has an unexpected shape: ${text}`);
  return match[1]!;
}

const edit = (patch: Partial<VocalEdit>): VocalEdit => ({ ...defaultVocalEdit(), ...patch });

describe("vocal fixtures", () => {
  for (const fixture of fixtures) {
    it(`writes "${fixture.name}" as its canonical text`, () => {
      expect(formatVocalArgs(fixture.edit as VocalEdit)).toBe(argsOf(fixture.text));
    });

    it(`reads "${fixture.name}" back to its edit`, () => {
      expect(parseVocalArgs(argsOf(fixture.text))).toEqual(fixture.edit);
    });
  }
});

describe("formatVocalArgs", () => {
  it("writes nothing for the default edit", () => {
    expect(formatVocalArgs(defaultVocalEdit())).toBe("");
    expect(isNeutral(defaultVocalEdit())).toBe(true);
  });

  it("keeps a key alone and a note split with no pitch, so the editor shows them again", () => {
    expect(isNeutral(edit({ key: "A minor" }))).toBe(false);
    expect(formatVocalArgs(edit({ notes: [{ at: 1, length: 0.5, pitch: null, vibrato: null, drift: null }] })))
      .toBe("notes: [{ at: 1, length: 0.5 }]");
  });

  it("writes a one-point curve at any time as a bare number and drops a zero constant", () => {
    expect(formatVocalArgs(edit({ formant: [[2, 1.5]] }))).toBe("formant: 1.5");
    expect(formatVocalArgs(edit({ formant: [[0, 0]] }))).toBe("");
  });

  it("escapes quotes in a key", () => {
    expect(formatVocalArgs(edit({ key: 'A "odd" key' }))).toBe('key: "A \\"odd\\" key"');
  });
});

describe("formatVocalNumber", () => {
  it("keeps at most 4 decimals with no trailing zeros", () => {
    expect(formatVocalNumber(1)).toBe("1");
    expect(formatVocalNumber(0.5)).toBe("0.5");
    expect(formatVocalNumber(1.23456)).toBe("1.2346");
    expect(formatVocalNumber(64.30000000001)).toBe("64.3");
    expect(formatVocalNumber(-12)).toBe("-12");
    expect(formatVocalNumber(-0.00001)).toBe("0");
    expect(formatVocalNumber(0.1 + 0.2)).toBe("0.3");
  });

  it("never writes an exponent, NaN or Infinity, and holds numbers to a million either way", () => {
    expect(formatVocalNumber(1e21)).toBe("1000000");
    expect(formatVocalNumber(-1e21)).toBe("-1000000");
    expect(formatVocalNumber(1e-7)).toBe("0");
    expect(formatVocalNumber(Number.NaN)).toBe("0");
    expect(formatVocalNumber(Number.POSITIVE_INFINITY)).toBe("1000000");
    expect(formatVocalNumber(Number.NEGATIVE_INFINITY)).toBe("-1000000");
    expect(formatVocalNumber(-0)).toBe("0");
  });

  it("writes text it can read back for curves, settings and note fields at the limits", () => {
    const wild = edit({
      tune: Number.POSITIVE_INFINITY,
      glide: Number.NaN,
      transpose: [[0, 1e21]],
      bend: [[1e-7, -1e21], [2, 1]],
      notes: [{ at: 1, length: 1e21, pitch: Number.NaN, vibrato: -1e21, drift: 1e-7 }],
    });
    const text = formatVocalArgs(wild);
    expect(text).not.toMatch(/e[+-]|NaN|Infinity/);
    expect(parseVocalArgs(text)).not.toBeNull();
  });
});

describe("parseVocalArgs", () => {
  it("reads the forms a person writes by hand", () => {
    expect(parseVocalArgs("key: A minor, glide: 40ms, notes: [{ at: 1.2, length: 450ms, pitch: D4 }],")).toEqual(edit({
      key: "A minor",
      glide: 0.04,
      notes: [{ at: 1.2, length: 0.45, pitch: 62, vibrato: null, drift: null }],
    }));
    expect(parseVocalArgs("key: F# dorian, pitch_free: 1")).toBeNull();
    expect(parseVocalArgs("key: F# dorian")?.key).toBe("F# dorian");
    expect(parseVocalArgs('notes: [{ at: 0, length: 1, pitch: Bb3 }, { at: 1, length: 1, pitch: C#-1 }]')?.notes.map((n) => n.pitch))
      .toEqual([58, 1]);
    expect(parseVocalArgs("transpose: 0, formant: line { }")).toEqual(defaultVocalEdit());
    expect(parseVocalArgs("")).toEqual(defaultVocalEdit());
  });

  it("sorts the points of a line by time", () => {
    expect(parseVocalArgs("breath: line { 4: 0.6, 0: 0 }")?.breath).toEqual([[0, 0], [4, 0.6]]);
  });

  it("returns null for text the editor does not model", () => {
    for (const text of [
      "tune: 0.5 + 0.1",
      "tune: amount",
      "formant: curve(0, 3)",
      "tune: 0.8, tune: 0.9",
      "harmony: 1.5",
      "key: \"H minor\"",
      "key: \"A sideways\"",
      "speed: 2",
      "tune: 50hz",
      "notes: [{ length: 1, pitch: 60 }]",
      "notes: [{ at: 1, length: 1, wobble: 1 }]",
      "notes: [{ at: 1, length: 1, pitch: H4 }]",
      "0.8",
      "tune: 0.8 0.9",
      "key: \"A minor",
    ]) {
      expect(parseVocalArgs(text), text).toBeNull();
    }
  });
});

describe("format then parse", () => {
  /** A small deterministic random source, so a failure can be replayed. */
  function random(seed: number) {
    let state = seed;
    return () => {
      state = (state * 1664525 + 1013904223) % 4294967296;
      return state / 4294967296;
    };
  }

  function generate(next: () => number): VocalEdit {
    const pick = <T,>(items: readonly T[]) => items[Math.floor(next() * items.length)]!;
    const number = (lo: number, hi: number) => Number((lo + next() * (hi - lo)).toFixed(4));
    const curve = (lo: number, hi: number): [number, number][] => {
      const count = pick([0, 1, 2, 3, 5]);
      if (count === 0) return [];
      if (count === 1) {
        const value = number(lo, hi);
        return value === 0 ? [] : [[0, value]];
      }
      let time = 0;
      return Array.from({ length: count }, () => {
        time = Number((time + number(0.01, 3)).toFixed(4));
        return [time, number(lo, hi)] as [number, number];
      });
    };
    let at = 0;
    return {
      key: pick([null, "A minor", "C major", "F# dorian", "Bb major pentatonic", "E harmonic minor"]),
      tune: pick([0, 1, number(0, 1)]),
      glide: pick([0.04, 0, number(0, 0.5)]),
      vibrato: pick([1, 0, number(0, 2)]),
      drift: pick([1, 0, number(0, 2)]),
      harmony: pick([0, 2, -3, 7]),
      transpose: curve(-24, 24),
      bend: curve(-2, 2),
      formant: curve(-12, 12),
      gender: curve(-1, 1),
      breath: curve(0, 1),
      tension: curve(-1, 1),
      notes: Array.from({ length: pick([0, 1, 3]) }, () => {
        at = Number((at + number(0.1, 2)).toFixed(4));
        return {
          at,
          length: number(0.05, 1),
          pitch: pick([null, number(40, 80), 62]),
          vibrato: pick([null, number(0, 2)]),
          drift: pick([null, 0]),
        };
      }),
    };
  }

  it("reads back every edit it writes", () => {
    const next = random(7);
    for (let i = 0; i < 400; i++) {
      const original = generate(next);
      const text = formatVocalArgs(original);
      expect(parseVocalArgs(text), text).toEqual(original);
      expect(formatVocalArgs(parseVocalArgs(text)!)).toBe(text);
    }
  });
});

describe("keys", () => {
  it("reads keys by the engine's rules", () => {
    expect(parseKey("A minor")).toMatchObject({ root: 9, scale: "minor" });
    expect(parseKey("f# dorian")).toMatchObject({ root: 6, scale: "dorian" });
    expect(parseKey("Bb  major   pentatonic")).toMatchObject({ root: 10, scale: "major pentatonic" });
    expect(parseKey("D")).toMatchObject({ root: 2, scale: "major" });
    expect(parseKey("A blues")).toMatchObject({ root: 9, scale: "blues" });
    expect(parseKey("Amin")).toBeNull();
    expect(parseKey("H minor")).toBeNull();
    expect(formatKey(6, "dorian")).toBe("F# dorian");
  });

  it("snaps to the nearest pitch in the key, or the nearest semitone without one", () => {
    const aMinor = parseKey("A minor")!;
    expect(keyContains(aMinor, 60)).toBe(true);
    expect(keyContains(aMinor, 61)).toBe(false);
    expect(snapToKey(60.8, aMinor)).toBe(60);
    expect(snapToKey(61.2, aMinor)).toBe(62);
    expect(snapToKey(61.6, aMinor)).toBe(62);
    expect(snapToKey(61.6, null)).toBe(62);
    expect(snapToKey(60.4, null)).toBe(60);
  });

  it("snaps like the engine's Key::snap, with the lower pitch winning a tie", () => {
    const aMinor = parseKey("A minor")!;
    expect(snapToKey(69.3, aMinor)).toBe(69);
    expect(snapToKey(61.4, aMinor)).toBe(62);
    expect(snapToKey(60.4, aMinor)).toBe(60);
    expect(snapToKey(71, aMinor)).toBe(71);
    expect(snapToKey(-3.2, aMinor)).toBe(-3);
    expect(snapToKey(61, aMinor)).toBe(60);
    expect(snapToKey(66, aMinor)).toBe(65);
    expect(snapToKey(60.5, null)).toBe(60);
    expect(snapToKey(60.5001, null)).toBe(61);
    expect(snapToKey(60.6, null)).toBe(61);
    expect(snapToKey(-0.7, null)).toBe(-1);
    expect(snapToKey(Number.NaN, aMinor)).toBeNaN();
    expect(snapToKey(1e30, aMinor)).toBe(Math.fround(1e30));
  });

  it("steps along the scale like the engine's Key::step", () => {
    const aMinor = parseKey("A minor")!;
    expect(stepInKey(69, 2, aMinor)).toBe(72);
    expect(stepInKey(71, 2, aMinor)).toBe(74);
    expect(stepInKey(72, 2, aMinor)).toBe(76);
    expect(stepInKey(69, -1, aMinor)).toBe(67);
    expect(stepInKey(69, 0, aMinor)).toBe(69);
    expect(stepInKey(69, 7, aMinor)).toBe(81);
    expect(stepInKey(69, -7, aMinor)).toBe(57);
    expect(stepInKey(69, 9, aMinor)).toBe(84);
    expect(stepInKey(69, -8, aMinor)).toBe(55);
    // A pitch outside the key starts from the pitch in the key below it.
    expect(stepInKey(61, 1, aMinor)).toBe(62);
    expect(stepInKey(61, 0, aMinor)).toBe(60);
    expect(stepInKey(61, -1, aMinor)).toBe(59);
    expect(stepInKey(60, 2, null)).toBe(62);
    expect(stepInKey(60, -3, null)).toBe(57);
  });

  it("names a pitch with its cents", () => {
    expect(formatPitch(69)).toBe("A4");
    expect(formatPitch(69.12)).toBe("A4 +12 ct");
    expect(formatPitch(68.9)).toBe("A4 −10 ct");
    expect(formatPitch(60)).toBe("C4");
    expect(formatPitch(60, true)).toBe("C4 0 ct");
  });
});

describe("note operations", () => {
  const span = { start: 1.2, end: 1.65 };

  it("creates a note edit over the note's stretch when it sets a pitch", () => {
    const next = setNotePitch(defaultVocalEdit(), span, 62);
    expect(next.notes).toEqual([{ at: 1.2, length: 0.45, pitch: 62, vibrato: null, drift: null }]);
  });

  it("updates the note edit that defines the note instead of adding another", () => {
    const first = setNotePitch(defaultVocalEdit(), span, 62);
    const second = setNotePitch(first, span, 63.25);
    expect(second.notes).toEqual([{ at: 1.2, length: 0.45, pitch: 63.25, vibrato: null, drift: null }]);
    const shaped = setNoteDrift(setNoteVibrato(second, span, 0.5), span, 0);
    expect(shaped.notes).toEqual([{ at: 1.2, length: 0.45, pitch: 63.25, vibrato: 0.5, drift: 0 }]);
  });

  it("finds a note edit whose stretch holds the middle of the planned note", () => {
    const wide = edit({ notes: [{ at: 1, length: 1, pitch: 60, vibrato: null, drift: null }] });
    expect(findNoteEdit(wide, span)).toBe(0);
    expect(findNoteEdit(wide, { start: 2.5, end: 3 })).toBe(-1);
  });

  it("keeps note edits in time order", () => {
    const later = setNotePitch(defaultVocalEdit(), { start: 3, end: 3.5 }, 60);
    const both = setNotePitch(later, span, 62);
    expect(both.notes.map((note) => note.at)).toEqual([1.2, 3]);
  });

  it("clears the edit of one note and leaves the others", () => {
    const both = setNotePitch(setNotePitch(defaultVocalEdit(), span, 62), { start: 3, end: 3.5 }, 60);
    expect(clearNote(both, span).notes).toEqual([{ at: 3, length: 0.5, pitch: 60, vibrato: null, drift: null }]);
    expect(clearNote(defaultVocalEdit(), span)).toEqual(defaultVocalEdit());
  });

  it("splits a note into two note edits that cover the two halves", () => {
    const split = splitNote(defaultVocalEdit(), { start: 1, end: 2 }, 1.4);
    expect(split.notes).toEqual([
      { at: 1, length: 0.4, pitch: null, vibrato: null, drift: null },
      { at: 1.4, length: 0.6, pitch: null, vibrato: null, drift: null },
    ]);
  });

  it("gives both halves the fields of the edited note it splits", () => {
    const edited = setNotePitch(defaultVocalEdit(), { start: 1, end: 2 }, 64.3);
    const split = splitNote(edited, { start: 1, end: 2 }, 1.5);
    expect(split.notes).toEqual([
      { at: 1, length: 0.5, pitch: 64.3, vibrato: null, drift: null },
      { at: 1.5, length: 0.5, pitch: 64.3, vibrato: null, drift: null },
    ]);
  });

  it("does not split at a time outside the note", () => {
    const original = defaultVocalEdit();
    expect(splitNote(original, { start: 1, end: 2 }, 2.5)).toBe(original);
    expect(splitNote(original, { start: 1, end: 2 }, 1)).toBe(original);
  });

  it("does not split closer than 30 ms to either end of the note", () => {
    const original = defaultVocalEdit();
    expect(splitNote(original, { start: 1, end: 2 }, 1.02)).toBe(original);
    expect(splitNote(original, { start: 1, end: 2 }, 1.98)).toBe(original);
    expect(splitNote(original, { start: 1, end: 2 }, 1.03).notes.map((note) => note.length)).toEqual([0.03, 0.97]);
  });

  it("moves the times of a found note with a note edit that has no pitch", () => {
    expect(setNoteTimes(defaultVocalEdit(), { start: 1, end: 2 }, 0.8, 1.5).notes)
      .toEqual([{ at: 0.8, length: 0.7, pitch: null, vibrato: null, drift: null }]);
  });

  it("keeps the pitch, vibrato and drift of a note when its times move", () => {
    const shaped = edit({ notes: [{ at: 1, length: 1, pitch: 62, vibrato: 0.5, drift: 0 }] });
    expect(setNoteTimes(shaped, { start: 1, end: 2 }, 1, 2.25).notes)
      .toEqual([{ at: 1, length: 1.25, pitch: 62, vibrato: 0.5, drift: 0 }]);
  });

  it("shrinks a neighbour set by hand so the two notes never overlap", () => {
    const both = edit({ notes: [
      { at: 1, length: 1, pitch: 60, vibrato: null, drift: null },
      { at: 2, length: 1, pitch: 62, vibrato: null, drift: null },
    ] });
    expect(setNoteTimes(both, { start: 1, end: 2 }, 1, 2.4).notes).toEqual([
      { at: 1, length: 1.4, pitch: 60, vibrato: null, drift: null },
      { at: 2.4, length: 0.6, pitch: 62, vibrato: null, drift: null },
    ]);
    expect(setNoteTimes(both, { start: 2, end: 3 }, 1.5, 3).notes).toEqual([
      { at: 1, length: 0.5, pitch: 60, vibrato: null, drift: null },
      { at: 1.5, length: 1.5, pitch: 62, vibrato: null, drift: null },
    ]);
  });

  it("removes a neighbour set by hand when less than 30 ms of it would be left", () => {
    const both = edit({ notes: [
      { at: 1, length: 1, pitch: 60, vibrato: null, drift: null },
      { at: 2, length: 1, pitch: 62, vibrato: null, drift: null },
    ] });
    expect(setNoteTimes(both, { start: 1, end: 2 }, 1, 2.98).notes)
      .toEqual([{ at: 1, length: 1.98, pitch: 60, vibrato: null, drift: null }]);
  });
});

describe("pitchToWrite", () => {
  for (const fixture of dropFixtures) {
    const shift = {
      key: fixture.key === null ? null : parseKey(fixture.key),
      harmony: fixture.harmony,
      transpose: fixture.transpose,
    };

    it(`writes the pitch the engine needs for a dropped block: ${fixture.name}`, () => {
      expect(Math.abs(pitchToWrite(fixture.dropped, shift) - fixture.pitch)).toBeLessThan(1e-6);
    });

    it(`sounds the written pitch where the block was dropped: ${fixture.name}`, () => {
      expect(Math.abs(soundingPitch(pitchToWrite(fixture.dropped, shift), shift) - fixture.dropped)).toBeLessThan(1e-6);
    });
  }

  it("sounds a dropped block at the nearest pitch the engine can reach, for any drop, harmony and transpose", () => {
    const key = parseKey("A minor");
    for (const harmony of [-4, -1, 2, 5]) {
      for (const transpose of [-12, -5, 0, 7]) {
        const shift = { key, harmony, transpose };
        // Every pitch the engine can sound near the drops, from written
        // pitches one cent apart, in rising order.
        const reachable = Float64Array.from({ length: 6001 }, (_, index) => soundingPitch(40 + index / 100, shift)).sort();
        const nearestReachableMiss = (pitch: number) => {
          let low = 0;
          let high = reachable.length - 1;
          while (low < high) {
            const middle = (low + high) >> 1;
            if (reachable[middle]! < pitch) low = middle + 1;
            else high = middle;
          }
          const above = Math.abs(reachable[low]! - pitch);
          const below = low > 0 ? Math.abs(reachable[low - 1]! - pitch) : Infinity;
          return Math.min(above, below);
        };
        for (let cents = 6000; cents <= 8400; cents += 5) {
          const dropped = cents / 100;
          const miss = Math.abs(soundingPitch(pitchToWrite(dropped, shift), shift) - dropped);
          // The scan above is one cent apart, so it can be off by half a cent.
          if (miss > nearestReachableMiss(dropped) + 0.007) {
            throw new Error(`harmony ${harmony}, transpose ${transpose}: a block dropped at ${dropped} sounds ${miss} away, and ${nearestReachableMiss(dropped)} is reachable`);
          }
        }
      }
    }
  });
});

describe("curve operations", () => {
  it("adds points in time order", () => {
    expect(addCurvePoint(addCurvePoint([], 2, 1), 1, 3)).toEqual([[1, 3], [2, 1]]);
  });

  it("moves a point and reports where it landed after sorting", () => {
    const moved = moveCurvePoint([[0, 0], [1, 1], [2, 2]], 0, 1.5, 5);
    expect(moved).toEqual({ curve: [[1, 1], [1.5, 5], [2, 2]], index: 1 });
  });

  it("deletes a point", () => {
    expect(deleteCurvePoint([[0, 0], [1, 1]], 0)).toEqual([[1, 1]]);
  });

  it("treats a one-point curve as a constant and zero as the empty curve", () => {
    expect(curveValueAt([[3, 0.5]], 0)).toBe(0.5);
    expect(curveValueAt([[3, 0.5]], 10)).toBe(0.5);
    expect(curveValueAt([], 2)).toBe(0);
    expect(curveValueAt([[0, 0], [2, 4]], 1)).toBe(2);
    expect(constantCurve(0)).toEqual([]);
    expect(constantCurve(-0.4)).toEqual([[0, -0.4]]);
  });
});

describe("bend operations", () => {
  it("adds a bend point with an anchor 0.12 s on each side, all holding today's value", () => {
    expect(addBendPoint([], 1.24)).toEqual({ curve: [[1.12, 0], [1.24, 0], [1.36, 0]], index: 1 });
    const bent: Curve = [[0, 0.5], [4, 0.5]];
    expect(addBendPoint(bent, 2).curve).toEqual([[0, 0.5], [1.88, 0.5], [2, 0.5], [2.12, 0.5], [4, 0.5]]);
  });

  it("adds no anchor on a side that already has a point within 0.12 s", () => {
    const curve: Curve = [[1.12, 0], [1.24, 0.35], [1.36, 0]];
    expect(addBendPoint(curve, 1.3)).toEqual({ curve: [[1.12, 0], [1.24, 0.35], [1.3, 0.175], [1.36, 0]], index: 2 });
    expect(addBendPoint(curve, 1.24)).toEqual({ curve, index: 1 });
  });

  it("puts the left anchor at the start of the take for a point near it", () => {
    expect(addBendPoint([], 0.05).curve).toEqual([[0, 0], [0.05, 0], [0.17, 0]]);
  });

  it("bends only near the point when its value changes", () => {
    const { curve, index } = addBendPoint([], 1.24);
    const bent = moveBendPoint(curve, index, 1.24, 0.35);
    expect(curveValueAt(bent, 1.24)).toBe(0.35);
    expect(curveValueAt(bent, 0.5)).toBe(0);
    expect(curveValueAt(bent, 3)).toBe(0);
  });

  it("keeps a moved point between its neighbours", () => {
    const curve: Curve = [[1.12, 0], [1.24, 0.35], [1.36, 0]];
    expect(moveBendPoint(curve, 1, 2, 0.5)).toEqual([[1.12, 0], [1.359, 0.5], [1.36, 0]]);
    expect(moveBendPoint(curve, 1, 0.5, -0.2)).toEqual([[1.12, 0], [1.121, -0.2], [1.36, 0]]);
    expect(moveBendPoint(curve, 0, -1, 0)).toEqual([[0, 0], [1.24, 0.35], [1.36, 0]]);
  });

  it("removes the points that change nothing", () => {
    expect(pruneCurve([[1.12, 0], [1.24, 0], [1.36, 0]])).toEqual([]);
    expect(pruneCurve([[0, 1], [1, 1.5], [2, 2], [3, 2]])).toEqual([[0, 1], [2, 2]]);
    expect(pruneCurve([[1.12, 0], [1.24, 0.35], [1.36, 0]])).toEqual([[1.12, 0], [1.24, 0.35], [1.36, 0]]);
  });

  it("leaves nothing when the middle point of a fresh bend is removed", () => {
    expect(removeBendPoint([[1.12, 0], [1.24, 0.35], [1.36, 0]], 1)).toEqual([]);
    expect(removeBendPoint([[1, 0], [1.2, 0.5], [1.4, 0], [2, 0], [2.2, -0.3], [2.4, 0]], 1)).toEqual([[2, 0], [2.2, -0.3], [2.4, 0]]);
  });

  it("writes and reads a bend after transpose", () => {
    const edit = { ...defaultVocalEdit(), transpose: [[0, 12]] as Curve, bend: [[1.12, 0], [1.24, 0.35], [1.36, 0]] as Curve };
    expect(formatVocalArgs(edit)).toBe("transpose: 12, bend: line { 1.12: 0, 1.24: 0.35, 1.36: 0 }");
    expect(parseVocalArgs("transpose: 12, bend: line { 1.12: 0, 1.24: 0.35, 1.36: 0 }")).toEqual(edit);
  });
});

describe("the shift the engine allows", () => {
  it("holds a sounding pitch to 24 semitones from where the note was sung", () => {
    expect(holdToShiftLimit(90, 60)).toBe(84);
    expect(holdToShiftLimit(30, 60)).toBe(36);
    expect(holdToShiftLimit(70.5, 60)).toBe(70.5);
  });

  it("holds a sounding pitch to 40 Hz to 2000 Hz as well, as the engine's reachable_pitch does", () => {
    const lowest = 69 + 12 * Math.log2(40 / 440);
    const highest = 69 + 12 * Math.log2(2000 / 440);
    // Sung near the top, a move up stops at 2000 Hz before it reaches 24 semitones.
    expect(holdToShiftLimit(110, 95)).toBeCloseTo(highest, 4);
    // Sung near the bottom, a move down stops at 40 Hz.
    expect(holdToShiftLimit(10, 30)).toBeCloseTo(lowest, 4);
    // A pitch that is not a number stays where it was sung.
    expect(holdToShiftLimit(Number.NaN, 60)).toBe(60);
  });

  it("writes a pitch that sounds at the held pitch at both edges, with harmony and transpose", () => {
    const sung = 60;
    for (const harmony of [0, 2, -1]) {
      for (const transpose of [-24, -12, 0, 12, 24]) {
        const shift = { key: parseKey("A minor"), harmony, transpose };
        for (const dropped of [0, 30, 36, 84, 90, 127]) {
          const held = holdToShiftLimit(dropped, sung);
          expect(held).toBeGreaterThanOrEqual(sung - 24);
          expect(held).toBeLessThanOrEqual(sung + 24);
          const written = pitchToWrite(held, shift);
          expect(soundingPitch(written, shift), `harmony ${harmony}, transpose ${transpose}, dropped ${dropped}`).toBeCloseTo(held, 6);
        }
      }
    }
  });
});
