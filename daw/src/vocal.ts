//! Reads and writes the arguments of a `vocal(...)` call, and edits them.
//!
//! The text after the source in `vocal(file("take.wav"), key: "A minor",
//! tune: 0.8)` is the model of a vocal edit. This module turns that text into a
//! `VocalEdit` and back. The text it writes is canonical:
//!
//! - Only arguments that differ from the default, in slot order.
//! - A curve with one point is a bare number. A curve with more points is
//!   `line { T: V, T: V }`.
//! - Notes are `notes: [{ at: T, length: L, pitch: P }, …]`. Each of `pitch`,
//!   `vibrato` and `drift` appears only when it is set.
//! - Numbers keep at most 4 decimals with no trailing zeros.
//!
//! The note and curve operations at the end are pure functions that the vocal
//! editor uses to change an edit.

import { formatCents } from "./units";

/** Breakpoints of `[seconds, value]`, in time order. `[]` is 0 everywhere. */
export type Curve = [number, number][];

/** An edit to one stretch of the take, in seconds from the start of the file. */
export interface NoteEdit {
  at: number;
  length: number;
  pitch: number | null;
  vibrato: number | null;
  drift: number | null;
}

export interface VocalEdit {
  /** A key such as "A minor", or null to correct to the nearest semitone. */
  key: string | null;
  tune: number;
  glide: number;
  vibrato: number;
  drift: number;
  harmony: number;
  transpose: Curve;
  /** Semitones added to the pitch of every frame, after everything else. It
   *  bends the pitch line and does not move the blocks. */
  bend: Curve;
  formant: Curve;
  gender: Curve;
  breath: Curve;
  tension: Curve;
  notes: NoteEdit[];
}

/** One note as the backend plans it. Pitches are MIDI numbers with fractions. */
export interface VocalViewNote {
  start: number;
  end: number;
  /** Where the note was sung. */
  sung: number;
  /** The pitch a `NoteEdit` sets, before harmony and transpose. */
  tuned: number;
  /** Where the note sounds, with harmony and transpose at its middle. */
  target: number;
  edited: boolean;
}

/** The reply of the `vocal_view` command. */
export interface VocalView {
  duration: number;
  hop: number;
  sung: (number | null)[];
  target: (number | null)[];
  notes: VocalViewNote[];
  key: string | null;
}

export const CURVE_FIELDS = ["transpose", "formant", "gender", "breath", "tension"] as const;
export type CurveField = (typeof CURVE_FIELDS)[number];

/** Every curve in the order the text writes it. `bend` is drawn on the pitch
 *  grid, so it is not one of the lanes in `CURVE_FIELDS`. */
const WRITTEN_CURVES = ["transpose", "bend", "formant", "gender", "breath", "tension"] as const;
type WrittenCurve = (typeof WRITTEN_CURVES)[number];

const SCALAR_FIELDS = ["tune", "glide", "vibrato", "drift", "harmony"] as const;
type ScalarField = (typeof SCALAR_FIELDS)[number];

export function defaultVocalEdit(): VocalEdit {
  return {
    key: null,
    tune: 0,
    glide: 0.04,
    vibrato: 1,
    drift: 1,
    harmony: 0,
    transpose: [],
    bend: [],
    formant: [],
    gender: [],
    breath: [],
    tension: [],
    notes: [],
  };
}

const DEFAULTS = defaultVocalEdit();

/** True when the edit writes no arguments, so the clip needs no `vocal(...)`
 *  wrapper. A key alone, or a note split with no pitch, still counts as an
 *  edit here: the text keeps it so the editor shows it again on reopen. */
export function isNeutral(edit: VocalEdit): boolean {
  return formatVocalArgs(edit) === "";
}

// ── Numbers ─────────────────────────────────────────────────────────────────

/** The largest number the text holds, either way. The engine holds every
 *  shift to ±24 semitones and its other controls to small ranges, and a take
 *  is far shorter than a million seconds. */
export const VOCAL_NUMBER_LIMIT = 1_000_000;

/** Round to the 4 decimals the text keeps. */
export function roundVocal(n: number): number {
  const held = Number.isNaN(n) ? 0 : Math.max(-VOCAL_NUMBER_LIMIT, Math.min(VOCAL_NUMBER_LIMIT, n));
  const rounded = Number(held.toFixed(4));
  return Object.is(rounded, -0) ? 0 : rounded;
}

/** Write a number with at most 4 decimals and no trailing zeros. The number is
 *  held to ±`VOCAL_NUMBER_LIMIT` first, NaN is written as 0, and -0 as 0. In
 *  that range `String` never uses an exponent, so the language and the engine
 *  can always read what is written. */
