//! Pure helpers for reading and rewriting the edits on a sample instrument.
//!
//! A sample track's instrument expression is a chain of pure transforms wrapping
//! a `file("PATH")`, in a fixed canonical order from the raw buffer outward:
//!
//!     gain(normalize(fade(pitch(stretch(reverse(trim(
//!       vocal(file("PATH"), ARGS), START, END)), FACTOR), SEMITONES), IN, OUT)), DB)
//!       -> adsr(...) -> ...
//!
//! Each wrapper is present only when it does something, so a clip with no edits
//! is a bare `file("…")`. The order matches the producer's mental model and the
//! runtime's `audio::edit` / `audio::warp` semantics:
//!
//!   0. `vocal`     pitch correction and voice shaping     (file time)
//!   1. `trim`      cut the phrase out of the take         (extent)
//!   2. `reverse`   play it backwards                      (extent)
//!   3. `stretch`   fit to tempo, preserve pitch (WSOLA)   (time)
//!   4. `pitch`     transpose, preserve length             (pitch)
//!   5. `fade`      equal-power edge fades, in OUTPUT secs  (level/edges)
//!   6. `normalize` peak to full scale                     (level)
//!   7. `gain`      fixed dB trim                           (level)
//!
//! `vocal` sits directly around `file(...)`, so its note edits and curves are
//! in the time of the file and moving the trim does not move them.
//!
//! These helpers let the UI nudge those values without the user touching the
//! expression text, and they round-trip their own output so repeated edits stay
//! clean rather than nesting forever.

import { effectDef, fitsParamCount } from "./effects";
import { defaultVocalEdit, formatVocalArgs, parseVocalArgs, type VocalEdit } from "./vocal";

/** All edits on a sample instrument. `null`/`0`/`false` mean "not applied". */
export interface SampleEdit {
  /** The WAV path inside `file("…")`, with backslashes/quotes still escaped. */
  path: string;
  /** The argument text of the `vocal(...)` wrapper after its source, such as
   *  `key: "A minor", tune: 0.8`. Absent or "" when there is no wrapper. */
  vocal?: string;
  /** Trim window in seconds, or `null` for the whole take. */
  trimStart: number | null;
  trimEnd: number | null;
  /** Play the clip backwards. */
  reverse: boolean;
  /** Time-stretch factor (1 = none; >1 longer/slower, <1 shorter/faster). */
  factor: number;
  /** The clip's own tempo and warp markers, when it follows the song's
   *  tempo. Written as `warp(…)` where `stretch` would go. */
  follow?: FollowEdit | null;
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
  /** The text between the last code of the head and its first `->`, as
   *  written, such as the effect rack's ` /* lovelace:sound-effects *\/ `.
   *  Absent when there is no tail. */
  arrowLead?: string;
}

/** A place in the audio pinned to a beat of the clip. */
export interface WarpMarker {
  /** Seconds from the start of the audio given to `warp`. */
  at: number;
  /** The beat of the clip, from 0 at its start. */
  beat: number;
}

/** The arguments of `warp(sample, tempo: …, markers: […], mode: "…")`. */
export interface FollowEdit {
  tempo: number;
  markers: WarpMarker[];
  /** Absent: the engine chooses from the audio. */
  mode?: "hits" | "smooth";
}

// ── Reading clip text ────────────────────────────────────────────────────────

const CODE = 0;
const STRING = 1;
const COMMENT = 2;

let scannedText = "";
let scannedKinds = new Uint8Array(0);

/** What every character of `text` is: code, part of a string, or part of a
 *  comment. It reads the text the way the language's lexer does
 *  (`src/lexer/mod.rs`): a string runs from `"` to the next `"` that a `\`
 *  does not escape, and a newline ends a string that is not closed. `//`
 *  starts a comment that runs to the end of the line. `/*` starts a block
 *  comment that ends at its matching `*\/`, and block comments nest. Every
 *  other reader of clip text in this file goes through this one. */
