// Chord shapes for the piano roll's chord-stamp mode: clicking a row inserts
// every interval of the chosen chord, rooted at the clicked pitch.

export interface Chord {
  name: string;
  /** Semitone offsets from the root. Always starts at 0. A single-element
   *  list ([0]) means "no chord — plain single note". */
  intervals: readonly number[];
  /** Scale-aware stamp (sprint 588): the chord is built by stacking in-scale
   *  thirds on the clicked degree, so its quality follows the active scale
   *  instead of `intervals`. `intervals` stays as the scale-off fallback shape.
   *  Undefined for ordinary fixed-shape chords. */
  diatonic?: "triad" | "seventh";
}

/** The default chord, a single note. It means chord mode is off. */
export const CHORD_OFF: Chord = { name: "—", intervals: [0] };

/** The first entry is the default and means chord mode is off. */
export const CHORDS: readonly Chord[] = [
  CHORD_OFF,
  // Scale-aware: quality (Cm / Ddim / E♭…) falls out of the active scale.
  { name: "Diatonic Triad", intervals: [0, 4, 7], diatonic: "triad" },
  { name: "Diatonic 7th", intervals: [0, 4, 7, 10], diatonic: "seventh" },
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
  { name: "Minor Add 9", intervals: [0, 3, 7, 14] },
  { name: "Major 9", intervals: [0, 4, 7, 11, 14] },
  { name: "Minor 9", intervals: [0, 3, 7, 10, 14] },
  { name: "Dominant 9", intervals: [0, 4, 7, 10, 14] },
  { name: "Dominant 11", intervals: [0, 7, 10, 14, 17] },
  { name: "Dominant 13", intervals: [0, 4, 10, 14, 21] },
  { name: "Half-Diminished (m7♭5)", intervals: [0, 3, 6, 10] },
  { name: "Diminished 7", intervals: [0, 3, 6, 9] },
  { name: "7sus4", intervals: [0, 5, 7, 10] },
  { name: "Major 7♯11", intervals: [0, 4, 7, 11, 18] },
  { name: "Quartal", intervals: [0, 5, 10] },
  { name: "Power (5)", intervals: [0, 7] },
  { name: "Octave", intervals: [0, 12] },
] as const;

export function chordByName(name: string): Chord {
  return CHORDS.find((c) => c.name === name) ?? CHORD_OFF;
}

export function chordIsActive(c: Chord): boolean {
  return c.intervals.length > 1;
}

const PITCH_NAMES = ["C", "C♯", "D", "D♯", "E", "F", "F♯", "G", "G♯", "A", "A♯", "B"] as const;

/** Pitch-class name (0..11) → "C", "C♯", "D"… */
function pitchClassName(pc: number): string {
  return PITCH_NAMES[((pc % 12) + 12) % 12]!;
}

// Compact short-hand chord-quality names — these are what users expect to see
// on a chord display (rather than CHORDS' verbose labels). Keys are the sorted
// unique semitone-class set under root rotation.
const QUALITY_TABLE: ReadonlyArray<{ name: string; classes: readonly number[] }> = [
  { name: "5", classes: [0, 7] },
  { name: "", classes: [0, 4, 7] }, // major (just the root letter)
  { name: "m", classes: [0, 3, 7] },
  { name: "dim", classes: [0, 3, 6] },
  { name: "aug", classes: [0, 4, 8] },
  { name: "sus2", classes: [0, 2, 7] },
  { name: "sus4", classes: [0, 5, 7] },
  { name: "6", classes: [0, 4, 7, 9] },
  { name: "m6", classes: [0, 3, 7, 9] },
  { name: "7", classes: [0, 4, 7, 10] },
  { name: "maj7", classes: [0, 4, 7, 11] },
  { name: "m7", classes: [0, 3, 7, 10] },
  { name: "m7♭5", classes: [0, 3, 6, 10] },
  { name: "dim7", classes: [0, 3, 6, 9] },
  { name: "7sus4", classes: [0, 5, 7, 10] },
  { name: "add9", classes: [0, 2, 4, 7] },
  { name: "madd9", classes: [0, 2, 3, 7] },
  { name: "9", classes: [0, 2, 4, 7, 10] },
  { name: "maj9", classes: [0, 2, 4, 7, 11] },
  { name: "m9", classes: [0, 2, 3, 7, 10] },
];

const QUALITY_INDEX = new Map<string, string>(
  QUALITY_TABLE.map((q) => [q.classes.join(","), q.name]),
);

/** Identify the chord present in `pitches` (MIDI note numbers; duplicates ok).
 *  Tries each pitch class as a candidate root and returns the highest-quality
 *  match (preferring richer-named matches over plain triads when both fit).
 *  Returns the chord name (e.g. "Cmaj7", "F♯m"), the bass note's letter when
 *  it differs from the root (slash chord), or `null` if no known chord fits. */
export function identifyChord(pitches: readonly number[]): string | null {
  if (pitches.length < 2) return null;
  const classes = Array.from(new Set(pitches.map((p) => ((p % 12) + 12) % 12))).sort((a, b) => a - b);
  if (classes.length < 2) return null;
  let best: { name: string; root: number; depth: number } | null = null;
  for (const root of classes) {
    const intervals = classes
      .map((c) => ((c - root + 12) % 12))
      .sort((a, b) => a - b);
    const key = intervals.join(",");
    const quality = QUALITY_INDEX.get(key);
    if (quality == null) continue;
    const depth = intervals.length; // prefer richer chords (more notes named)
    if (!best || depth > best.depth) {
      best = { name: pitchClassName(root) + quality, root, depth };
    }
  }
  if (!best) return null;
  // Slash-chord: if the lowest pitch's class isn't the chosen root, suffix it.
  const bassClass = ((Math.min(...pitches) % 12) + 12) % 12;
  if (bassClass !== best.root) {
    return `${best.name}/${pitchClassName(bassClass)}`;
  }
  return best.name;
}
