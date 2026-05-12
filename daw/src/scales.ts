// Musical scales for the piano roll — row highlighting, key tinting, and the
// "snap to scale" transform. Pure data + helpers, no UI.

export const PITCH_CLASS_NAMES = [
  "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
] as const;

export interface Scale {
  name: string;
  /** Semitone offsets from the root within one octave. Always starts at 0. */
  intervals: readonly number[];
}

/** The first entry is the default and means "every pitch is in scale" — i.e.
 *  scale highlighting is effectively off. */
export const SCALES: readonly Scale[] = [
  { name: "Chromatic", intervals: [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11] },
  { name: "Major (Ionian)", intervals: [0, 2, 4, 5, 7, 9, 11] },
  { name: "Natural Minor (Aeolian)", intervals: [0, 2, 3, 5, 7, 8, 10] },
  { name: "Harmonic Minor", intervals: [0, 2, 3, 5, 7, 8, 11] },
  { name: "Melodic Minor", intervals: [0, 2, 3, 5, 7, 9, 11] },
  { name: "Dorian", intervals: [0, 2, 3, 5, 7, 9, 10] },
  { name: "Phrygian", intervals: [0, 1, 3, 5, 7, 8, 10] },
  { name: "Lydian", intervals: [0, 2, 4, 6, 7, 9, 11] },
  { name: "Mixolydian", intervals: [0, 2, 4, 5, 7, 9, 10] },
  { name: "Locrian", intervals: [0, 1, 3, 5, 6, 8, 10] },
  { name: "Major Pentatonic", intervals: [0, 2, 4, 7, 9] },
  { name: "Minor Pentatonic", intervals: [0, 3, 5, 7, 10] },
  { name: "Blues", intervals: [0, 3, 5, 6, 7, 10] },
  { name: "Whole Tone", intervals: [0, 2, 4, 6, 8, 10] },
  { name: "Phrygian Dominant", intervals: [0, 1, 4, 5, 7, 8, 10] },
  { name: "Lydian Dominant", intervals: [0, 2, 4, 6, 7, 9, 10] },
  { name: "Dorian ♭2", intervals: [0, 1, 3, 5, 7, 9, 10] },
  { name: "Altered (Super Locrian)", intervals: [0, 1, 3, 4, 6, 8, 10] },
  { name: "Hungarian Minor", intervals: [0, 2, 3, 6, 7, 8, 11] },
  { name: "Double Harmonic", intervals: [0, 1, 4, 5, 7, 8, 11] },
  { name: "Hirajoshi", intervals: [0, 2, 3, 7, 8] },
  { name: "In Sen", intervals: [0, 1, 5, 7, 10] },
  { name: "Egyptian (Suspended)", intervals: [0, 2, 5, 7, 10] },
  { name: "Octatonic (Whole-Half)", intervals: [0, 2, 3, 5, 6, 8, 9, 11] },
  { name: "Octatonic (Half-Whole)", intervals: [0, 1, 3, 4, 6, 7, 9, 10] },
  { name: "Bebop Dominant", intervals: [0, 2, 4, 5, 7, 9, 10, 11] },
  { name: "Major Bebop", intervals: [0, 2, 4, 5, 7, 8, 9, 11] },
] as const;

export const CHROMATIC: Scale = SCALES[0]!;

export function scaleByName(name: string): Scale {
  return SCALES.find((s) => s.name === name) ?? CHROMATIC;
}

const mod12 = (n: number) => ((n % 12) + 12) % 12;

/** Whether a scale is a real subset of the chromatic — i.e. highlighting/snap
 *  do anything at all. */
export function scaleIsActive(scale: Scale): boolean {
  return scale.intervals.length < 12;
}

/** Pitch classes (0..11) belonging to the scale rooted at `rootPc`. */
export function scalePitchClasses(rootPc: number, scale: Scale): Set<number> {
  return new Set(scale.intervals.map((i) => mod12(rootPc + i)));
}

export function isInScale(midi: number, rootPc: number, scale: Scale): boolean {
  return scalePitchClasses(rootPc, scale).has(mod12(midi));
}

/** Nearest MIDI pitch that is in the scale. Ties resolve upward. Falls back to
 *  the input if nothing is found within an octave (shouldn't happen for any
 *  scale that contains its root). */
export function snapPitchToScale(midi: number, rootPc: number, scale: Scale): number {
  if (!scaleIsActive(scale) || isInScale(midi, rootPc, scale)) return midi;
  for (let d = 1; d <= 6; d++) {
    if (isInScale(midi + d, rootPc, scale)) return midi + d;
    if (isInScale(midi - d, rootPc, scale)) return midi - d;
  }
  return midi;
}
