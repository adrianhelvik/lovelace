// Chord shapes for the piano roll's chord-stamp mode: clicking a row inserts
// every interval of the chosen chord, rooted at the clicked pitch.

export interface Chord {
  name: string;
  /** Semitone offsets from the root. Always starts at 0. A single-element
   *  list ([0]) means "no chord — plain single note". */
  intervals: readonly number[];
}

/** The first entry is the default and means chord mode is off. */
export const CHORDS: readonly Chord[] = [
  { name: "—", intervals: [0] },
  { name: "Major", intervals: [0, 4, 7] },
  { name: "Minor", intervals: [0, 3, 7] },
  { name: "Diminished", intervals: [0, 3, 6] },
  { name: "Augmented", intervals: [0, 4, 8] },
  { name: "Sus2", intervals: [0, 2, 7] },
  { name: "Sus4", intervals: [0, 5, 7] },
  { name: "Major 7", intervals: [0, 4, 7, 11] },
  { name: "Minor 7", intervals: [0, 3, 7, 10] },
  { name: "Dominant 7", intervals: [0, 4, 7, 10] },
  { name: "Major 6", intervals: [0, 4, 7, 9] },
  { name: "Minor 6", intervals: [0, 3, 7, 9] },
  { name: "Add 9", intervals: [0, 4, 7, 14] },
  { name: "Power (5)", intervals: [0, 7] },
  { name: "Octave", intervals: [0, 12] },
] as const;

export const CHORD_OFF: Chord = CHORDS[0]!;

export function chordByName(name: string): Chord {
  return CHORDS.find((c) => c.name === name) ?? CHORD_OFF;
}

export function chordIsActive(c: Chord): boolean {
  return c.intervals.length > 1;
}
