import { describe, it, expect } from "vitest";
import {
  scaleByName,
  scaleDegreeToMidi,
  midiToScaleDegree,
  snapPitchToScaleDown,
  transposeByScaleDegrees,
  diatonicChord,
  CHROMATIC,
} from "./scales";

const MAJOR = scaleByName("Major (Ionian)");
const MINOR = scaleByName("Natural Minor (Aeolian)");
const HARM = scaleByName("Harmonic Minor");

// MIDI: C4 = 60. Pitch class C = 0, A = 9.

/** Reduce a chord to its root-relative semitone-class set (the chord quality
 *  fingerprint), independent of octave/inversion. */
function quality(pitches: number[]): number[] {
  const root = pitches[0]!;
  return pitches.map((p) => ((p - root) % 12 + 12) % 12);
}

describe("degree round-trip", () => {
  it("scaleDegreeToMidi ∘ midiToScaleDegree is identity on in-scale notes (C major)", () => {
    for (let midi = 48; midi <= 84; midi++) {
      const deg = midiToScaleDegree(midi, 0, MAJOR);
      if (deg == null) continue; // accidental — not representable
      expect(scaleDegreeToMidi(deg, 0, MAJOR)).toBe(midi);
    }
  });

  it("degree 0 is the root, degree N is the octave (C major)", () => {
    expect(scaleDegreeToMidi(0, 0, MAJOR)).toBe(0); // C-1
    expect(scaleDegreeToMidi(7, 0, MAJOR)).toBe(12); // C0, an octave up
    expect(scaleDegreeToMidi(-1, 0, MAJOR)).toBe(-1); // B below (leading tone)
  });

  it("returns null for out-of-scale notes", () => {
    // C# (61) is not in C major.
    expect(midiToScaleDegree(61, 0, MAJOR)).toBeNull();
  });
});

describe("snapPitchToScaleDown — ties resolve downward", () => {
  it("an accidental exactly between two scale tones snaps to the lower one", () => {
    // D#4 (63) sits between D (62) and E (64) in C major — equidistant. Tie → D.
    expect(snapPitchToScaleDown(63, 0, MAJOR)).toBe(62);
  });
  it("snaps to the nearer scale tone when not equidistant", () => {
    // F#4 (66): nearer to F(65) below than G(67)? both distance 1 → tie → F.
    expect(snapPitchToScaleDown(66, 0, MAJOR)).toBe(65);
  });
  it("is a no-op on in-scale notes and under chromatic", () => {
    expect(snapPitchToScaleDown(64, 0, MAJOR)).toBe(64);
    expect(snapPitchToScaleDown(61, 0, CHROMATIC)).toBe(61);
  });
});

describe("transposeByScaleDegrees", () => {
  it("walks the C-major scale one degree at a time", () => {
    // C D E F G A B C — degrees +1 each.
    const seq = [60, 62, 64, 65, 67, 69, 71, 72];
    let cur = seq[0]!;
    for (let i = 1; i < seq.length; i++) {
      cur = transposeByScaleDegrees(cur, 0, MAJOR, 1);
      expect(cur).toBe(seq[i]);
    }
  });

  it("moves down a degree in A natural minor", () => {
    // A minor: A B C D E F G. From C5(72) down one degree → B4(71).
    expect(transposeByScaleDegrees(72, 9, MINOR, -1)).toBe(71);
    // From A4(69) down one → G4(67).
    expect(transposeByScaleDegrees(69, 9, MINOR, -1)).toBe(67);
  });

  it("snaps an accidental to a degree before moving", () => {
    // C#5(73) in C major snaps down to C(72), then +1 degree → D(74).
    expect(transposeByScaleDegrees(73, 0, MAJOR, 1)).toBe(74);
  });

  it("falls back to a plain semitone shift when the scale is off", () => {
    expect(transposeByScaleDegrees(60, 0, CHROMATIC, 1)).toBe(61);
    expect(transposeByScaleDegrees(60, 0, CHROMATIC, -3)).toBe(57);
  });

  it("steps of 0 are a no-op", () => {
    expect(transposeByScaleDegrees(61, 0, MAJOR, 0)).toBe(61);
  });
});

describe("diatonicChord — triad quality per degree", () => {
  // Expected triad qualities of the C-major scale (Ionian):
  // I C  major, ii Dm, iii Em, IV F major, V G major, vi Am, vii° Bdim.
  const MAJ = [0, 4, 7];
  const MIN = [0, 3, 7];
  const DIM = [0, 3, 6];
  const AUG = [0, 4, 8];

  it("every degree of C major produces the textbook triad", () => {
    const roots = [60, 62, 64, 65, 67, 69, 71]; // C D E F G A B
    const want = [MAJ, MIN, MIN, MAJ, MAJ, MIN, DIM];
    roots.forEach((r, i) => {
      expect(quality(diatonicChord(r, 0, MAJOR, false))).toEqual(want[i]);
    });
  });

  it("every degree of A natural minor produces the textbook triad", () => {
    // i Am, ii° Bdim, III C, iv Dm, v Em, VI F, VII G.
    const roots = [69, 71, 72, 74, 76, 77, 79]; // A B C D E F G
    const want = [MIN, DIM, MAJ, MIN, MIN, MAJ, MAJ];
    roots.forEach((r, i) => {
      expect(quality(diatonicChord(r, 9, MINOR, false))).toEqual(want[i]);
    });
  });

  it("harmonic minor gives an augmented III and a dominant V", () => {
    // A harmonic minor: A B C D E F G#. III = C-E-G# = augmented; V = E-G#-B = major.
    expect(quality(diatonicChord(72, 9, HARM, false))).toEqual(AUG); // C III+
    expect(quality(diatonicChord(76, 9, HARM, false))).toEqual(MAJ); // E V
  });

  it("stacks the correct in-scale root pitches (C major I)", () => {
    expect(diatonicChord(60, 0, MAJOR, false)).toEqual([60, 64, 67]); // C E G
    expect(diatonicChord(62, 0, MAJOR, false)).toEqual([62, 65, 69]); // D F A
  });
});

describe("diatonicChord — seventh chords", () => {
  const MAJ7 = [0, 4, 7, 11];
  const MIN7 = [0, 3, 7, 10];
  const DOM7 = [0, 4, 7, 10];
  const M7B5 = [0, 3, 6, 10]; // half-diminished

  it("every degree of C major produces the textbook seventh", () => {
    // Imaj7 IIm7 IIIm7 IVmaj7 V7 VIm7 VIIm7b5.
    const roots = [60, 62, 64, 65, 67, 69, 71];
    const want = [MAJ7, MIN7, MIN7, MAJ7, DOM7, MIN7, M7B5];
    roots.forEach((r, i) => {
      expect(quality(diatonicChord(r, 0, MAJOR, true))).toEqual(want[i]);
    });
  });

  it("A minor i is a min7, V is a min7 (natural minor)", () => {
    expect(quality(diatonicChord(69, 9, MINOR, true))).toEqual(MIN7); // Am7
    expect(quality(diatonicChord(76, 9, MINOR, true))).toEqual(MIN7); // Em7
  });
});

describe("diatonicChord — scale-off fallback", () => {
  it("gives a plain major triad / dominant 7th under chromatic", () => {
    expect(diatonicChord(60, 0, CHROMATIC, false)).toEqual([60, 64, 67]);
    expect(diatonicChord(60, 0, CHROMATIC, true)).toEqual([60, 64, 67, 70]);
  });
});
