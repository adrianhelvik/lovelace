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

/** The default scale: every pitch is in it, so scale highlighting is off. */
export const CHROMATIC: Scale = { name: "Chromatic", intervals: [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11] };

/** The first entry is the default and means "every pitch is in scale" — i.e.
 *  scale highlighting is effectively off. */
export const SCALES: readonly Scale[] = [
  CHROMATIC,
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

// ── Diatonic degree math (sprint 588, "diatonic hands") ────────────────────
//
// The roll can already *highlight* and *snap* to a scale; these helpers let it
// *move* and *build chords* in scale-degree space instead of semitones. A
// global "scale degree" is a signed integer that counts steps of the scale
// across octaves: degree 0 is the root at pitch class `rootPc`, degree N (the
// scale's length) is that root an octave up, degree -1 is the leading tone
// below it, and so on. The mapping is continuous and invertible for in-scale
// notes, so degree arithmetic is just integer addition.

const floorDiv = (a: number, b: number) => Math.floor(a / b);

/** MIDI pitch for a global scale-`degree` (see module note). Inverse of
 *  {@link midiToScaleDegree} on in-scale notes. */
export function scaleDegreeToMidi(degree: number, rootPc: number, scale: Scale): number {
  const n = scale.intervals.length;
  const oct = floorDiv(degree, n);
  const idx = degree - oct * n;
  return rootPc + oct * 12 + scale.intervals[idx]!;
}

/** Global scale-degree of an **in-scale** MIDI note, or `null` if the note is
 *  not in the scale (use {@link snapPitchToScaleDown} first). */
export function midiToScaleDegree(midi: number, rootPc: number, scale: Scale): number | null {
  const rel = midi - rootPc;
  const oct = floorDiv(rel, 12);
  const semi = rel - oct * 12; // 0..11
  const idx = scale.intervals.indexOf(semi);
  if (idx < 0) return null;
  return oct * scale.intervals.length + idx;
}

/** Nearest in-scale MIDI pitch, **ties resolving downward** (documented rule for
 *  degree movement / chord roots — the lower of two equidistant scale tones
 *  wins, so an accidental lands on the note below at the half-step boundary).
 *  A no-op when the pitch is already in scale or the scale is chromatic. */
export function snapPitchToScaleDown(midi: number, rootPc: number, scale: Scale): number {
  if (!scaleIsActive(scale) || isInScale(midi, rootPc, scale)) return midi;
  for (let d = 1; d <= 6; d++) {
    if (isInScale(midi - d, rootPc, scale)) return midi - d;
    if (isInScale(midi + d, rootPc, scale)) return midi + d;
  }
  return midi;
}

/** Move `midi` by `steps` scale degrees (up = positive). Off-scale notes snap
 *  to the nearest degree first (ties down). With the scale off (chromatic) this
 *  is a plain `steps`-semitone shift, so callers never need a special case. */
export function transposeByScaleDegrees(
  midi: number,
  rootPc: number,
  scale: Scale,
  steps: number,
): number {
  if (steps === 0) return midi;
  const snapped = snapPitchToScaleDown(midi, rootPc, scale);
  const degree = midiToScaleDegree(snapped, rootPc, scale);
  if (degree == null) return midi + steps; // defensive; shouldn't happen post-snap
  return scaleDegreeToMidi(degree + steps, rootPc, scale);
}

/** A diatonic chord rooted on `rootMidi`: stacked in-scale thirds, so the
 *  quality (major/minor/dim/…) falls out of the scale automatically — degree i
 *  gives the tonic triad, ii gives a minor triad, etc. `seventh` adds the
 *  in-scale 7th. Root snaps to the nearest degree (ties down) first. With the
 *  scale off (chromatic), degree-stacking would give a whole-tone cluster, so
 *  we fall back to a plain major triad / dominant-7th — a sane, never-dead
 *  default. Returns absolute MIDI pitches, root first, ascending. */
export function diatonicChord(
  rootMidi: number,
  rootPc: number,
  scale: Scale,
  seventh: boolean,
): number[] {
  const offsets = seventh ? [0, 2, 4, 6] : [0, 2, 4];
  if (!scaleIsActive(scale)) {
    const semis = seventh ? [0, 4, 7, 10] : [0, 4, 7];
    return semis.map((s) => rootMidi + s);
  }
  const root = snapPitchToScaleDown(rootMidi, rootPc, scale);
  const degree = midiToScaleDegree(root, rootPc, scale);
  if (degree == null) return [rootMidi];
  return offsets.map((o) => scaleDegreeToMidi(degree + o, rootPc, scale));
}