export function formatVocalNumber(n: number): string {
  return String(roundVocal(n));
}

// ── Keys ────────────────────────────────────────────────────────────────────

/** Root names as the engine writes them. */
export const KEY_ROOTS = ["C", "C#", "D", "Eb", "E", "F", "F#", "G", "Ab", "A", "Bb", "B"] as const;

/** Scales the engine knows, with the semitone steps above the root. */
export const KEY_SCALES: ReadonlyArray<{ name: string; steps: readonly number[] }> = [
  { name: "major", steps: [0, 2, 4, 5, 7, 9, 11] },
  { name: "minor", steps: [0, 2, 3, 5, 7, 8, 10] },
  { name: "dorian", steps: [0, 2, 3, 5, 7, 9, 10] },
  { name: "phrygian", steps: [0, 1, 3, 5, 7, 8, 10] },
  { name: "lydian", steps: [0, 2, 4, 6, 7, 9, 11] },
  { name: "mixolydian", steps: [0, 2, 4, 5, 7, 9, 10] },
  { name: "locrian", steps: [0, 1, 3, 5, 6, 8, 10] },
  { name: "harmonic minor", steps: [0, 2, 3, 5, 7, 8, 11] },
  { name: "melodic minor", steps: [0, 2, 3, 5, 7, 9, 11] },
  { name: "major pentatonic", steps: [0, 2, 4, 7, 9] },
  { name: "minor pentatonic", steps: [0, 3, 5, 7, 10] },
  { name: "blues", steps: [0, 3, 5, 6, 7, 10] },
  { name: "chromatic", steps: [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11] },
];

export interface VocalKey {
  /** Pitch class of the root: 0 is C, 9 is A. */
  root: number;
  scale: string;
  steps: readonly number[];
}

const LETTER_PITCH: Record<string, number> = { C: 0, D: 2, E: 4, F: 5, G: 7, A: 9, B: 11 };
const mod12 = (n: number) => ((n % 12) + 12) % 12;

/** Read a key such as "A minor", "F# dorian" or "Bb major pentatonic", by the
 *  same rules as the engine. A root alone is a major key. */
export function parseKey(text: string): VocalKey | null {
  const trimmed = text.trim();
  const letter = trimmed[0]?.toUpperCase();
  const letterPitch = letter === undefined ? undefined : LETTER_PITCH[letter];
  if (letterPitch === undefined) return null;
  let root = letterPitch;
  let rest = trimmed.slice(1);
  if (rest.startsWith("#")) {
    root += 1;
    rest = rest.slice(1);
  } else if (rest.startsWith("b") && (rest.length === 1 || /^\s/.test(rest.slice(1)))) {
    // A "b" is a flat only when it ends the root, as in "Bb minor".
    root -= 1;
    rest = rest.slice(1);
  }
  if (rest !== "" && !/^\s/.test(rest)) return null;
  const scaleName = rest.trim().split(/\s+/).filter(Boolean).join(" ").toLowerCase();
  const scale = KEY_SCALES.find((item) => item.name === (scaleName === "" ? "major" : scaleName));
  if (!scale) return null;
  return { root: mod12(root), scale: scale.name, steps: scale.steps };
}

export function formatKey(root: number, scale: string): string {
  return `${KEY_ROOTS[mod12(root)]} ${scale}`;
}

/** True when the MIDI pitch `midi` (a whole number) is in the key. */
export function keyContains(key: VocalKey, midi: number): boolean {
  return key.steps.includes(mod12(Math.round(midi) - key.root));
}

/** Every pitch is in a missing key, so a step is a semitone. */
const inKey = (key: VocalKey | null, midi: number) => key === null || keyContains(key, midi);

/** The nearest whole pitch in the key at or below `midi`. */
function inKeyAtOrBelow(midi: number, key: VocalKey | null): number {
  let pitch = midi;
  while (!inKey(key, pitch)) pitch--;
  return pitch;
}

/** The nearest whole pitch in the key at or above `midi`. */
function inKeyAtOrAbove(midi: number, key: VocalKey | null): number {
  let pitch = midi;
  while (!inKey(key, pitch)) pitch++;
  return pitch;
}

/** Beyond this many semitones a pitch is left as it is, as in the engine. */
const MAX_SNAP_MIDI = 1_000_000;

/** The nearest pitch in the key as a whole MIDI number, or the nearest semitone
 *  without a key. On a tie the lower pitch wins. This is the engine's
 *  `Key::snap`, which reads the pitch as a 32-bit float. */