function charKinds(text: string): Uint8Array {
  if (text === scannedText) return scannedKinds;
  const kinds = new Uint8Array(text.length);
  let i = 0;
  while (i < text.length) {
    const c = text[i];
    if (c === '"') {
      kinds[i++] = STRING;
      while (i < text.length && text[i] !== '"' && text[i] !== "\n") {
        if (text[i] === "\\" && i + 1 < text.length) kinds[i++] = STRING;
        kinds[i++] = STRING;
      }
      if (text[i] === '"') kinds[i++] = STRING;
    } else if (c === "/" && text[i + 1] === "/") {
      while (i < text.length && text[i] !== "\n") kinds[i++] = COMMENT;
    } else if (c === "/" && text[i + 1] === "*") {
      let depth = 0;
      while (i < text.length) {
        if (text[i] === "*" && text[i + 1] === "/") {
          kinds[i++] = COMMENT;
          kinds[i++] = COMMENT;
          if (--depth === 0) break;
        } else if (text[i] === "/" && text[i + 1] === "*") {
          kinds[i++] = COMMENT;
          kinds[i++] = COMMENT;
          depth++;
        } else {
          kinds[i++] = COMMENT;
        }
      }
    } else {
      i++;
    }
  }
  scannedText = text;
  scannedKinds = kinds;
  return kinds;
}

/** `text` with every comment replaced by spaces, so every position stays. */
function blankComments(text: string): string {
  const kinds = charKinds(text);
  let out = "";
  for (let i = 0; i < text.length; i++) out += kinds[i] === COMMENT && text[i] !== "\n" ? " " : text[i];
  return out;
}

/** The code of `text` without comments or the space around it. */
const bareCode = (text: string) => blankComments(text).trim();

/** The index of the first character at or after `from` that is code and not
 *  white space, or -1. */
function nextCode(text: string, from: number): number {
  const kinds = charKinds(text);
  for (let i = from; i < text.length; i++) if (kinds[i] === CODE && !/\s/.test(text.charAt(i))) return i;
  return -1;
}

/** The index of the last character before `before` that is code and not
 *  white space, or -1. */
function previousCode(text: string, before: number): number {
  const kinds = charKinds(text);
  for (let i = before - 1; i >= 0; i--) if (kinds[i] === CODE && !/\s/.test(text.charAt(i))) return i;
  return -1;
}

// The lexer's rule for names (`is_ident_start` and `is_ident_continue` in
// `src/lexer/mod.rs`): a name starts with a letter of any script or `_`, and
// goes on with letters, digits of any script and `_`. Rust's `is_alphabetic`
// is the Unicode Alphabetic property and `is_alphanumeric` adds the numbers.
const IDENT_START = /[\p{Alphabetic}_]/u;
const IDENT_CONTINUE = /[\p{Alphabetic}\p{N}_]/u;

let namedText = "";
let namedRanges: { start: number; end: number; name: string }[] = [];

/** Every name in the code of `text`, read with the lexer's rule, as its start
 *  and end in UTF-16 units. A run of name characters that starts with a
 *  digit belongs to a number, so it is not a name. */
function namesIn(text: string): { start: number; end: number; name: string }[] {
  if (text === namedText) return namedRanges;
  const kinds = charKinds(text);
  const found: { start: number; end: number; name: string }[] = [];
  const charAt = (i: number) => String.fromCodePoint(text.codePointAt(i)!);
  const runEnd = (from: number) => {
    let j = from;
    while (j < text.length && kinds[j] === CODE && IDENT_CONTINUE.test(charAt(j))) j += charAt(j).length;
    return j;
  };
  for (let i = 0; i < text.length;) {
    const c = charAt(i);
    if (kinds[i] !== CODE) {
      i += c.length;
    } else if (IDENT_START.test(c)) {
      const end = runEnd(i);
      found.push({ start: i, end, name: text.slice(i, end) });
      i = end;
    } else if (IDENT_CONTINUE.test(c)) {
      i = runEnd(i);
    } else {
      i += c.length;
    }
  }
  namedText = text;
  namedRanges = found;
  return found;
}

