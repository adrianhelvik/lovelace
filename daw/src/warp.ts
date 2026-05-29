//! Pure helpers for reading and rewriting the edits on a sample instrument.
//!
//! A sample track's instrument expression is a chain of pure transforms wrapping
//! a `file("PATH")`, in a fixed canonical order from the raw buffer outward:
//!
//!     gain(normalize(fade(pitch(stretch(reverse(trim(
//!       file("PATH"), START, END)), FACTOR), SEMITONES), IN, OUT)), DB)
//!       -> adsr(...) -> ...
//!
//! Each wrapper is present only when it does something, so a clip with no edits
//! is a bare `file("…")`. The order matches the producer's mental model and the
//! runtime's `audio::edit` / `audio::warp` semantics:
//!
//!   1. `trim`      cut the phrase out of the take         (extent)
//!   2. `reverse`   play it backwards                      (extent)
//!   3. `stretch`   fit to tempo, preserve pitch (WSOLA)   (time)
//!   4. `pitch`     transpose, preserve length             (pitch)
//!   5. `fade`      equal-power edge fades, in OUTPUT secs  (level/edges)
//!   6. `normalize` peak to full scale                     (level)
//!   7. `gain`      fixed dB trim                           (level)
//!
//! These helpers let the UI nudge those values without the user touching the
//! expression text, and they round-trip their own output so repeated edits stay
//! clean rather than nesting forever.

const FILE_RE = /file\(\s*"((?:[^"\\]|\\.)*)"\s*\)/;

/** All edits on a sample instrument. `null`/`0`/`false` mean "not applied". */
export interface SampleEdit {
  /** The WAV path inside `file("…")`, with backslashes/quotes still escaped. */
  path: string;
  /** Trim window in seconds, or `null` for the whole take. */
  trimStart: number | null;
  trimEnd: number | null;
  /** Play the clip backwards. */
  reverse: boolean;
  /** Time-stretch factor (1 = none; >1 longer/slower, <1 shorter/faster). */
  factor: number;
  /** Transpose in semitones (0 = none). */
  semitones: number;
  /** Edge fades in seconds (0 = none). */
  fadeIn: number;
  fadeOut: number;
  /** Peak-normalize to full scale. */
  normalize: boolean;
  /** Fixed gain in dB (0 = none). */
  gainDb: number;
  /** Everything after the sample's `-> ` chain (e.g. `adsr(...) -> reverb(...)`),
   *  or "" when the instrument is a bare sample. */
  tail: string;
}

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

/** If `expr` is exactly `NAME(...)` — a single call spanning the whole string —
 *  return `[name, innerArgsString]`; otherwise `null`. */