export function snapToKey(pitch: number, key: VocalKey | null): number {
  const midi = Math.fround(pitch);
  if (!Number.isFinite(midi) || Math.abs(midi) > MAX_SNAP_MIDI) return midi;
  const below = inKeyAtOrBelow(Math.floor(midi), key);
  const above = inKeyAtOrAbove(Math.ceil(midi), key);
  return midi - below <= above - midi ? below : above;
}

/** Walk `steps` scale steps from the whole pitch `midi`, up for a positive
 *  number and down for a negative one. A pitch outside the key starts from the
 *  nearest pitch in the key below it. Without a key a step is a semitone.
 *  This is the engine's `Key::step`. */
export function stepInKey(midi: number, steps: number, key: VocalKey | null): number {
  const perOctave = key ? new Set(key.steps).size : 12;
  let pitch = inKeyAtOrBelow(midi, key) + Math.floor(steps / perOctave) * 12;
  const remaining = ((steps % perOctave) + perOctave) % perOctave;
  for (let i = 0; i < remaining; i++) pitch = inKeyAtOrAbove(pitch + 1, key);
  return pitch;
}

/** What the engine adds to the pitch of a `NoteEdit` before the note sounds.
 *  `transpose` is the value of the transpose curve at the middle of the note. */
export interface SoundingShift {
  key: VocalKey | null;
  harmony: number;
  transpose: number;
}

/** The pitch a note with the `NoteEdit` pitch `tuned` sounds at. Harmony moves
 *  the note by scale steps from the pitch in the key nearest to it, so a note
 *  between two pitches of the key stays as far off. Then transpose moves it. */
export function soundingPitch(tuned: number, shift: SoundingShift): number {
  if (shift.harmony === 0) return tuned + shift.transpose;
  const reference = snapToKey(tuned, shift.key);
  return tuned + (stepInKey(reference, shift.harmony, shift.key) - reference) + shift.transpose;
}

/** The `NoteEdit` pitch that makes a note sound at `sounding`, or as near to
 *  it as the engine can reach. This undoes `soundingPitch`: it takes off
 *  transpose, then walks harmony back from a pitch in the key.
 *
 *  Harmony moves each pitch of the key by its own number of semitones, and a
 *  written pitch follows the pitch of the key nearest to it. So some sounding
 *  pitches have no `NoteEdit` pitch, such as one between two pitches that
 *  harmony pulls apart. The walk back therefore starts from the pitch in the
 *  key nearest to where the note sounds and from the pitch of the key on each
 *  side of it. Each start gives the written pitch nearest to the wanted one
 *  that still follows that start. The one that sounds nearest to `sounding`
 *  wins. */
export function pitchToWrite(sounding: number, shift: SoundingShift): number {
  const beforeTranspose = sounding - shift.transpose;
  if (shift.harmony === 0) return beforeTranspose;
  const nearest = snapToKey(beforeTranspose, shift.key);
  const harmonyPitches = [nearest, stepInKey(nearest, -1, shift.key), stepInKey(nearest, 1, shift.key)];
  let best = beforeTranspose;
  let bestMiss = Infinity;
  for (const harmonyPitch of harmonyPitches) {
    const startPitch = stepInKey(harmonyPitch, -shift.harmony, shift.key);
    // A written pitch follows `startPitch` from just above the middle to the
    // pitch of the key below it, up to the middle to the one above it.
    const lowest = (stepInKey(startPitch, -1, shift.key) + startPitch) / 2 + SMALLEST_PITCH_STEP;
    const highest = (startPitch + stepInKey(startPitch, 1, shift.key)) / 2;
    const written = Math.min(Math.max(beforeTranspose - (harmonyPitch - startPitch), lowest), highest);
    const miss = Math.abs(soundingPitch(written, shift) - sounding);
    if (miss < bestMiss - 1e-9) {
      best = written;
      bestMiss = miss;
    }
  }
  return best;
}

/** The smallest difference between two pitches that the written text keeps:
 *  a tenth of a cent. */
const SMALLEST_PITCH_STEP = 0.001;

const NOTE_NAMES = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];

/** A pitch as a note name and the cents away from it: "A4", "A4 +12 ct".
 *  With `alwaysCents`, zero cents are written too: "A4 0 ct". */
export function formatPitch(pitch: number, alwaysCents = false): string {
  const nearest = Math.round(pitch);
  const cents = Math.round((pitch - nearest) * 100);
  const name = `${NOTE_NAMES[mod12(nearest)]}${Math.floor(nearest / 12) - 1}`;
  if (cents === 0 && !alwaysCents) return name;
  return `${name} ${formatCents(cents)}`;
}