/** True when the name starting at `start` follows a single `.`, as in
 *  `take.file(...)`, where it names a method, not a function. */
function isMember(text: string, start: number): boolean {
  const before = previousCode(text, start);
  return before >= 0 && text[before] === "." && text[before - 1] !== ".";
}

/** Index of the `)` that closes the `(` at `open`, or -1 when it is never
 *  closed. Strings and comments do not count. */
function closingParen(expr: string, open: number): number {
  const kinds = charKinds(expr);
  let depth = 0;
  for (let i = open; i < expr.length; i++) {
    if (kinds[i] !== CODE) continue;
    if (expr[i] === "(") depth++;
    else if (expr[i] === ")" && --depth === 0) return i;
  }
  return -1;
}

/** Where the head of `expr` ends: its first `->` outside brackets, strings and
 *  comments, or the end. */
function headEnd(expr: string): number {
  return arrowsOf(expr)[0] ?? expr.length;
}

/** Every `->` of `expr` outside brackets, strings and comments. */
function arrowsOf(expr: string): number[] {
  const kinds = charKinds(expr);
  const found: number[] = [];
  let depth = 0;
  for (let i = 0; i < expr.length; i++) {
    if (kinds[i] !== CODE) continue;
    const c = expr[i];
    if (c === "(" || c === "[" || c === "{") depth++;
    else if (c === ")" || c === "]" || c === "}") depth--;
    else if (depth === 0 && c === "-" && expr[i + 1] === ">" && kinds[i + 1] === CODE) found.push(i);
  }
  return found;
}

/** Split `expr` at its first `->`, returning `[head, tail]`. `tail` is ""
 *  when there is none. */
function splitChain(expr: string): [string, string] {
  const end = headEnd(expr);
  return end < expr.length ? [expr.slice(0, end).trim(), expr.slice(end + 2).trim()] : [expr.trim(), ""];
}

/** If `expr` is exactly `NAME(...)`, with nothing but space and comments
 *  around it, return `[name, innerArgsString]`; otherwise `null`. */
function asCall(expr: string): [string, string] | null {
  const start = nextCode(expr, 0);
  if (start < 0) return null;
  const found = namesIn(expr).find((range) => range.start === start);
  if (!found) return null;
  const name = found.name;
  const open = nextCode(expr, found.end);
  if (open < 0 || expr[open] !== "(") return null;
  const close = closingParen(expr, open);
  if (close < 0 || nextCode(expr, close + 1) >= 0) return null;
  return [name, expr.slice(open + 1, close)];
}

/** The top-level commas of an argument list, outside brackets of every kind,
 *  strings and comments. */
function topCommas(s: string): number[] {
  const kinds = charKinds(s);
  const found: number[] = [];
  let depth = 0;
  for (let i = 0; i < s.length; i++) {
    if (kinds[i] !== CODE) continue;
    const c = s[i];
    if (c === "(" || c === "[" || c === "{") depth++;
    else if (c === ")" || c === "]" || c === "}") depth--;
    else if (c === "," && depth === 0) found.push(i);
  }
  return found;
}

/** Split an argument list at its top-level commas. */
function splitTopArgs(s: string): string[] {
  const out: string[] = [];
  let start = 0;
  for (const comma of topCommas(s)) {
    out.push(s.slice(start, comma).trim());
    start = comma + 1;
  }
  out.push(s.slice(start).trim());
  return out;
}

/** The raw text after the first top-level comma of an argument list, or ""
 *  when there is only one argument. */
function textAfterFirstArg(s: string): string {
  const comma = topCommas(s)[0];
  return comma === undefined ? "" : s.slice(comma + 1).trim();
}