function asCall(expr: string): [string, string] | null {
  const m = expr.match(/^\s*([a-zA-Z_]\w*)\s*\(/);
  if (!m) return null;
  const name = m[1];
  const open = expr.indexOf("(", m.index ?? 0);
  let depth = 0;
  let inStr = false;
  for (let i = open; i < expr.length; i++) {
    const c = expr[i];
    if (inStr) {
      if (c === "\\") i++;
      else if (c === '"') inStr = false;
      continue;
    }
    if (c === '"') inStr = true;
    else if (c === "(") depth++;
    else if (c === ")") {
      depth--;
      if (depth === 0) {
        // The call must span the whole expression (only whitespace may follow).
        return expr.slice(i + 1).trim() === "" ? [name, expr.slice(open + 1, i)] : null;
      }
    }
  }
  return null;
}

/** Split an argument list at top-level commas (ignoring nested parens/strings). */
function splitTopArgs(s: string): string[] {
  const out: string[] = [];
  let depth = 0;
  let inStr = false;
  let start = 0;
  for (let i = 0; i < s.length; i++) {
    const c = s[i];
    if (inStr) {
      if (c === "\\") i++;
      else if (c === '"') inStr = false;
      continue;
    }
    if (c === '"') inStr = true;
    else if (c === "(") depth++;
    else if (c === ")") depth--;
    else if (c === "," && depth === 0) {
      out.push(s.slice(start, i).trim());
      start = i + 1;
    }
  }
  out.push(s.slice(start).trim());
  return out;
}

/** True when `expr` is a sample instrument (its head wraps a `file("…")`). */
export function isSampleInstrument(expr: string): boolean {
  return FILE_RE.test(splitChain(expr)[0]);
}

/** Format a number for emission: integers stay bare, floats keep up to 3
 *  decimals without trailing zeros (so `1.5`, not `1.500`). */
function fmt(n: number): string {
  return Number.isInteger(n) ? String(n) : String(Number(n.toFixed(3)));
}

const empty = (path: string, tail: string): SampleEdit => ({
  path,
  trimStart: null,
  trimEnd: null,
  reverse: false,
  factor: 1,
  semitones: 0,
  fadeIn: 0,
  fadeOut: 0,
  normalize: false,
  gainDb: 0,
  tail,
});

/** Parse the full edit chain out of a sample instrument expression. Returns
 *  `null` when `expr` is not a sample instrument. Peels known wrappers from the
 *  outside in, so it tolerates hand-edits and any wrapper ordering. */
export function parseSampleEdit(expr: string): SampleEdit | null {
  const [head0, tail] = splitChain(expr);
  if (!FILE_RE.test(head0)) return null;

  const e = empty("", tail);
  let head = head0;
  for (let guard = 0; guard < 32; guard++) {
    const call = asCall(head);
    if (!call) break;
    const [name, argStr] = call;
    if (name === "file") break;
    const args = splitTopArgs(argStr);
    switch (name) {
      case "trim":
        e.trimStart = Number(args[1]);
        e.trimEnd = Number(args[2]);
        break;
      case "reverse":
        e.reverse = true;
        break;
      case "stretch":
        e.factor = Number(args[1]);
        break;
      case "pitch":
        e.semitones = Number(args[1]);
        break;
      case "fade":
        e.fadeIn = Number(args[1]);
        e.fadeOut = Number(args[2]);
        break;
      case "normalize":
        e.normalize = true;
        break;
      case "gain":
        e.gainDb = Number(args[1]);
        break;
      default:
        // Unknown wrapper (e.g. a hand-written transform we don't model): stop
        // peeling so we don't misread its arguments.
        guard = 99;
        continue;
    }
    head = args[0];
  }

  const fm = head0.match(FILE_RE);
  if (!fm) return null;
  e.path = fm[1];
  return e;
}

/** Rebuild a canonical sample instrument expression from an edit. Identity
 *  wrappers are omitted, so an unedited clip yields a bare `file("…") -> tail`. */
export function buildSampleEdit(e: SampleEdit): string {
  let core = `file("${e.path}")`;
  if (e.trimStart !== null && e.trimEnd !== null) {
    core = `trim(${core}, ${fmt(e.trimStart)}, ${fmt(e.trimEnd)})`;
  }
  if (e.reverse) core = `reverse(${core})`;
  if (Math.abs(e.factor - 1) > 1e-9) core = `stretch(${core}, ${fmt(e.factor)})`;
  if (e.semitones !== 0) core = `pitch(${core}, ${fmt(e.semitones)})`;
  if (e.fadeIn > 0 || e.fadeOut > 0) {
    core = `fade(${core}, ${fmt(e.fadeIn)}, ${fmt(e.fadeOut)})`;
  }
  if (e.normalize) core = `normalize(${core})`;
  if (Math.abs(e.gainDb) > 1e-9) core = `gain(${core}, ${fmt(e.gainDb)})`;
  return e.tail ? `${core} -> ${e.tail}` : core;
}

/** Clamp helpers matching the runtime's bounds. */
const clampSemis = (n: number) => Math.max(-24, Math.min(24, n));
const clampFactor = (n: number) => Math.max(0.25, Math.min(4, n));
const clampGain = (n: number) => Math.max(-120, Math.min(40, n));
const nonneg = (n: number) => Math.max(0, n);

/** Apply `mutate` to the parsed edit of `expr` and re-emit; a no-op (returns
 *  `expr` unchanged) when `expr` is not a sample instrument. This is how every
 *  edit helper preserves the *other* wrappers instead of dropping them. */
function edit(expr: string, mutate: (e: SampleEdit) => void): string {
  const e = parseSampleEdit(expr);
  if (!e) return expr;
  mutate(e);
  return buildSampleEdit(e);
}

// ── Warp (transpose / stretch) — preserved API, now edit-chain-safe ──────────

export function nudgeSampleTranspose(expr: string, deltaSemitones: number): string {
  return edit(expr, (e) => (e.semitones = clampSemis(e.semitones + deltaSemitones)));
}

export function resetSampleTranspose(expr: string): string {
  return edit(expr, (e) => (e.semitones = 0));
}

export function setSampleStretch(expr: string, factor: number): string {
  return edit(expr, (e) => (e.factor = clampFactor(factor)));
}

// ── Clip editing (trim / fade / normalize / gain / reverse) ──────────────────

/** Set the trim window in seconds. Pass `null, null` to clear it. */
export function setSampleTrim(expr: string, start: number | null, end: number | null): string {
  return edit(expr, (e) => {
    if (start === null || end === null) {
      e.trimStart = null;
      e.trimEnd = null;
    } else {
      const lo = nonneg(Math.min(start, end));
      const hi = nonneg(Math.max(start, end));
      e.trimStart = lo;
      e.trimEnd = hi;
    }
  });
}

export function toggleSampleReverse(expr: string): string {
  return edit(expr, (e) => (e.reverse = !e.reverse));
}

/** Set both edge fades (seconds). */
export function setSampleFade(expr: string, fadeIn: number, fadeOut: number): string {
  return edit(expr, (e) => {
    e.fadeIn = nonneg(fadeIn);
    e.fadeOut = nonneg(fadeOut);
  });
}

export function toggleSampleNormalize(expr: string): string {
  return edit(expr, (e) => (e.normalize = !e.normalize));
}

/** Add `deltaDb` to the clip's gain (clamped). */
export function nudgeSampleGain(expr: string, deltaDb: number): string {
  return edit(expr, (e) => (e.gainDb = clampGain(e.gainDb + deltaDb)));
}

export function resetSampleGain(expr: string): string {
  return edit(expr, (e) => (e.gainDb = 0));
}

// ── Backward-compatible warp view (kept for callers that only need warp) ─────

export interface SampleWarp {
  path: string;
  semitones: number;
  factor: number;
  tail: string;
}

/** A warp-only view of the edit chain. Returns `null` for non-samples. */
export function parseSampleWarp(expr: string): SampleWarp | null {
  const e = parseSampleEdit(expr);
  if (!e) return null;
  return { path: e.path, semitones: e.semitones, factor: e.factor, tail: e.tail };
}

/** Build from a warp view. Note: this only knows warp fields, so prefer the
 *  edit helpers above when other wrappers may be present. */
export function buildSampleInstrument(w: SampleWarp): string {
  return buildSampleEdit({ ...empty(w.path, w.tail), semitones: w.semitones, factor: w.factor });
}