// ── Writing ─────────────────────────────────────────────────────────────────

const quote = (text: string) => `"${text.replace(/\\/g, "\\\\").replace(/"/g, '\\"')}"`;

function formatCurve(curve: Curve): string | null {
  const [first] = curve;
  if (first === undefined) return null;
  if (curve.length === 1) {
    const value = formatVocalNumber(first[1]);
    return value === "0" ? null : value;
  }
  const points = curve.map(([time, value]) => `${formatVocalNumber(time)}: ${formatVocalNumber(value)}`);
  return `line { ${points.join(", ")} }`;
}

function formatNoteEdit(note: NoteEdit): string {
  const parts = [`at: ${formatVocalNumber(note.at)}`, `length: ${formatVocalNumber(note.length)}`];
  if (note.pitch !== null) parts.push(`pitch: ${formatVocalNumber(note.pitch)}`);
  if (note.vibrato !== null) parts.push(`vibrato: ${formatVocalNumber(note.vibrato)}`);
  if (note.drift !== null) parts.push(`drift: ${formatVocalNumber(note.drift)}`);
  return `{ ${parts.join(", ")} }`;
}

/** The canonical argument text after the source, or "" for a neutral edit. */
export function formatVocalArgs(edit: VocalEdit): string {
  const args: string[] = [];
  if (edit.key !== null && edit.key.trim() !== "") args.push(`key: ${quote(edit.key)}`);
  for (const field of SCALAR_FIELDS) {
    const value = formatVocalNumber(edit[field]);
    if (value !== formatVocalNumber(DEFAULTS[field])) args.push(`${field}: ${value}`);
  }
  for (const field of WRITTEN_CURVES) {
    const value = formatCurve(edit[field]);
    if (value !== null) args.push(`${field}: ${value}`);
  }
  if (edit.notes.length > 0) args.push(`notes: [${edit.notes.map(formatNoteEdit).join(", ")}]`);
  return args.join(", ");
}

// ── Reading ─────────────────────────────────────────────────────────────────

type Token =
  | { kind: "number"; value: number; unit: string | null }
  | { kind: "string"; value: string }
  | { kind: "word"; value: string }
  | { kind: "symbol"; value: string }
  | { kind: "end" };

/** Thrown inside the reader when the text is outside the subset it models. */
class Unsupported extends Error {}