/** Every call of the function `name` in `expr` before `end`, in code only, as
 *  the index of its name, of its `(` and of its `)`. The name must be a whole
 *  name by the lexer's rule, so `éfile`, `my_file` and `file2` do not count,
 *  and a method such as `take.file(...)` does not either. */
function callsOf(expr: string, name: string, end: number): { at: number; open: number; close: number }[] {
  const found: { at: number; open: number; close: number }[] = [];
  for (const range of namesIn(expr)) {
    if (range.start >= end || range.name !== name || isMember(expr, range.start)) continue;
    const open = nextCode(expr, range.end);
    if (open < 0 || expr[open] !== "(") continue;
    const close = closingParen(expr, open);
    if (close < 0 || close >= end) continue;
    found.push({ at: range.start, open, close });
  }
  return found;
}

/** The path inside a `file("…")` call as written, with its escapes, or null
 *  when the argument is not one string. */
function writtenPath(expr: string, call: { open: number; close: number }): string | null {
  const argument = bareCode(expr.slice(call.open + 1, call.close));
  return /^"(?:[^"\\\n]|\\.)*"$/.test(argument) ? argument.slice(1, -1) : null;
}

/** The first `file("…")` with a written path before the `->` of `expr`. */
function firstFile(expr: string): { at: number; open: number; close: number; path: string } | null {
  for (const call of callsOf(expr, "file", headEnd(expr))) {
    const path = writtenPath(expr, call);
    if (path !== null) return { ...call, path };
  }
  return null;
}

/** True when `expr` is a sample instrument (its head wraps a `file("…")`). */
export function isSampleInstrument(expr: string): boolean {
  return firstFile(expr) !== null;
}

/** Format a number for emission: integers stay bare, floats keep up to 3
 *  decimals without trailing zeros (so `1.5`, not `1.500`). The number is held
 *  to ±1,000,000 first and NaN is written as 0, so the text never holds an
 *  exponent, NaN or Infinity that the language cannot read. */
function fmt(n: number): string {
  const held = Number.isNaN(n) ? 0 : Math.max(-1_000_000, Math.min(1_000_000, n));
  const rounded = Number(held.toFixed(3));
  return String(Object.is(rounded, -0) ? 0 : rounded);
}

const empty = (path: string, tail: string): SampleEdit => ({
  path,
  vocal: "",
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
  const file = firstFile(expr);
  if (!file) return null;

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
      case "warp": {
        const follow = parseFollowArgs(args.slice(1));
        if (!follow) {
          guard = 99;
          continue;
        }
        e.follow = follow;
        break;
      }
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
      case "vocal":
        // The editor writes `vocal` only directly around `file(...)`. Around
        // anything else its times would mean something else, so it is left
        // to the unknown-wrapper case below.
        if (asCall(args[0] ?? "")?.[0] === "file") {
          e.vocal = textAfterFirstArg(argStr);
          break;
        }
        guard = 99;
        continue;
      default:
        // Unknown wrapper (e.g. a hand-written transform we don't model): stop
        // peeling so we don't misread its arguments.
        guard = 99;
        continue;
    }
    head = args[0] ?? "";
  }

  e.path = file.path;
  const arrow = headEnd(expr);
  if (arrow < expr.length) e.arrowLead = expr.slice(previousCode(expr, arrow) + 1, arrow);
  return e;
}

/** Rebuild a canonical sample instrument expression from an edit. Identity
 *  wrappers are omitted, so an unedited clip yields a bare `file("…") -> tail`. */
