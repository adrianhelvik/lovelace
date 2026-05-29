//! Pure helpers for reading and rewriting the warp on a sample instrument.
//!
//! A sample track's instrument expression has the canonical shape
//!
//!     pitch(stretch(file("PATH"), FACTOR), SEMITONES) -> adsr(...) -> ...
//!
//! where the `pitch(...)` and `stretch(...)` wrappers are present only when
//! they do something (semitones ≠ 0, factor ≠ 1). `pitch` transposes the clip
//! without changing its length; `stretch` changes its length without changing
//! pitch (WSOLA, in the runtime). These helpers let the UI nudge those two
//! numbers without the user touching the expression text, and they round-trip
//! their own output so repeated edits stay clean rather than nesting forever.

export interface SampleWarp {
  /** The WAV path inside `file("…")`, with backslashes/quotes still escaped. */
  path: string;
  /** Transpose in semitones (0 = none). */
  semitones: number;
  /** Time-stretch factor (1 = none; >1 longer/slower, <1 shorter/faster). */
  factor: number;
  /** Everything after the sample's `-> ` chain (e.g. `adsr(...) -> reverb(...)`),
   *  or "" when the instrument is a bare sample. */
  tail: string;
}

const FILE_RE = /file\(\s*"((?:[^"\\]|\\.)*)"\s*\)/;

/** Split `expr` at its first top-level ` -> ` (one outside any parentheses or
 *  string), returning `[head, tail]`. `tail` is "" when there is none. */
function splitChain(expr: string): [string, string] {
  let depth = 0;
  let inStr = false;
  for (let i = 0; i < expr.length; i++) {
    const c = expr[i];
    if (inStr) {
      if (c === "\\") i++; // skip escaped char
      else if (c === '"') inStr = false;
      continue;
    }
    if (c === '"') inStr = true;
    else if (c === "(") depth++;
    else if (c === ")") depth--;
    else if (depth === 0 && c === "-" && expr[i + 1] === ">") {
      return [expr.slice(0, i).trim(), expr.slice(i + 2).trim()];
    }
  }
  return [expr.trim(), ""];
}

/** True when `expr` is a sample instrument (its head is a `file("…")`). */
export function isSampleInstrument(expr: string): boolean {
  return FILE_RE.test(splitChain(expr)[0]);
}

/** Format a number for emission: integers stay bare, floats keep up to 3
 *  decimals without trailing zeros (so `1.5`, not `1.500`). */
function fmt(n: number): string {
  return Number.isInteger(n) ? String(n) : String(Number(n.toFixed(3)));
}

/** Parse the warp out of a sample instrument expression. Returns `null` when
 *  `expr` is not a sample instrument. Tolerant of hand-edits: it reads the
 *  outermost `pitch(... , S)` and the `stretch(file(...), F)` it wraps. */
export function parseSampleWarp(expr: string): SampleWarp | null {
  const [head, tail] = splitChain(expr);
  const fileMatch = head.match(FILE_RE);
  if (!fileMatch) return null;
  const path = fileMatch[1];

  // Outermost pitch wrapper: the last `, N)` of the head closes pitch().
  let semitones = 0;
  const pitchMatch = head.match(/^\s*pitch\([\s\S]*,\s*(-?\d+(?:\.\d+)?)\s*\)\s*$/);
  if (pitchMatch) semitones = Number(pitchMatch[1]);

  // Stretch wraps file() directly: `stretch(file("…"), F)`.
  let factor = 1;
  const stretchMatch = head.match(
    /stretch\(\s*file\(\s*"(?:[^"\\]|\\.)*"\s*\)\s*,\s*(-?\d+(?:\.\d+)?)\s*\)/,
  );
  if (stretchMatch) factor = Number(stretchMatch[1]);

  return { path, semitones, factor, tail };
}

/** Rebuild a canonical sample instrument expression from a warp. Identity
 *  wrappers are omitted, so `{semitones:0, factor:1}` yields a bare
 *  `file("…") -> tail`. */
export function buildSampleInstrument(w: SampleWarp): string {
  let core = `file("${w.path}")`;
  // stretch is innermost (operates on the raw buffer); pitch wraps it.
  if (Math.abs(w.factor - 1) > 1e-9) core = `stretch(${core}, ${fmt(w.factor)})`;
  if (w.semitones !== 0) core = `pitch(${core}, ${fmt(w.semitones)})`;
  return w.tail ? `${core} -> ${w.tail}` : core;
}

/** Clamp helpers matching the runtime's warp bounds (±24 st, 0.25×–4×). */
const clampSemis = (n: number) => Math.max(-24, Math.min(24, n));
const clampFactor = (n: number) => Math.max(0.25, Math.min(4, n));

/** Return `expr` with `deltaSemitones` added to its transpose (clamped).
 *  No-op (returns `expr` unchanged) when `expr` is not a sample instrument. */
export function nudgeSampleTranspose(expr: string, deltaSemitones: number): string {
  const w = parseSampleWarp(expr);
  if (!w) return expr;
  return buildSampleInstrument({ ...w, semitones: clampSemis(w.semitones + deltaSemitones) });
}

/** Return `expr` with its transpose reset to 0. */
export function resetSampleTranspose(expr: string): string {
  const w = parseSampleWarp(expr);
  if (!w) return expr;
  return buildSampleInstrument({ ...w, semitones: 0 });
}

/** Return `expr` with its stretch factor set to `factor` (clamped). */
export function setSampleStretch(expr: string, factor: number): string {
  const w = parseSampleWarp(expr);
  if (!w) return expr;
  return buildSampleInstrument({ ...w, factor: clampFactor(factor) });
}