function tokenize(text: string): Token[] {
  const tokens: Token[] = [];
  let i = 0;
  while (i < text.length) {
    const c = text.charAt(i);
    if (/\s/.test(c)) {
      i++;
    } else if (/[0-9]/.test(c) || (c === "." && /[0-9]/.test(text[i + 1] ?? ""))) {
      const match = /^(?:\d+(?:\.\d*)?|\.\d+)/.exec(text.slice(i))!;
      i += match[0].length;
      const unit = /^[a-zA-Z]+/.exec(text.slice(i));
      if (unit) i += unit[0].length;
      tokens.push({ kind: "number", value: Number(match[0]), unit: unit ? unit[0] : null });
    } else if (c === '"') {
      let value = "";
      i++;
      while (i < text.length && text[i] !== '"') {
        if (text[i] === "\\") i++;
        value += text[i] ?? "";
        i++;
      }
      if (text[i] !== '"') throw new Unsupported("unterminated string");
      i++;
      tokens.push({ kind: "string", value });
    } else if (/[A-Za-z_]/.test(c)) {
      // A pitch literal may end in a negative octave, as in `C#-1`.
      const match = /^(?:[A-G][#b]?-\d+(?![A-Za-z0-9_#])|[A-Za-z_][A-Za-z0-9_#]*)/.exec(text.slice(i))!;
      i += match[0].length;
      tokens.push({ kind: "word", value: match[0] });
    } else if ("{}[]():,-".includes(c)) {
      tokens.push({ kind: "symbol", value: c });
      i++;
    } else {
      throw new Unsupported(`unexpected "${c}"`);
    }
  }
  tokens.push({ kind: "end" });
  return tokens;
}

const PITCH_LITERAL = /^([A-G])(#|b)?(-?\d+)$/;

/** A pitch literal such as `D4`, `C#4` or `Bb3` as a MIDI number. */
function pitchLiteral(word: string): number | null {
  const match = PITCH_LITERAL.exec(word);
  if (!match) return null;
  const [, letter = "", sign, octave] = match;
  const letterPitch = LETTER_PITCH[letter];
  if (letterPitch === undefined) return null;
  const accidental = sign === "#" ? 1 : sign === "b" ? -1 : 0;
  return (Number(octave) + 1) * 12 + letterPitch + accidental;
}

const END: Token = { kind: "end" };

class Reader {
  private position = 0;
  constructor(private readonly tokens: Token[]) {}

  peek(): Token {
    return this.tokens[this.position] ?? END;
  }

  next(): Token {
    const token = this.peek();
    if (token.kind !== "end") this.position++;
    return token;
  }

  isSymbol(symbol: string): boolean {
    const token = this.peek();
    return token.kind === "symbol" && token.value === symbol;
  }

  expectSymbol(symbol: string): void {
    if (!this.isSymbol(symbol)) throw new Unsupported(`expected "${symbol}"`);
    this.next();
  }

  word(): string {
    const token = this.next();
    if (token.kind !== "word") throw new Unsupported("expected a name");
    return token.value;
  }

  /** A number, with an optional minus sign. When `time` is set, `ms` and `s`
   *  units are read as seconds. Any other unit is outside the subset. */
  number(time = false): number {
    let sign = 1;
    if (this.isSymbol("-")) {
      this.next();
      sign = -1;
    }
    const token = this.next();
    if (token.kind !== "number") throw new Unsupported("expected a number");
    let value = token.value;
    if (token.unit !== null) {
      if (!time) throw new Unsupported("unexpected unit");
      if (token.unit === "ms") value /= 1000;
      else if (token.unit !== "s") throw new Unsupported("unexpected unit");
    }
    return sign * value;
  }

  /** A MIDI number with fractions, or a pitch literal. */
  pitch(): number {
    const token = this.peek();
    if (token.kind === "word") {
      const midi = pitchLiteral(token.value);
      if (midi === null) throw new Unsupported("expected a pitch");
      this.next();
      return midi;
    }
    return this.number();
  }

  /** A key as a string, or as bare words such as `A minor`. */
  key(): string {
    const token = this.peek();
    if (token.kind === "string") {
      this.next();
      return token.value;
    }
    const words: string[] = [];
    while (this.peek().kind === "word") words.push(this.word());
    if (words.length === 0) throw new Unsupported("expected a key");
    return words.join(" ");
  }

  /** A bare number is a constant. `line { T: V, … }` is a curve. */
  curve(): Curve {
    const token = this.peek();
    if (token.kind === "word" && token.value === "line") {
      this.next();
      this.expectSymbol("{");
      const points: Curve = [];
      while (!this.isSymbol("}")) {
        const time = this.number(true);
        this.expectSymbol(":");
        points.push([time, this.number()]);
        if (!this.isSymbol(",")) break;
        this.next();
      }
      this.expectSymbol("}");
      return sortCurve(points);
    }
    const value = this.number();
    return value === 0 ? [] : [[0, value]];
  }

  noteEdit(): NoteEdit {
    this.expectSymbol("{");
    const note: Partial<NoteEdit> = {};
    while (!this.isSymbol("}")) {
      const name = this.word();
      if (name in note) throw new Unsupported(`"${name}" given twice`);
      this.expectSymbol(":");
      switch (name) {
        case "at":
        case "length":
          note[name] = this.number(true);
          break;
        case "pitch":
          note.pitch = this.pitch();
          break;
        case "vibrato":
        case "drift":
          note[name] = this.number();
          break;
        default:
          throw new Unsupported(`unknown note field "${name}"`);
      }
      if (!this.isSymbol(",")) break;
      this.next();
    }
    this.expectSymbol("}");
    if (note.at === undefined || note.length === undefined) throw new Unsupported("a note needs at and length");
    return {
      at: note.at,
      length: note.length,
      pitch: note.pitch ?? null,
      vibrato: note.vibrato ?? null,
      drift: note.drift ?? null,
    };
  }

  notes(): NoteEdit[] {
    this.expectSymbol("[");
    const notes: NoteEdit[] = [];
    while (!this.isSymbol("]")) {
      notes.push(this.noteEdit());
      if (!this.isSymbol(",")) break;
      this.next();
    }
    this.expectSymbol("]");
    return notes;
  }
}

/** Read the argument text after the source of a `vocal(...)` call. Returns
 *  null for text the editor does not model, such as arithmetic, variables or
 *  `curve(...)`. The editor leaves that text alone. */
export function parseVocalArgs(text: string): VocalEdit | null {
  try {
    const reader = new Reader(tokenize(text));
    const edit = defaultVocalEdit();
    const seen = new Set<string>();
    while (reader.peek().kind !== "end") {
      const name = reader.word();
      if (seen.has(name)) throw new Unsupported(`"${name}" given twice`);
      seen.add(name);
      reader.expectSymbol(":");
      if (name === "key") {
        const key = reader.key();
        if (!parseKey(key)) throw new Unsupported("unknown key");
        edit.key = key;
      } else if (name === "glide") {
        edit.glide = reader.number(true);
      } else if (name === "harmony") {
        const steps = reader.number();
        if (!Number.isInteger(steps)) throw new Unsupported("harmony is a whole number");
        edit.harmony = steps;
      } else if ((SCALAR_FIELDS as readonly string[]).includes(name)) {
        edit[name as ScalarField] = reader.number();
      } else if ((WRITTEN_CURVES as readonly string[]).includes(name)) {
        edit[name as WrittenCurve] = reader.curve();
      } else if (name === "notes") {
        edit.notes = reader.notes();
      } else {
        throw new Unsupported(`unknown argument "${name}"`);
      }
      if (reader.peek().kind === "end") break;
      reader.expectSymbol(",");
    }
    return edit;
  } catch (error) {
    if (error instanceof Unsupported) return null;
    throw error;
  }
}

// ── Note operations ─────────────────────────────────────────────────────────

/** The stretch of a planned note, as the view reports it. */
export interface NoteSpan {
  start: number;
  end: number;
}

const SAME_TIME = 1e-3;

/** The shortest note, in seconds. The engine drops the part of a found note
 *  that a note edit leaves when that part is shorter. */
export const MIN_NOTE_SECONDS = 0.03;

/** Slack for times that went through 4-decimal rounding. */
const TIME_SLACK = 1e-6;

/** Index of the `NoteEdit` that defines the planned note `span`, or -1. A
 *  stretch with the same start and length wins. Otherwise the stretch that
 *  holds the middle of the note does. */
export function findNoteEdit(edit: VocalEdit, span: NoteSpan): number {
  const exact = edit.notes.findIndex((note) =>
    Math.abs(note.at - span.start) < SAME_TIME && Math.abs(note.length - (span.end - span.start)) < SAME_TIME);
  if (exact >= 0) return exact;
  const middle = (span.start + span.end) / 2;
  return edit.notes.findIndex((note) => note.at <= middle && middle < note.at + note.length);
}

function sortNotes(notes: NoteEdit[]): NoteEdit[] {
  return [...notes].sort((a, b) => a.at - b.at);
}

/** Change the fields of the note at `span`. When no `NoteEdit` defines it yet,
 *  one is created over the note's start and length. */
function updateNote(edit: VocalEdit, span: NoteSpan, patch: Partial<Pick<NoteEdit, "pitch" | "vibrato" | "drift">>): VocalEdit {
  const index = findNoteEdit(edit, span);
  if (index >= 0) {
    return { ...edit, notes: edit.notes.map((note, i) => (i === index ? { ...note, ...patch } : note)) };
  }
  const created: NoteEdit = {
    at: roundVocal(span.start),
    length: roundVocal(span.end - span.start),
    pitch: null,
    vibrato: null,
    drift: null,
    ...patch,
  };
  return { ...edit, notes: sortNotes([...edit.notes, created]) };
}

export function setNotePitch(edit: VocalEdit, span: NoteSpan, pitch: number): VocalEdit {
  return updateNote(edit, span, { pitch: roundVocal(pitch) });
}

export function setNoteVibrato(edit: VocalEdit, span: NoteSpan, amount: number | null): VocalEdit {
  return updateNote(edit, span, { vibrato: amount === null ? null : roundVocal(amount) });
}

export function setNoteDrift(edit: VocalEdit, span: NoteSpan, amount: number | null): VocalEdit {
  return updateNote(edit, span, { drift: amount === null ? null : roundVocal(amount) });
}

/** Remove the `NoteEdit` that defines the note at `span`, so the note follows
 *  the take settings again. */
export function clearNote(edit: VocalEdit, span: NoteSpan): VocalEdit {
  const index = findNoteEdit(edit, span);
  if (index < 0) return edit;
  return { ...edit, notes: edit.notes.filter((_, i) => i !== index) };
}

/** Split the note at `span` at `time` into two `NoteEdit`s that cover the two
 *  halves. Both halves keep the fields of the stretch they came from. When
 *  `time` is less than `MIN_NOTE_SECONDS` from either end, or outside the
 *  note, the edit is returned unchanged. */
export function splitNote(edit: VocalEdit, span: NoteSpan, time: number): VocalEdit {
  const index = findNoteEdit(edit, span);
  const found = edit.notes[index];
  const source: NoteEdit = found ?? { at: span.start, length: span.end - span.start, pitch: null, vibrato: null, drift: null };
  const start = source.at;
  const end = source.at + source.length;
  const cut = roundVocal(time);
  if (!(cut - start >= MIN_NOTE_SECONDS - TIME_SLACK && end - cut >= MIN_NOTE_SECONDS - TIME_SLACK)) return edit;
  const first: NoteEdit = { ...source, at: roundVocal(start), length: roundVocal(cut - start) };
  const second: NoteEdit = { ...source, at: cut, length: roundVocal(end - cut) };
  const rest = found ? edit.notes.filter((_, i) => i !== index) : edit.notes;
  return { ...edit, notes: sortNotes([...rest, first, second]) };
}

/** The parts of `note` outside `start` to `end` seconds. A part shorter than
 *  `MIN_NOTE_SECONDS` is dropped. */
function partsOutside(note: NoteEdit, start: number, end: number): NoteEdit[] {
  const noteEnd = note.at + note.length;
  if (noteEnd <= start + TIME_SLACK || note.at >= end - TIME_SLACK) return [note];
  const parts: NoteEdit[] = [];
  if (start - note.at >= MIN_NOTE_SECONDS - TIME_SLACK) parts.push({ ...note, length: roundVocal(start - note.at) });
  if (noteEnd - end >= MIN_NOTE_SECONDS - TIME_SLACK) parts.push({ ...note, at: end, length: roundVocal(noteEnd - end) });
  return parts;
}

/** Move the start and end of the note at `span` to `start` and `end` seconds.
 *  Its `NoteEdit` keeps its pitch, vibrato and drift. A note with none gets one
 *  with no pitch, so it stays automatic. Every other `NoteEdit` that the new
 *  times overlap keeps only its parts outside them, as the engine does with a
 *  found note. */
export function setNoteTimes(edit: VocalEdit, span: NoteSpan, start: number, end: number): VocalEdit {
  const index = findNoteEdit(edit, span);
  const fields = edit.notes[index] ?? { pitch: null, vibrato: null, drift: null };
  const at = roundVocal(start);
  const stop = roundVocal(end);
  const moved: NoteEdit = { ...fields, at, length: roundVocal(stop - at) };
  const others = edit.notes.filter((_, i) => i !== index).flatMap((note) => partsOutside(note, at, stop));
  return { ...edit, notes: sortNotes([...others, moved]) };
}

// ── Curve operations ────────────────────────────────────────────────────────

function sortCurve(curve: Curve): Curve {
  return curve.map((point, index) => ({ point, index }))
    .sort((a, b) => a.point[0] - b.point[0] || a.index - b.index)
    .map(({ point }) => point);
}

/** The value of `curve` at `seconds`, as the engine reads it: straight lines
 *  between points, held before the first point and after the last. */
export function curveValueAt(curve: Curve, seconds: number): number {
  const [first, ...rest] = curve;
  if (first === undefined) return 0;
  let [t0, v0] = first;
  if (seconds <= t0) return v0;
  for (const [t1, v1] of rest) {
    if (seconds <= t1) return t1 <= t0 ? v1 : v0 + (v1 - v0) * ((seconds - t0) / (t1 - t0));
    [t0, v0] = [t1, v1];
  }
  return v0;
}

/** A curve that holds `value` everywhere. 0 is the empty curve. */
export function constantCurve(value: number): Curve {
  const rounded = roundVocal(value);
  return rounded === 0 ? [] : [[0, rounded]];
}

export function addCurvePoint(curve: Curve, time: number, value: number): Curve {
  return sortCurve([...curve, [roundVocal(Math.max(0, time)), roundVocal(value)]]);
}

/** Move point `index` to another time and value, keeping the curve in time
 *  order. Returns the curve and the point's index after sorting. */
export function moveCurvePoint(curve: Curve, index: number, time: number, value: number): { curve: Curve; index: number } {
  if (!curve[index]) return { curve, index };
  const moved: [number, number] = [roundVocal(Math.max(0, time)), roundVocal(value)];
  const others = curve.filter((_, i) => i !== index);
  let at = others.findIndex(([t]) => t > moved[0]);
  if (at < 0) at = others.length;
  return { curve: [...others.slice(0, at), moved, ...others.slice(at)], index: at };
}

export function deleteCurvePoint(curve: Curve, index: number): Curve {
  return curve.filter((_, i) => i !== index);
}

// ── Bend operations ─────────────────────────────────────────────────────────

/** How far from a new bend point its anchors sit, in seconds. */
export const BEND_ANCHOR_SECONDS = 0.12;

/** The closest two points of a curve may be, in seconds. */
const POINT_GAP = 0.001;

/** Add a point to the bend curve at `time`, holding the value the curve has
 *  there now. When no point lies within `BEND_ANCHOR_SECONDS` on a side, an
 *  anchor that also holds today's value is added on that side, so a drag of
 *  the new point bends only the pitch near it. A point already at `time` is
 *  used as it is. Returns the curve and the index of the point at `time`. */
export function addBendPoint(curve: Curve, time: number): { curve: Curve; index: number } {
  const at = roundVocal(Math.max(0, time));
  const existing = curve.findIndex(([t]) => Math.abs(t - at) < SAME_TIME);
  if (existing >= 0) return { curve, index: existing };
  const points: Curve = [...curve, [at, roundVocal(curveValueAt(curve, at))]];
  const before = roundVocal(Math.max(0, at - BEND_ANCHOR_SECONDS));
  const after = roundVocal(at + BEND_ANCHOR_SECONDS);
  if (before < at - POINT_GAP && !curve.some(([t]) => t < at && t >= before - TIME_SLACK)) points.push([before, roundVocal(curveValueAt(curve, before))]);
  if (!curve.some(([t]) => t > at && t <= after + TIME_SLACK)) points.push([after, roundVocal(curveValueAt(curve, after))]);
  const sorted = sortCurve(points);
  return { curve: sorted, index: sorted.findIndex(([t]) => t === at) };
}

/** Move point `index` to `time` and `value`. The point stays between its
 *  neighbours, so the order of the points never changes. */
export function moveBendPoint(curve: Curve, index: number, time: number, value: number): Curve {
  if (!curve[index]) return curve;
  const before = curve[index - 1], after = curve[index + 1];
  const lowest = before ? before[0] + POINT_GAP : 0;
  const highest = after ? after[0] - POINT_GAP : Infinity;
  const moved: [number, number] = [roundVocal(Math.min(highest, Math.max(lowest, time))), roundVocal(value)];
  return curve.map((point, i) => (i === index ? moved : point));
}

/** Remove the points that change nothing: a point whose value is what the
 *  curve would have at its time without it. A curve that is 0 everywhere
 *  becomes the empty curve. */
export function pruneCurve(curve: Curve): Curve {
  let points = curve;
  for (let index = 0; index < points.length;) {
    const [time, value] = points[index]!;
    const without = points.filter((_, i) => i !== index);
    if (Math.abs(curveValueAt(without, time) - value) < 1e-4) {
      points = without;
      index = 0;
    } else {
      index++;
    }
  }
  return points;
}

/** Remove point `index` of a bend curve, then the points that no longer
 *  change anything. */
export function removeBendPoint(curve: Curve, index: number): Curve {
  return pruneCurve(deleteCurvePoint(curve, index));
}

/** How far the engine lets a note move from where it was sung, in semitones,
 *  either way. It holds the total shift of every frame to this. */
export const MAX_SHIFT_SEMITONES = 24;

/** A frequency in Hz as a MIDI number with fractions, worked out in 32-bit
 *  floats as the engine's `hz_to_midi` does. */
const hzToMidi = (hz: number) => Math.fround(69 + Math.fround(12 * Math.fround(Math.log2(Math.fround(Math.fround(hz) / 440)))));

/** The lowest and highest pitch the engine lets anything sound at: 40 Hz and
 *  2000 Hz. */
export const LOWEST_SOUNDING_PITCH = hzToMidi(40);
export const HIGHEST_SOUNDING_PITCH = hzToMidi(2000);

/** Where a note sung at `sung` sounds when it is asked to sound at `pitch`.
 *  This is the engine's `reachable_pitch` (`crates/vocal/src/plan/pitch.rs`):
 *  the move is held to `MAX_SHIFT_SEMITONES` either way, the result to 40 Hz
 *  to 2000 Hz, and a pitch that is not a number stays where it was sung. */
export function holdToShiftLimit(pitch: number, sung: number): number {
  if (!Number.isFinite(pitch)) return sung;
  const moved = sung + Math.max(-MAX_SHIFT_SEMITONES, Math.min(MAX_SHIFT_SEMITONES, pitch - sung));
  return Math.max(LOWEST_SOUNDING_PITCH, Math.min(HIGHEST_SOUNDING_PITCH, moved));
}