export function buildSampleEdit(e: SampleEdit): string {
  let core = `file("${e.path}")`;
  if (e.vocal) core = `vocal(${core}, ${e.vocal})`;
  if (e.trimStart !== null && e.trimEnd !== null) {
    core = `trim(${core}, ${fmt(e.trimStart)}, ${fmt(e.trimEnd)})`;
  }
  if (e.reverse) core = `reverse(${core})`;
  if (e.follow) core = `warp(${core}, ${formatFollowArgs(e.follow)})`;
  else if (Math.abs(e.factor - 1) > 1e-9) core = `stretch(${core}, ${fmt(e.factor)})`;
  if (e.semitones !== 0) core = `pitch(${core}, ${fmt(e.semitones)})`;
  if (e.fadeIn > 0 || e.fadeOut > 0) {
    core = `fade(${core}, ${fmt(e.fadeIn)}, ${fmt(e.fadeOut)})`;
  }
  if (e.normalize) core = `normalize(${core})`;
  if (Math.abs(e.gainDb) > 1e-9) core = `gain(${core}, ${fmt(e.gainDb)})`;
  return e.tail ? `${core}${e.arrowLead ?? " "}-> ${e.tail}` : core;
}

/** The named arguments of `warp` after its sample, or null when one is not
 *  a plain tempo, a list of plain markers or a known mode. */
function parseFollowArgs(args: string[]): FollowEdit | null {
  const named = (text: string): [string, string] | null => {
    const colon = text.indexOf(":");
    return colon < 0 ? null : [bareCode(text.slice(0, colon)), bareCode(text.slice(colon + 1))];
  };
  let tempo: number | null = null;
  let markers: WarpMarker[] = [];
  let mode: FollowEdit["mode"];
  for (const arg of args) {
    const pair = named(arg);
    if (!pair) return null;
    const [name, value] = pair;
    if (name === "tempo" && PLAIN_NUMBER.test(value)) tempo = Number(value);
    else if (name === "mode" && (value === '"hits"' || value === '"smooth"')) mode = value.slice(1, -1) as FollowEdit["mode"];
    else if (name === "markers" && value.startsWith("[") && value.endsWith("]")) {
      const inside = value.slice(1, -1).trim();
      const entries = inside === "" ? [] : splitTopArgs(inside).filter((entry) => entry !== "");
      const read: WarpMarker[] = [];
      for (const entry of entries) {
        if (!entry.startsWith("{") || !entry.endsWith("}")) return null;
        const fields = new Map(splitTopArgs(entry.slice(1, -1)).map(named).filter((f): f is [string, string] => f !== null));
        const at = fields.get("at");
        const beat = fields.get("beat");
        if (fields.size !== 2 || !at || !beat || !PLAIN_NUMBER.test(at) || !PLAIN_NUMBER.test(beat)) return null;
        read.push({ at: Number(at), beat: Number(beat) });
      }
      markers = read;
    } else return null;
  }
  if (tempo === null || !(tempo > 0)) return null;
  return mode ? { tempo, markers, mode } : { tempo, markers };
}

/** The named arguments of `warp` after its sample. */
export function formatFollowArgs(f: FollowEdit): string {
  let text = `tempo: ${fmt(f.tempo)}`;
  if (f.markers.length > 0) text += `, markers: [${f.markers.map((m) => `{ at: ${fmt(m.at)}, beat: ${fmt(m.beat)} }`).join(", ")}]`;
  if (f.mode) text += `, mode: "${f.mode}"`;
  return text;
}

/** Make the clip follow the song's tempo with `warp`, or play as recorded
 *  with `null`. A stretch factor gives way to the clip's tempo. */
export function setSampleFollow(expr: string, follow: FollowEdit | null): string {
  return edit(expr, (e) => {
    e.follow = follow;
    if (follow) e.factor = 1;
  });
}

/** Clamp helpers matching the runtime's bounds. */
const clampSemis = (n: number) => Math.max(-24, Math.min(24, n));
const clampFactor = (n: number) => (Number.isNaN(n) ? 1 : Math.max(0.25, Math.min(4, n)));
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

// ── Vocal edit ───────────────────────────────────────────────────────────────

/** The WAV path of a sample expression with its escapes removed, ready to
 *  hand to the backend. `null` when `expr` is not a sample. */
export function samplePath(expr: string): string | null {
  const path = firstFile(expr)?.path;
  return path === undefined ? null : path.replace(/\\(.)/g, (_, c: string) => ({ n: "\n", r: "\r", t: "\t" })[c] ?? c);
}

/** The part of a sample expression the vocal editor owns: the innermost
 *  `file("…")`, or the `vocal(file("…"), …)` directly around it. */
interface VocalSource {
  start: number;
  end: number;
  /** The `file("…")` call exactly as written. */
  fileText: string;
  /** The text after the file in the `vocal(...)` call, or null without one. */
  vocalArgs: string | null;
}

/** Find the source of `expr` before its `->`, or the reason the editor cannot
 *  change it. */
function findVocalSource(expr: string): { source: VocalSource } | { reason: string } {
  const end = headEnd(expr);
  const [file, ...otherFiles] = callsOf(expr, "file", end);
  if (!file) return { reason: "This clip has no file, so there is no take to edit." };
  if (otherFiles.length > 0) return { reason: "This clip uses more than one file, so the editor cannot tell which take to change." };
  if (writtenPath(expr, file) === null) {
    return { reason: "The file in this clip has no written path, so the editor cannot open the take." };
  }
  const fileText = expr.slice(file.at, file.close + 1);
  let source: VocalSource = { start: file.at, end: file.close + 1, fileText, vocalArgs: null };
  for (const vocal of callsOf(expr, "vocal", end)) {
    const args = expr.slice(vocal.open + 1, vocal.close);
    if (bareCode(splitTopArgs(args)[0] ?? "") === fileText && bareCode(expr.slice(vocal.open + 1, file.at)) === "") {
      source = { start: vocal.at, end: vocal.close + 1, fileText, vocalArgs: textAfterFirstArg(args) };
    } else {
      return { reason: "The vocal edit in this clip is not directly around its file, so the editor leaves it alone." };
    }
  }
  return { source };
}

/** Why the vocal editor cannot change `expr`, as a sentence, or null when it
 *  can. */
export function vocalReadOnlyReason(expr: string): string | null {
  const found = findVocalSource(expr);
  if ("reason" in found) return found.reason;
  if (found.source.vocalArgs !== null && parseVocalArgs(found.source.vocalArgs) === null) {
    return "This vocal edit was written in source. Change it in the source editor.";
  }
  return null;
}

/** The vocal edit of a sample expression. A file with no `vocal(...)` has the
 *  default edit. Null when `vocalReadOnlyReason` gives a reason. */
export function readVocalEdit(expr: string): VocalEdit | null {
  const found = findVocalSource(expr);
  if ("reason" in found) return null;
  return found.source.vocalArgs === null ? defaultVocalEdit() : parseVocalArgs(found.source.vocalArgs);
}

/** Write `vocal` into a sample expression. Only the source changes: it
 *  becomes `vocal(file("…"), ARGS)`, or the bare `file("…")` for a neutral
 *  edit. Every character outside it stays as it was. An expression the editor
 *  cannot change comes back unchanged. */
export function writeVocalEdit(expr: string, vocal: VocalEdit): string {
  if (vocalReadOnlyReason(expr) !== null) return expr;
  const found = findVocalSource(expr);
  if ("reason" in found) return expr;
  const { start, end, fileText } = found.source;
  const args = formatVocalArgs(vocal);
  return expr.slice(0, start) + (args ? `vocal(${fileText}, ${args})` : fileText) + expr.slice(end);
}

/** How the time of a clip maps to the time of its file. */
export interface ClipTimeMap {
  /** The file time, in seconds, that plays `clipSeconds` into the clip. */
  toFile(clipSeconds: number): number;
  /** The clip time, in seconds, at which the file time `fileSeconds` plays. */
  toClip(fileSeconds: number): number;
  /** How long the clip plays, in seconds. */
  length: number;
}

const PLAIN_NUMBER = /^-?(?:\d+(?:\.\d*)?|\.\d+)$/;

/** The stretch factors the engine applies. It holds any other factor to the
 *  nearest of these (`MIN_FACTOR` and `MAX_FACTOR` in `src/audio/warp.rs`). */
const MIN_STRETCH_FACTOR = 0.25;
const MAX_STRETCH_FACTOR = 4;

/** The exact time mapping of a clip whose take lasts `takeSeconds`. It reads
 *  the wrappers around the source from the inside out: `trim` cuts a window,
 *  `reverse` plays the window backwards, `stretch` scales its time, and
 *  `pitch`, `fade`, `normalize`, `gain` and `vocal` leave time alone. A clip
 *  that follows the tempo plays its beats at `songBpm`, so its map needs it.
 *  Null when a wrapper or a time argument is not one it knows, or when the
 *  length of the take or the song's tempo is not known. It never guesses. */
export function clipTimeMap(expr: string, takeSeconds: number, songBpm?: number): ClipTimeMap | null {
  if (!(takeSeconds > 0) || !Number.isFinite(takeSeconds)) return null;
  const found = findVocalSource(expr);
  if ("reason" in found) return null;
  // Walk from the outside in, down to the source.
  const head = expr.slice(0, headEnd(expr)).trim();
  const wrappers: { name: string; args: string[] }[] = [];
  let inner = head;
  const sourceText = bareCode(expr.slice(found.source.start, found.source.end));
  while (bareCode(inner) !== sourceText) {
    const call = asCall(inner);
    if (!call) return null;
    const args = splitTopArgs(call[1]);
    wrappers.unshift({ name: call[0], args });
    inner = args[0] ?? "";
  }
  const numbers = (args: string[], count: number) =>
    args.length === count + 1 && args.slice(1).every((arg) => PLAIN_NUMBER.test(bareCode(arg))) ? args.slice(1).map((arg) => Number(bareCode(arg))) : null;
  // File time = offset + slope * clip time, for clip times from 0 to length.
  let offset = 0;
  let slope = 1;
  let length = takeSeconds;
  let follow: FollowEdit | null = null;
  for (const { name, args } of wrappers) {
    if (follow && (name === "trim" || name === "reverse" || name === "stretch" || name === "warp")) return null;
    if (name === "warp") {
      follow = parseFollowArgs(args.slice(1));
      if (!follow || !(songBpm && songBpm > 0)) return null;
      continue;
    }
    if (name === "trim") {
      const [from, to] = numbers(args, 2) ?? [];
      if (from === undefined || to === undefined || from < 0 || !(to > from)) return null;
      offset += slope * from;
      length = Math.min(to, length) - from;
      if (!(length > 0)) return null;
    } else if (name === "reverse") {
      if (args.length !== 1) return null;
      offset += slope * length;
      slope = -slope;
    } else if (name === "stretch") {
      const written = numbers(args, 1)?.[0];
      if (written === undefined) return null;
      // The engine holds a stretch factor to this range, whatever is written.
      const factor = Math.min(Math.max(written, MIN_STRETCH_FACTOR), MAX_STRETCH_FACTOR);
      slope /= factor;
      length *= factor;
    } else if (!((name === "pitch" || name === "gain") && args.length === 2 || name === "fade" && args.length === 3 || name === "normalize" && args.length === 1)) {
      return null;
    }
  }
  // The stages after `->` get the sample as their input.
  const arrows = arrowsOf(expr);
  for (const [index, arrow] of arrows.entries()) {
    const stage = bareCode(expr.slice(arrow + 2, arrows[index + 1] ?? expr.length));
    const effect = keepsTimeAfterArrow(stage);
    if (effect === null) return null;
    if (effect === "reverse") {
      offset += slope * length;
      slope = -slope;
    }
  }
  if (follow && songBpm) {
    // The audio given to `warp` runs from 0 to `length`. The clip plays
    // its beats at the song's tempo, from beat 0.
    const f = follow;
    const secondsPerBeat = 60 / songBpm;
    const toInner = (clipSeconds: number) => followSecondsAt(f, clipSeconds / secondsPerBeat);
    if (arrows.length > 0 && arrows.some((arrow, index) => bareCode(expr.slice(arrow + 2, arrows[index + 1] ?? expr.length)) === "reverse")) return null;
    return {
      toFile: (clipSeconds) => offset + slope * toInner(clipSeconds),
      toClip: (fileSeconds) => followBeatAt(f, (fileSeconds - offset) / slope) * secondsPerBeat,
      length: Math.max(0, followBeatAt(f, length)) * secondsPerBeat,
    };
  }
  return { toFile: (clipSeconds) => offset + slope * clipSeconds, toClip: (fileSeconds) => (fileSeconds - offset) / slope, length };
}

/** The beat of a following clip at `seconds` into the audio given to
 *  `warp`, read the way the engine reads it (`src/audio/follow.rs`):
 *  linear between markers, at the clip's tempo outside them. */
export function followBeatAt(f: FollowEdit, seconds: number): number {
  const rate = f.tempo / 60;
  const m = [...f.markers].sort((a, b) => a.at - b.at);
  const first = m[0];
  const last = m[m.length - 1];
  if (!first || !last) return seconds * rate;
  if (seconds <= first.at) return first.beat + (seconds - first.at) * rate;
  const after = m.findIndex((x) => x.at > seconds);
  const a = m[after - 1];
  const b = m[after];
  if (seconds >= last.at || !a || !b) return last.beat + (seconds - last.at) * rate;
  return a.beat + ((seconds - a.at) / (b.at - a.at)) * (b.beat - a.beat);
}

/** The second of the audio given to `warp` that plays on `beat`. */
export function followSecondsAt(f: FollowEdit, beat: number): number {
  const rate = f.tempo / 60;
  const m = [...f.markers].sort((a, b) => a.at - b.at);
  const first = m[0];
  const last = m[m.length - 1];
  if (!first || !last) return beat / rate;
  if (beat <= first.beat) return first.at + (beat - first.beat) / rate;
  const after = m.findIndex((x) => x.beat > beat);
  const a = m[after - 1];
  const b = m[after];
  if (beat >= last.beat || !a || !b) return last.at + (beat - last.beat) / rate;
  return a.at + ((beat - a.beat) / (b.beat - a.beat)) * (b.at - a.at);
}

/** What a stage after `->` does to the time of a sample, read the way the
 *  engine applies it (`OpCode::Arrow` in `src/vm/dispatch.rs`):
 *  - The bare name `reverse` is called with the sample and plays it backwards.
 *  - The bare name `normalize` is called with the sample and keeps its time.
 *  - An effect of the DAW, called with as many arguments as the effect rack
 *    writes for it, joins the clip's channel strip and keeps time.
 *  - `adsr` with 4 arguments and `ar` with 2 carry no signal, so the arrow
 *    passes the sample through.
 *  Null for anything else. That includes a bare `vocal`, which the engine
 *  calls with too few arguments, and `trim(a, b)` and `stretch(f)` after an
 *  arrow, which it does not accept either. */
function keepsTimeAfterArrow(stage: string): "keep" | "reverse" | null {
  if (stage === "reverse") return "reverse";
  if (stage === "normalize") return "keep";
  const call = asCall(stage);
  if (!call) return null;
  const [name, argText] = call;
  const count = bareCode(argText) === "" ? 0 : splitTopArgs(argText).length;
  if (name === "adsr" || name === "ar") return count === (name === "adsr" ? 4 : 2) ? "keep" : null;
  const def = effectDef(name);
  return def && fitsParamCount(def, count) ? "keep" : null;
}
