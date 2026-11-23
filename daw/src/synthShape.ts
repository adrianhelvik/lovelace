// Live "shape of the sound" for the instrument panel.
//
// Sculpting a sound you can't see is the thing that makes Lovelace feel like a
// compiler and not an instrument. This module reads an instrument/synth
// expression and turns the two timbral shapes a producer actually pictures —
// the amplitude *envelope* and the filter's *frequency response* — into SVG
// paths. The params come from the same `name(arg, …)` / `a -> b -> c` source
// text the knobs edit, so the curves redraw the instant a knob moves.
//
// It is deliberately read-only and total: anything it can't parse (a modulated
// arg like `cutoff`, an oscillator it doesn't model) just yields `null` and the
// caller draws nothing, never a wrong picture.

import { single } from "./lists";
import { readSoundExpressionEffects, writeSoundExpressionEffects } from "./soundExpressionEffects";

// ── expression parsing ────────────────────────────────────────────────────

/** Split a comma list, respecting nested ()/[]/{} (so `lpf(1000, 0.5)` passed
 *  as an argument isn't split mid-way). Mirrors `plugins.ts`. */
function splitTopLevel(inner: string): string[] {
  const out: string[] = [];
  let depth = 0;
  let start = 0;
  for (let i = 0; i < inner.length; i++) {
    const c = inner[i];
    if (c === "(" || c === "[" || c === "{") depth++;
    else if (c === ")" || c === "]" || c === "}") depth--;
    else if (c === "," && depth === 0) {
      out.push(inner.slice(start, i));
      start = i + 1;
    }
  }
  out.push(inner.slice(start));
  return out.map((s) => s.trim()).filter((s) => s !== "");
}

export interface Call {
  fn: string;
  /** Arguments in source order; `key` set for `name: value` form. */
  args: { key?: string; raw: string }[];
}

/** Parse the leading `name( … )` of `expr`, balancing parens. Returns the call
 *  and the index just past its closing `)` (where a `-> …` chain continues). */
function parseLeadingCall(expr: string): { call: Call; end: number } | null {
  const m = expr.match(/^\s*([A-Za-z_][A-Za-z0-9_]*)\s*\(/);
  if (!m) return null;
  const open = m[0].length - 1;
  let depth = 0;
  let end = -1;
  for (let i = open; i < expr.length; i++) {
    if (expr[i] === "(") depth++;
    else if (expr[i] === ")" && --depth === 0) {
      end = i;
      break;
    }
  }
  if (end < 0) return null;
  const args = splitTopLevel(expr.slice(open + 1, end)).map((a) => {
    const km = a.match(/^([A-Za-z_][A-Za-z0-9_]*)\s*:\s*([\s\S]+)$/);
    return km ? { key: km[1]!, raw: km[2]!.trim() } : { raw: a };
  });
  return { call: { fn: m[1]!, args }, end };
}

/** Every call in a `a -> b -> c` chain, in order. A leading non-call stage
 *  (e.g. a bare `osc` node reference) is skipped; parsing resumes after the
 *  next `->`. */
export function parseChain(expr: string): Call[] {
  const calls: Call[] = [];
  let rest = expr.trim();
  let guard = 0;
  while (rest && guard++ < 64) {
    const parsed = parseLeadingCall(rest);
    if (parsed) {
      calls.push(parsed.call);
      rest = rest.slice(parsed.end + 1).trim();
    } else {
      // Not a call (a bare identifier stage); advance to the next arrow.
      const arrow = rest.indexOf("->");
      if (arrow < 0) break;
      rest = rest.slice(arrow + 2).trim();
      continue;
    }
    if (rest.startsWith("->")) rest = rest.slice(2).trim();
    else if (rest) break; // trailing junk after a call that isn't a chain
  }
  return calls;
}

/** A numeric literal with an optional unit (`2000hz`, `1.5khz`, `250ms`, `0.2s`,
 *  `-3db`, or bare `0.18`) → its value in a canonical unit (Hz for frequency,
 *  seconds for time, dB as-is). Returns null for identifiers (`@pitch`,
 *  `cutoff`), strings, or anything non-numeric — i.e. a modulated/referenced
 *  arg we must not pretend to know. */
export function parseScalar(raw: string | undefined): number | null {
  if (raw == null) return null;
  const m = raw.trim().match(/^(-?\d+(?:\.\d+)?)\s*(hz|khz|ms|s|db)?$/i);
  if (!m) return null;
  const n = Number(m[1]);
  if (!Number.isFinite(n)) return null;
  switch ((m[2] ?? "").toLowerCase()) {
    case "khz":
      return n * 1000;
    case "ms":
      return n / 1000;
    default:
      return n; // hz, s, db, or bare → value as written
  }
}

/** Resolve a call argument by name (preferred) or positional index, parsed to a
 *  canonical scalar. Named args win over positional, matching the runtime. */
function arg(call: Call, key: string, index: number): number | null {
  const named = call.args.find((a) => a.key === key);
  if (named) return parseScalar(named.raw);
  const positional = call.args.filter((a) => a.key == null);
  return parseScalar(positional[index]?.raw);
}

// ── oscillator ───────────────────────────────────────────────────────────

/** Lovelace oscillator name → the nearest Web-Audio `OscillatorType`, for the
 *  browser-side note preview. Detuned/physical sources (supersaw, pluck,
 *  glottal) have no native equivalent, so they fall back to their closest
 *  single-oscillator timbre rather than going silent. */
const OSC_TYPE: Record<string, OscillatorType> = {
  sine: "sine",
  saw: "sawtooth",
  supersaw: "sawtooth",
  square: "square",
  triangle: "triangle",
};

/** The first oscillator in the chain mapped to a Web-Audio type, or `sawtooth`
 *  if none is recognised (a neutral, present default for the preview). An
 *  `fm(carrier, …)` chain reads the carrier's wave — the browser preview
 *  can't modulate, but voicing the carrier is far closer than a raw saw. */
export function extractOscType(expr: string): OscillatorType {
  for (const call of parseChain(expr)) {
    const t = OSC_TYPE[call.fn];
    if (t) return t;
    if (call.fn === "fm") {
      const carrier = /^\s*([A-Za-z_][A-Za-z0-9_]*)\s*\(/.exec(call.args[0]?.raw ?? "");
      return (carrier && OSC_TYPE[carrier[1]!]) || "sine";
    }
  }
  return "sawtooth";
}

/** The four basic, arg-compatible oscillators the waveform picker swaps between
 *  — each takes the same `(freq)` first argument, so a swap preserves the rest
 *  of the call (and the chain). */
export type BasicWave = "sine" | "saw" | "square" | "triangle";
export const BASIC_WAVES: readonly BasicWave[] = ["sine", "saw", "square", "triangle"];

/** The source name of the first oscillator call in the chain when it's one of
 *  the four basic waves, else null (supersaw/pluck/etc. have other arities and
 *  aren't freely swappable). */
export function firstOscFn(expr: string): BasicWave | null {
  for (const call of parseChain(expr)) {
    if ((BASIC_WAVES as readonly string[]).includes(call.fn)) return call.fn as BasicWave;
    if (call.fn in OSC_TYPE) return null; // a non-basic oscillator leads — don't offer a swap
  }
  return null;
}

/** Swap the leading basic oscillator's function name to `to`, preserving its
 *  arguments and the rest of the expression. No-op if the leading oscillator
 *  isn't a basic, swappable one. */
export function withOscType(expr: string, to: BasicWave): string {
  const from = firstOscFn(expr);
  if (!from) return expr;
  return expr.replace(new RegExp(`\\b${from}\\s*\\(`), `${to}(`);
}

/** The three synthesis modes the visual editor can switch between.
 * Other synthesis expressions remain available through the source editor. */
export type OscillatorMode = "basic" | "morph" | "fm";

const WAVE_MORPH_POSITION: Record<BasicWave, number> = {
  sine: 0,
  triangle: 1 / 3,
  saw: 2 / 3,
  square: 1,
};

function nearestMorphWave(position: number): BasicWave {
  const frame = nearestMorphFrame(position);
  return frame === "tri" ? "triangle" : frame;
}

export interface FmShape {
  carrier: BasicWave;
  frequency: string;
  ratio: number;
  depth: number;
}

/** Inspect only the leading source call. A nested oscillator or a call inside
 * the managed effects rack must never become an edit target. */
function editableSource(expr: string) {
  const source = readSoundExpressionEffects(expr).sourceExpression;
  const parsed = parseLeadingCall(source);
  if (!parsed || (source.slice(parsed.end + 1).trim() && !source.slice(parsed.end + 1).trim().startsWith("->"))) return null;
  const loc = locateCall(expr, parsed.call.fn);
  return loc && loc.nameStart === expr.search(/\S/) ? { call: parsed.call, loc } : null;
}

/** Read FM expressions built by the visual editor (and matching preset forms).
 * Unrecognised modulators are left alone instead of being simplified. */
export function extractFmShape(expr: string): FmShape | null {
  const source = editableSource(expr);
  if (!source || source.call.fn !== "fm") return null;
  const [carrierArg, modulatorArg, depthArg, ...extraArgs] = source.call.args;
  if (!carrierArg || !modulatorArg || !depthArg || extraArgs.length > 0 || source.call.args.some((a) => a.key)) return null;
  const carrier = parseLeadingCall(carrierArg.raw);
  const modulator = parseLeadingCall(modulatorArg.raw);
  if (!carrier || !modulator || carrier.end !== carrierArg.raw.length - 1 || modulator.end !== modulatorArg.raw.length - 1) return null;
  const frequencyArg = single(carrier.call.args);
  const modulatorPitchArg = single(modulator.call.args);
  if (!(BASIC_WAVES as readonly string[]).includes(carrier.call.fn) || !frequencyArg || modulator.call.fn !== "sine" || !modulatorPitchArg) return null;
  const frequency = frequencyArg.raw;
  if (frequencyArg.key || modulatorPitchArg.key) return null;
  const mod = modulatorPitchArg.raw.match(/^@pitch(?:\s*\*\s*(\d+(?:\.\d+)?))?$/);
  const depth = parseScalar(depthArg.raw);
  if (!mod || depth == null || depth < 0) return null;
  const ratio = Number(mod[1] ?? 1);
  if (ratio <= 0) return null;
  return { carrier: carrier.call.fn as BasicWave, frequency, ratio, depth };
}

/** Switch a simple source among basic, built-in wavetable, and FM synthesis.
 * Replaces only the leading call, retaining filters, envelope, and rack. */
export function withOscillatorMode(expr: string, mode: OscillatorMode): string {
  const source = editableSource(expr);
  const currentMode = oscillatorMode(expr);
  if (!source || !currentMode) return expr;
  const { call, loc } = source;
  const fm = extractFmShape(expr);
  const basic = currentMode === "basic";
  const morph = currentMode === "morph";
  const frequency = fm?.frequency ?? call.args[0]?.raw ?? "@pitch";
  if (mode === "morph" && morph) return expr;
  if (mode === "fm" && fm) return expr;
  if (mode === "basic" && basic) return expr;
  const carrier = fm?.carrier ?? (basic ? call.fn as BasicWave : nearestMorphWave(extractMorph(expr)?.morph ?? 0));
  const position = morph ? extractMorph(expr)?.morph ?? 0 : WAVE_MORPH_POSITION[carrier];
  let replacement: string;
  if (mode === "basic") replacement = `${carrier}(${frequency})`;
  else if (mode === "morph") replacement = `wavetable(${frequency}, ${fmt(Math.round(position * 1000) / 1000)})`;
  else replacement = `fm(${carrier}(${frequency}), sine(@pitch * 2), 120)`;
  return expr.slice(0, loc.nameStart) + replacement + expr.slice(loc.close + 1);
}

/** Edit the supported FM controls without changing the rest of the sound. */
export function withFmShape(expr: string, change: Partial<Pick<FmShape, "carrier" | "ratio" | "depth">>): string {
  const fm = extractFmShape(expr);
  const source = editableSource(expr);
  if (!fm || !source) return expr;
  const carrier = change.carrier ?? fm.carrier;
  const ratio = change.ratio == null ? fm.ratio : Math.round(clamp(change.ratio, Math.min(0.25, fm.ratio), Math.max(16, Math.ceil(fm.ratio))) * 100) / 100;
  const depth = change.depth == null ? fm.depth : Math.round(clamp(change.depth, 0, Math.max(2000, Math.ceil(fm.depth / 500) * 500)));
  const mod = ratio === 1 ? "@pitch" : `@pitch * ${fmt(ratio)}`;
  const replacement = `fm(${carrier}(${fm.frequency}), sine(${mod}), ${fmt(depth)})`;
  return expr.slice(0, source.loc.nameStart) + replacement + expr.slice(source.loc.close + 1);
}

export function oscillatorMode(expr: string): OscillatorMode | null {
  const source = editableSource(expr);
  if (!source) return null;
  if ((BASIC_WAVES as readonly string[]).includes(source.call.fn)) return "basic";
  if (source.call.fn === "wavetable") {
    const morphArg = source.call.args.find((a) => a.key === "morph")?.raw
      ?? source.call.args.filter((a) => a.key == null)[1]?.raw;
    return morphArg == null || parseScalar(morphArg) != null ? "morph" : null;
  }
  if (extractFmShape(expr)) return "fm";
  return null;
}

/** A shared, at-a-glance wave choice for the phrase toolbar and shape panel.
 * Morph reports its nearest built-in frame; FM reports its carrier. */
export function activeBasicWave(expr: string): BasicWave | null {
  switch (oscillatorMode(expr)) {
    case "basic": return editableSource(expr)?.call.fn as BasicWave;
    case "morph": return nearestMorphWave(extractMorph(expr)?.morph ?? 0);
    case "fm": return extractFmShape(expr)?.carrier ?? null;
    default: return null;
  }
}

/** Apply a toolbar wave choice in the current synthesis mode. */
export function withBasicWaveChoice(expr: string, wave: BasicWave): string {
  switch (oscillatorMode(expr)) {
    case "basic": return withOscType(expr, wave);
    case "morph": return withMorph(expr, WAVE_MORPH_POSITION[wave]);
    case "fm": return withFmShape(expr, { carrier: wave });
    default: return expr;
  }
}

/** One cycle of a waveform as an SVG path inside a `w`×`h` box (y down). Used
 *  for the oscillator picker's at-a-glance shape. */
export function waveformPath(type: BasicWave, w: number, h: number, pad = 2): string {
  const top = pad;
  const bottom = h - pad;
  const mid = (top + bottom) / 2;
  const amp = (bottom - top) / 2;
  const left = pad;
  const span = w - 2 * pad;
  const yOf = (v: number) => mid - v * amp; // v in [-1, 1]
  if (type === "square") {
    const x = (t: number) => round(left + t * span);
    return `M ${x(0)} ${round(yOf(1))} L ${x(0.5)} ${round(yOf(1))} L ${x(0.5)} ${round(yOf(-1))} L ${x(1)} ${round(yOf(-1))}`;
  }
  if (type === "saw") {
    return `M ${round(left)} ${round(yOf(-1))} L ${round(left + span)} ${round(yOf(1))} L ${round(left + span)} ${round(yOf(-1))}`;
  }
  if (type === "triangle") {
    const x = (t: number) => round(left + t * span);
    return `M ${x(0)} ${round(yOf(0))} L ${x(0.25)} ${round(yOf(1))} L ${x(0.75)} ${round(yOf(-1))} L ${x(1)} ${round(yOf(0))}`;
  }
  // sine
  const n = 32;
  const pts: string[] = [];
  for (let i = 0; i <= n; i++) {
    const t = i / n;
    pts.push(`${round(left + t * span)} ${round(yOf(Math.sin(t * 2 * Math.PI)))}`);
  }
  return `M ${pts.join(" L ")}`;
}

// ── wavetable morph ──────────────────────────────────────────────────────

/** The morph-capable oscillators. `wavetable(freq, morph)` has a static morph
 *  position; `wavetable_mod(freq, mod, depth, base)` sweeps it with a signal;
 *  `morph_env(freq, env_depth, base)` and `morph_vel(freq, vel_depth, base)`
 *  sweep it from the note's amp envelope / velocity (sprint 570). */
const MORPH_OSC: ReadonlySet<string> = new Set([
  "wavetable",
  "wavetable_mod",
  "wavetable_file",
  "morph_env",
  "morph_vel",
]);

/** Where the *base* morph position lives in each morph oscillator's arg list.
 *  `wavetable_file(path, freq, morph)` puts the path first, so its morph is the
 *  3rd positional arg. */
const MORPH_BASE_ARG: Record<string, { key: string; index: number }> = {
  wavetable: { key: "morph", index: 1 },
  wavetable_mod: { key: "base", index: 3 },
  wavetable_file: { key: "morph", index: 2 },
  morph_env: { key: "base", index: 2 },
  morph_vel: { key: "base", index: 2 },
};

export interface Morph {
  /** Source call name (`wavetable`, `wavetable_mod`, `morph_env`, `morph_vel`). */
  srcFn: string;
  /** Static morph position 0..1 — the *base* a modulator/envelope/velocity moves
   *  around for the swept variants. */
  morph: number;
  /** True when the morph is swept per-note (`wavetable_mod` by a signal,
   *  `morph_env` by the amp envelope, `morph_vel` by velocity): the shown
   *  position is just the base/centre. */
  modulated: boolean;
  /** For `morph_env` / `morph_vel`: how far (in morph units) the envelope /
   *  velocity displaces the position at full scale. Null for the static and
   *  signal-swept variants. */
  depth: number | null;
  /** True for `wavetable_file(path, freq, morph)`: the bank is a custom WAV of
   *  single-cycle frames rather than the built-in sine→…→square bank. */
  isFile: boolean;
  /** The wavetable file's source path token (the raw string literal as written,
   *  quotes included), for `wavetable_file`; null otherwise. */
  path: string | null;
}

/** The four frames the morph bank scans through, in order — the same bank the
 *  engine builds additively (`WavetableMorph::default_bank`). */
export const MORPH_FRAMES = ["sine", "tri", "saw", "square"] as const;

/** The frame nearest to a morph position. Clamping keeps the index in range. */
function nearestMorphFrame(position: number): (typeof MORPH_FRAMES)[number] {
  return MORPH_FRAMES[Math.round(clamp01(position) * (MORPH_FRAMES.length - 1))]!;
}

/** Extract the first wavetable-morph oscillator in the chain, or null when a
 *  different oscillator leads (no morph control to show). */
export function extractMorph(expr: string): Morph | null {
  for (const call of parseChain(expr)) {
    if (MORPH_OSC.has(call.fn)) {
      if (call.fn === "wavetable_mod") {
        // wavetable_mod(freq, mod_signal, depth, base) — base is the 4th arg.
        const base = arg(call, "base", 3);
        return { srcFn: call.fn, morph: base == null ? 0.5 : clamp01(base), modulated: true, depth: null, isFile: false, path: null };
      }
      if (call.fn === "morph_env" || call.fn === "morph_vel") {
        // morph_env(freq, env_depth, base) / morph_vel(freq, vel_depth, base).
        const depth = arg(call, "depth", 1);
        const base = arg(call, "base", 2);
        return {
          srcFn: call.fn,
          morph: base == null ? 0 : clamp01(base),
          modulated: true,
          depth: depth == null ? 1 : depth,
          isFile: false,
          path: null,
        };
      }
      if (call.fn === "wavetable_file") {
        // wavetable_file(path, freq, morph) — path first, morph the 3rd arg.
        const m = arg(call, "morph", 2);
        const positional = call.args.filter((a) => a.key == null);
        const path = positional[0]?.raw ?? null;
        return { srcFn: call.fn, morph: m == null ? 0 : clamp01(m), modulated: false, depth: null, isFile: true, path };
      }
      const m = arg(call, "morph", 1); // wavetable(freq, morph)
      return { srcFn: call.fn, morph: m == null ? 0 : clamp01(m), modulated: false, depth: null, isFile: false, path: null };
    }
    // Any other recognised oscillator leading the chain wins instead.
    if (call.fn in OSC_TYPE || (BASIC_WAVES as readonly string[]).includes(call.fn)) return null;
  }
  return null;
}

/** Write a morph position back: the `morph` arg of `wavetable`, or the `base`
 *  arg of `wavetable_mod`. No-op if there's no wavetable call. */
export function withMorph(expr: string, morph: number): string {
  const m = extractMorph(expr);
  if (!m) return expr;
  const v = Math.round(clamp01(morph) * 1000) / 1000;
  const slot = MORPH_BASE_ARG[m.srcFn];
  if (!slot) return expr;
  return withChainArg(expr, m.srcFn, slot.key, slot.index, v);
}

/** Write the envelope/velocity depth of a `morph_env` / `morph_vel` oscillator
 *  (the 2nd arg). No-op for the static or signal-swept variants. */
export function withMorphDepth(expr: string, depth: number): string {
  const m = extractMorph(expr);
  if (!m || (m.srcFn !== "morph_env" && m.srcFn !== "morph_vel")) return expr;
  const v = Math.round(depth * 1000) / 1000;
  return withChainArg(expr, m.srcFn, "depth", 1, v);
}

/** Nearest frame name for a morph position (for the UI caption). */
export function morphLabel(morph: number): string {
  return nearestMorphFrame(morph);
}

/** A Lovelace string literal for a filesystem `path`, double-quoted with
 *  backslashes and quotes escaped — matching `file("…")` syntax. */
function pathLiteral(path: string): string {
  return `"${path.replace(/\\/g, "\\\\").replace(/"/g, '\\"')}"`;
}

/** Swap the instrument's leading oscillator to `wavetable_file(path, freq,
 *  morph)`, preserving the source frequency token (`@pitch`, `440hz`, …) and the
 *  current morph position, and leaving the rest of the chain intact. `path` is
 *  an absolute filesystem path (from the OS file dialog); it's quoted + escaped
 *  into a Lovelace string literal. No-op if there's no leading call. */
export function withWavetableFile(expr: string, path: string): string {
  const head = parseChain(expr)[0];
  if (!head) return expr;
  const loc = locateCall(expr, head.fn);
  if (!loc) return expr;
  const positional = loc.spans.filter((s) => s.key == null);
  // Frequency lives after the path for wavetable_file, first otherwise.
  const freqRaw = (head.fn === "wavetable_file" ? positional[1]?.raw : positional[0]?.raw) ?? "@pitch";
  const existing = extractMorph(expr);
  const morph = existing ? existing.morph : 0;
  const call = `wavetable_file(${pathLiteral(path)}, ${freqRaw}, ${fmt(Math.round(clamp01(morph) * 1000) / 1000)})`;
  return expr.slice(0, loc.nameStart) + call + expr.slice(loc.close + 1);
}

// The four frames as harmonic (sine-series) amplitudes, mirroring the engine's
// additive bank: amplitude of the n-th harmonic (n ≥ 1).
function sineAmp(n: number): number {
  return n === 1 ? 1 : 0;
}
function triangleAmp(n: number): number {
  if (n % 2 === 0) return 0;
  const k = (n - 1) / 2;
  return (k % 2 === 0 ? 1 : -1) / (n * n);
}
function sawAmp(n: number): number {
  return 1 / n;
}
function squareAmp(n: number): number {
  return n % 2 === 1 ? 1 / n : 0;
}
const FRAME_AMPS: ReadonlyArray<(n: number) => number> = [sineAmp, triangleAmp, sawAmp, squareAmp];

/** Harmonic amplitudes of the morphed single cycle: cross-fade the two adjacent
 *  frames' coefficients (equivalent to the engine cross-fading the additive
 *  time-domain frames). Returns a `count+1`-long array; index n is harmonic n,
 *  index 0 is the (zero) DC term — the layout `BaseAudioContext.createPeriodicWave`
 *  expects for its imaginary part. */
export function morphHarmonics(morph: number, count = 32): Float32Array {
  const pos = clamp01(morph) * (FRAME_AMPS.length - 1);
  const i0 = Math.floor(pos);
  const i1 = Math.min(i0 + 1, FRAME_AMPS.length - 1);
  const b = pos - i0;
  const lower = FRAME_AMPS[i0]!;
  const upper = FRAME_AMPS[i1]!;
  const out = new Float32Array(count + 1);
  for (let n = 1; n <= count; n++) {
    out[n] = lower(n) * (1 - b) + upper(n) * b;
  }
  return out;
}

/** One cycle of the morphed waveform as an SVG path inside a `w`×`h` box (y
 *  down), peak-normalised so the shape always fills the frame. */
export function morphWaveformPath(morph: number, w: number, h: number, pad = 2): string {
  const coeffs = morphHarmonics(morph, 32);
  const N = 96;
  const samples: number[] = [];
  let peak = 1e-9;
  for (let i = 0; i < N; i++) {
    const theta = (i / N) * 2 * Math.PI;
    let s = 0;
    for (const [n, coeff] of coeffs.entries()) if (n > 0) s += coeff * Math.sin(n * theta);
    samples.push(s);
    peak = Math.max(peak, Math.abs(s));
  }
  const top = pad;
  const bottom = h - pad;
  const mid = (top + bottom) / 2;
  const amp = (bottom - top) / 2;
  const left = pad;
  const span = w - 2 * pad;
  const pts = samples.map(
    (s, i) => `${round(left + (i / (N - 1)) * span)} ${round(mid - (s / peak) * amp)}`,
  );
  return `M ${pts.join(" L ")}`;
}

// ── envelope ───────────────────────────────────────────────────────────────

export interface Envelope {
  /** seconds */
  attack: number;
  /** seconds */
  decay: number;
  /** 0..1 sustain level */
  sustain: number;
  /** seconds */
  release: number;
}

/** Extract the first amplitude envelope in the chain. `adsr(a, d, s, r)` maps
 *  directly; `ar(a, r)` is read as a 0-decay, full-sustain envelope. Returns
 *  null if there's no envelope or any stage is modulated (non-literal). */
export function extractEnvelope(expr: string): Envelope | null {
  for (const call of parseChain(expr)) {
    if (call.fn === "adsr") {
      const a = arg(call, "a", 0);
      const d = arg(call, "d", 1);
      const s = arg(call, "s", 2);
      const r = arg(call, "r", 3);
      if (a == null || d == null || s == null || r == null) return null;
      return { attack: a, decay: d, sustain: clamp01(s), release: r };
    }
    if (call.fn === "ar") {
      const a = arg(call, "a", 0);
      const r = arg(call, "r", 1);
      if (a == null || r == null) return null;
      return { attack: a, decay: 0, sustain: 1, release: r };
    }
  }
  return null;
}

export interface Pt {
  x: number;
  y: number;
}

/** The five vertices of the envelope shape inside a `w`×`h` box (y down): the
 *  silent start, the attack peak, the decay→sustain corner, the end of the
 *  sustain hold, and the silent release end. The held portion takes a fixed
 *  width slice (so a long release still reads); attack/decay/release share the
 *  rest in proportion to their durations — a pure shape, not a time axis, the
 *  way a synth's ADSR display reads. The peak/sustain/release-end corners
 *  double as the drag handles. */
export function envelopePoints(env: Envelope, w: number, h: number, pad = 2): {
  start: Pt;
  peak: Pt;
  sustain: Pt;
  holdEnd: Pt;
  end: Pt;
} {
  const top = pad;
  const bottom = h - pad;
  const left = pad;
  const right = w - pad;
  const span = right - left;
  const yFor = (level: number) => bottom - clamp01(level) * (bottom - top);

  const HOLD_FRAC = 0.18;
  const moving = env.attack + env.decay + env.release;
  const movingW = span * (1 - HOLD_FRAC);
  const unit = moving > 0 ? movingW / moving : 0;
  const xa = left + env.attack * unit;
  const xd = xa + env.decay * unit;
  const xh = xd + span * HOLD_FRAC;

  return {
    start: { x: left, y: bottom },
    peak: { x: xa, y: top },
    sustain: { x: xd, y: yFor(env.sustain) },
    holdEnd: { x: xh, y: yFor(env.sustain) },
    end: { x: right, y: bottom },
  };
}

/** SVG path for the envelope (see {@link envelopePoints}). */
export function envelopePath(env: Envelope, w: number, h: number, pad = 2): string {
  const pts = envelopePoints(env, w, h, pad);
  const p = (q: Pt) => `${round(q.x)} ${round(q.y)}`;
  return [
    `M ${p(pts.start)}`,
    `L ${p(pts.peak)}`,
    `L ${p(pts.sustain)}`,
    `L ${p(pts.holdEnd)}`,
    `L ${p(pts.end)}`,
  ].join(" ");
}

/** Write an envelope back into the first `adsr`/`ar` call of `expr`, preserving
 *  each arg's unit and the rest of the expression. `ar` only carries attack +
 *  release. */
export function withEnvelope(expr: string, env: Envelope): string {
  if (parseChain(expr).some((c) => c.fn === "adsr")) {
    let next = withChainArg(expr, "adsr", "a", 0, env.attack);
    next = withChainArg(next, "adsr", "d", 1, env.decay);
    next = withChainArg(next, "adsr", "s", 2, clamp01(env.sustain));
    next = withChainArg(next, "adsr", "r", 3, env.release);
    return next;
  }
  let next = withChainArg(expr, "ar", "a", 0, env.attack);
  next = withChainArg(next, "ar", "r", 1, env.release);
  return next;
}

/** Add a conventional amp envelope after the source and its first filter.
 *  Placing it before downstream effects lets delay and reverb tails ring out. */
export function withDefaultEnvelope(expr: string): string {
  const { sourceExpression, effects } = readSoundExpressionEffects(expr);
  const calls = parseChain(sourceExpression);
  if (!calls.length || calls.some((call) => call.fn === "adsr" || call.fn === "ar")) return expr;
  // The envelope ends the part every note plays, so it follows the source,
  // the second oscillator, the first filter, the LFO and the voices.
  const stages = sourceStages(sourceExpression);
  const filterAt = stages.findIndex((st) => FILTER_KINDS.has(parseLeadingCall(st.text)?.call.fn ?? ""));
  const perNote = stages.filter((st, i) => i === 0 || i === filterAt || /^(blend|modulate|voices)\s*\(/.test(st.text));
  const at = perNote[perNote.length - 1]?.end;
  if (at == null) return expr;
  const source = `${sourceExpression.slice(0, at)} -> adsr(0.005, 0.1, 0.7, 0.2)${sourceExpression.slice(at)}`;
  return effects.length ? writeSoundExpressionEffects(source, effects) : source;
}

// ── drum voices ──────────────────────────────────────────────────────────

/** The one setting of a drum voice, as SPEC.md describes it. */
export interface DrumVoiceSetting { name: string; unit?: string; min: number; max: number; step: number; default: number }

/** The drum voices and their one setting. A drum kit has none. A drum has
 *  its own envelope, so an `adsr` or `ar` after it is an error. */
const DRUM_VOICES: Record<string, { label: string; setting: DrumVoiceSetting | null }> = {
  kick: { label: "Kick drum", setting: { name: "drive", min: 0, max: 1, step: 0.01, default: 0.3 } },
  snare: { label: "Snare drum", setting: { name: "tone", min: 0, max: 1, step: 0.01, default: 0.5 } },
  hat: { label: "Hi-hat", setting: { name: "decay", unit: "s", min: 0.005, max: 1, step: 0.005, default: 0.05 } },
  drum_kit: { label: "Drum kit", setting: null },
};

export interface DrumVoice {
  fn: string;
  label: string;
  setting: DrumVoiceSetting | null;
  /** The setting's value. The default when the call leaves it out, and null
   *  when it is not a plain number. */
  value: number | null;
}

/** The drum voice a sound starts with, or null when it starts with
 *  something else. */
export function drumVoice(expr: string): DrumVoice | null {
  const first = parseChain(readSoundExpressionEffects(expr).sourceExpression)[0];
  const voice = first && DRUM_VOICES[first.fn];
  if (!first || !voice) return null;
  const raw = first.args[0]?.raw;
  const value = !voice.setting ? null : raw == null ? voice.setting.default : parseScalar(raw);
  return { fn: first.fn, label: voice.label, setting: voice.setting, value };
}

/** The sound with its drum voice's setting at `value`. */
export function withDrumVoiceSetting(expr: string, value: number): string {
  const voice = drumVoice(expr);
  if (!voice?.setting) return expr;
  return withChainArg(expr, voice.fn, voice.setting.name, 0, value);
}

// ── filter response ──────────────────────────────────────────────────────

export type FilterKind = "lpf" | "hpf" | "bpf" | "ladder";

export interface Filter {
  kind: FilterKind;
  /** Hz */
  cutoff: number;
  /** mapped Q (see resonanceToQ) */
  q: number;
  /** raw resonance param 0..1 as written (before the Q mapping) */
  res?: number;
  /** the named key the resonance arg uses (`res`/`q`/`resonance`), or undefined
   *  when it's positional — so write-back edits the right token. */
  resKey?: string;
  /** The actual source call name (`lpf`, `lpf_vel`, …) — `kind` collapses
   *  `lpf_vel`→`lpf` for the response curve, but write-back must target the
   *  real call. Populated by {@link extractFilter}. */
  srcFn?: string;
  /** Positional index of the resonance arg in `srcFn` (1 for lpf/hpf/bpf/
   *  ladder, 2 for lpf_vel where arg 1 is the velocity depth). */
  resIndex?: number;
  /** True for `lpf_vel`: the cutoff opens with note velocity (engine sprint
   *  549). `velDepth` is how many Hz a full-velocity note / envelope peak adds. */
  velTracking?: boolean;
  /** True for `lpf_env`: the cutoff sweeps with the amp envelope (sprint 552). */
  envTracking?: boolean;
  velDepth?: number;
  /** Per-note keyboard tracking amount. 1.0 = cutoff doubles per octave. */
  keyTracking?: number;
}

const FILTER_KINDS: ReadonlySet<string> = new Set(["lpf", "hpf", "bpf", "ladder", "lpf_vel", "lpf_env"]);
/** The depth (Hz) the engine uses when `lpf_vel` or `lpf_env` leaves it out. */
const ENGINE_DEPTH_DEFAULT = { vel: 2000, env: 3000 } as const;
/** Default modulation depth (Hz) when turning a plain lpf into lpf_vel/lpf_env. */
export const DEFAULT_VEL_DEPTH = 4000;

/** How the lpf-family filter's cutoff is driven. `lpf` = fixed, `lpf_vel` =
 *  opens with note velocity, `lpf_env` = sweeps with the amp envelope. */
export type FilterMode = "fixed" | "vel" | "env";
const MODE_FN: Record<FilterMode, string> = { fixed: "lpf", vel: "lpf_vel", env: "lpf_env" };
function filterMode(fn: string): FilterMode {
  return fn === "lpf_vel" ? "vel" : fn === "lpf_env" ? "env" : "fixed";
}

/** The engine's resonance→Q curve (src/stdlib/filter.rs `resonance_to_q`):
 *  Butterworth 0.707 at res=0, rising to ≈10 at res=1. Reused verbatim so the
 *  drawn resonance peak matches what's rendered. */
export function resonanceToQ(res: number): number {
  const r = clamp01(res);
  return 0.707 + r * r * 9.293;
}

/** Extract the first filter in the chain (`lpf`/`hpf`/`bpf`/`ladder`). The
 *  second arg is resonance 0..1 (mapped to Q); `bpf`'s is read the same way.
 *  Null if absent or modulated. */
export function extractFilter(expr: string): Filter | null {
  for (const call of parseChain(expr)) {
    if (!FILTER_KINDS.has(call.fn)) continue;
    const mode = filterMode(call.fn);
    const hasDepth = mode !== "fixed"; // lpf_vel/lpf_env are (base, depth, res)
    const resIndex = hasDepth ? 2 : 1;
    const cutoff = arg(call, "freq", 0);
    if (cutoff == null || cutoff <= 0) return null;
    const resKey = ["res", "q", "resonance"].find((k) => call.args.some((a) => a.key === k));
    const res =
      arg(call, "res", resIndex) ?? arg(call, "q", resIndex) ?? arg(call, "resonance", resIndex);
    const q = res == null ? 0.707 : resonanceToQ(res);
    const velDepth = hasDepth
      ? arg(call, ["depth", "env_depth", "vel_depth"].find((k) => call.args.some((a) => a.key === k)) ?? "depth", 1) ?? ENGINE_DEPTH_DEFAULT[mode]
      : undefined;
    const keytrackIndex = hasDepth ? 3 : call.fn === "ladder" ? 4 : 2;
    const keyTracking =
      arg(call, "keytrack", keytrackIndex) ?? arg(call, "key_tracking", keytrackIndex) ?? 0;
    const kind = (hasDepth ? "lpf" : call.fn) as FilterKind;
    return {
      kind,
      srcFn: call.fn,
      cutoff,
      q,
      res: res ?? 0,
      resKey,
      resIndex,
      velTracking: mode === "vel",
      envTracking: mode === "env",
      velDepth: velDepth ?? undefined,
      keyTracking,
    };
  }
  return null;
}

/** Introduce a gentle low-pass stage while preserving the rest of the chain.
 *  An existing filter, including one with modulated parameters, wins. */
export function withDefaultFilter(expr: string): string {
  const { sourceExpression, effects } = readSoundExpressionEffects(expr);
  const calls = parseChain(sourceExpression);
  if (!calls.length || calls.some((call) => FILTER_KINDS.has(call.fn))) return expr;
  // The filter follows the source and its second oscillator, so both pass
  // through it.
  const stages = sourceStages(sourceExpression);
  const before = /^blend\s*\(/.test(stages[1]?.text ?? "") ? stages[1] : stages[0];
  if (!before) return expr;
  const source = `${sourceExpression.slice(0, before.end)} -> lpf(4000, 0.2)${sourceExpression.slice(before.end)}`;
  return effects.length ? writeSoundExpressionEffects(source, effects) : source;
}

/** Switch the first lpf-family filter between fixed / velocity-tracking /
 *  envelope-tracking, preserving the cutoff + resonance tokens (and their
 *  units) and carrying the depth across vel⇄env. No-op if the leading filter
 *  isn't an lpf-family one or is already in `mode`. */
export function withFilterMode(expr: string, mode: FilterMode): string {
  const loc =
    locateCall(expr, "lpf_vel") ?? locateCall(expr, "lpf_env") ?? locateCall(expr, "lpf");
  if (!loc) return expr;
  if (filterMode(loc.fn) === mode) return expr;
  const positional = loc.spans.filter((s) => s.key == null);
  const named = (keys: string[]) => loc.spans.find((s) => s.key != null && keys.includes(s.key));
  const hadDepth = filterMode(loc.fn) !== "fixed";
  const freq = named(["freq"])?.raw ?? positional[0]?.raw ?? "1000";
  const res = named(["res", "q", "resonance"])?.raw ?? positional[hadDepth ? 2 : 1]?.raw ?? "0.4";
  const depth =
    named(["depth", "vel_depth", "env_depth"])?.raw ??
    (hadDepth ? positional[1]?.raw : undefined) ??
    formatWithUnit(DEFAULT_VEL_DEPTH, freq);
  const preserved = loc.spans
    .filter((s) => s.key != null && ["keytrack", "key_tracking", "root", "root_note"].includes(s.key))
    .map((s) => `${s.key}: ${s.raw}`);
  const core = mode === "fixed" ? [freq, res] : [freq, depth, res];
  const next = `${MODE_FN[mode]}(${[...core, ...preserved].join(", ")})`;
  return expr.slice(0, loc.nameStart) + next + expr.slice(loc.close + 1);
}

/** Set keyboard tracking on the first supported filter. The argument is written
 * by name so a filter with omitted optional positional args remains unambiguous. */
export function withFilterKeyTracking(expr: string, amount: number): string {
  const filter = extractFilter(expr);
  if (!filter) return expr;
  const fn = filter.srcFn ?? filter.kind;
  const loc = locateCall(expr, fn);
  if (!loc) return expr;
  const value = Math.round(clamp(amount, 0, 1) * 100) / 100;
  const existing = loc.spans.find((s) => s.key === "keytrack" || s.key === "key_tracking");
  if (existing) {
    return expr.slice(0, existing.valStart) + fmt(value) + expr.slice(existing.valEnd);
  }
  const insert = `${loc.spans.length > 0 ? ", " : ""}keytrack: ${fmt(value)}`;
  return expr.slice(0, loc.close) + insert + expr.slice(loc.close);
}

/** Analog 2-pole magnitude response at frequency `f` for a filter with corner
 *  `fc` and quality `q`. Standard Sallen-Key / RBJ biquad magnitudes:
 *    LP |H| = 1 / sqrt((1−x²)² + (x/Q)²)
 *    HP |H| = x² · (same denominator)
 *    BP |H| = (x/Q) · (same denominator)
 *  where x = f/fc. `ladder` is the 4-pole Moog and rolls off ~twice as steep,
 *  approximated by squaring the LP magnitude (a qualitative, not exact, model).
 */
export function filterMagnitude(filter: Filter, f: number): number {
  const x = f / filter.cutoff;
  const denom = Math.sqrt((1 - x * x) ** 2 + (x / filter.q) ** 2);
  switch (filter.kind) {
    case "hpf":
      return (x * x) / denom;
    case "bpf":
      return x / filter.q / denom;
    case "ladder":
      return (1 / denom) ** 2; // ~ -24 dB/oct
    case "lpf":
    default:
      return 1 / denom;
  }
}

/** SVG polyline points for the filter's magnitude response across 20 Hz–20 kHz
 *  on a log-frequency x axis, magnitude in dB mapped from [`dbMin`, `dbMax`] to
 *  the box height. `n` sample columns. */
export function filterResponsePath(
  filter: Filter,
  w: number,
  h: number,
  opts: { n?: number; dbMin?: number; dbMax?: number; pad?: number } = {},
): string {
  const { n = 96, dbMin = -36, dbMax = 18, pad = 2 } = opts;
  const fLo = 20;
  const fHi = 20000;
  const logLo = Math.log10(fLo);
  const logHi = Math.log10(fHi);
  const left = pad;
  const right = w - pad;
  const top = pad;
  const bottom = h - pad;
  const pts: string[] = [];
  for (let i = 0; i < n; i++) {
    const t = i / (n - 1);
    const f = 10 ** (logLo + t * (logHi - logLo));
    const mag = filterMagnitude(filter, f);
    const db = 20 * Math.log10(Math.max(mag, 1e-5));
    const yt = (db - dbMin) / (dbMax - dbMin); // 0..1 bottom→top
    const x = left + t * (right - left);
    const y = bottom - clamp(yt, 0, 1) * (bottom - top);
    pts.push(`${round(x)} ${round(y)}`);
  }
  return `M ${pts.join(" L ")}`;
}

/** x position (within a `w`-wide box, same log axis as filterResponsePath) of a
 *  frequency — used to draw the cutoff marker. */
export function freqToX(f: number, w: number, pad = 2): number {
  const logLo = Math.log10(20);
  const logHi = Math.log10(20000);
  const t = (Math.log10(clamp(f, 20, 20000)) - logLo) / (logHi - logLo);
  return pad + t * (w - 2 * pad);
}

/** Inverse of {@link freqToX}: an x within the box → its frequency (Hz),
 *  clamped to 20 Hz–20 kHz. Used to turn a horizontal drag into a cutoff. */
export function xToFreq(x: number, w: number, pad = 2): number {
  const logLo = Math.log10(20);
  const logHi = Math.log10(20000);
  const t = clamp((x - pad) / (w - 2 * pad), 0, 1);
  return 10 ** (logLo + t * (logHi - logLo));
}

// ── writing back into the expression ────────────────────────────────────────

/** Format a numeric `value` (canonical: Hz for frequency, seconds for time) in
 *  the same unit `existing` was written with, so a drag preserves `2khz` /
 *  `250ms` style instead of normalising it. */
function formatWithUnit(value: number, existing: string | undefined): string {
  const unit = existing?.trim().match(/(khz|hz|ms|s|db)$/i)?.[1]?.toLowerCase();
  switch (unit) {
    case "khz":
      return `${fmt(value / 1000)}khz`;
    case "hz":
      return `${fmt(value)}hz`;
    case "ms":
      return `${fmt(value * 1000)}ms`;
    case "s":
      return `${fmt(value)}s`;
    case "db":
      return `${fmt(value)}db`;
    default:
      return fmt(value);
  }
}

interface ArgSpan {
  key?: string;
  raw: string;
  /** absolute offsets of the value (post-`key:`) within the whole expression */
  valStart: number;
  valEnd: number;
}

/** Locate the first chain-stage call to `fn` (start-of-expr or after `->`,
 *  never a call nested as another call's argument) and the absolute spans of
 *  its arguments. */
function locateCall(
  expr: string,
  fn: string,
): { fn: string; nameStart: number; open: number; close: number; spans: ArgSpan[] } | null {
  const re = new RegExp(`(^|[^A-Za-z0-9_])${fn}\\s*\\(`, "g");
  let m: RegExpExecArray | null;
  while ((m = re.exec(expr))) {
    // Stage boundary check: the char before `fn` must be start or part of `->`.
    const nameStart = m.index + m[1]!.length;
    const before = expr.slice(0, nameStart).trimEnd();
    if (before !== "" && !before.endsWith("->")) continue;
    const open = m.index + m[0].length - 1;
    let depth = 0;
    let close = -1;
    for (let i = open; i < expr.length; i++) {
      if (expr[i] === "(") depth++;
      else if (expr[i] === ")" && --depth === 0) {
        close = i;
        break;
      }
    }
    if (close < 0) return null;
    return { fn, nameStart, open, close, spans: argSpans(expr, open + 1, close) };
  }
  return null;
}

/** Absolute arg spans within `expr[innerStart, innerEnd)`. */
function argSpans(expr: string, innerStart: number, innerEnd: number): ArgSpan[] {
  const spans: ArgSpan[] = [];
  let depth = 0;
  let segStart = innerStart;
  const push = (s: number, e: number) => {
    // trim leading/trailing whitespace of the segment
    while (s < e && /\s/.test(expr.charAt(s))) s++;
    while (e > s && /\s/.test(expr.charAt(e - 1))) e--;
    if (e <= s) return;
    const seg = expr.slice(s, e);
    const km = seg.match(/^([A-Za-z_][A-Za-z0-9_]*)\s*:\s*/);
    let valStart = s;
    let key: string | undefined;
    if (km) {
      key = km[1];
      valStart = s + km[0].length;
    }
    spans.push({ key, raw: expr.slice(valStart, e), valStart, valEnd: e });
  };
  for (let i = innerStart; i < innerEnd; i++) {
    const c = expr[i];
    if (c === "(" || c === "[" || c === "{") depth++;
    else if (c === ")" || c === "]" || c === "}") depth--;
    else if (c === "," && depth === 0) {
      push(segStart, i);
      segStart = i + 1;
    }
  }
  push(segStart, innerEnd);
  return spans;
}

/** Rewrite `expr` so the first chain call to `fn` has its argument — named
 *  `key` if present, else the `index`-th positional — set to `value`
 *  (formatted in the arg's existing unit). An omitted positional is appended.
 *  Everything outside the single edited token is preserved byte-for-byte, so
 *  the rest of the chain and any modulated siblings are untouched. Returns the
 *  input unchanged if the call isn't found. */
export function withChainArg(
  expr: string,
  fn: string,
  key: string,
  index: number,
  value: number,
): string {
  const loc = locateCall(expr, fn);
  if (!loc) return expr;
  const byKey = loc.spans.find((s) => s.key === key);
  const positional = loc.spans.filter((s) => s.key == null);
  const target = byKey ?? positional[index];
  if (target) {
    // A token that already holds the value stays as written, so `1.0` does
    // not turn into `1` when another value of the call moves.
    if (parseScalar(target.raw) === parseScalar(formatWithUnit(value, target.raw))) return expr;
    return expr.slice(0, target.valStart) + formatWithUnit(value, target.raw) + expr.slice(target.valEnd);
  }
  // Positional arg omitted (e.g. `lpf(800)` setting resonance) → append it.
  const insert = (loc.spans.length > 0 ? ", " : "") + formatWithUnit(value, undefined);
  return expr.slice(0, loc.close) + insert + expr.slice(loc.close);
}

// ── helpers ────────────────────────────────────────────────────────────────

function clamp(n: number, lo: number, hi: number): number {
  return Math.min(hi, Math.max(lo, n));
}
function clamp01(n: number): number {
  return clamp(n, 0, 1);
}
function round(n: number): number {
  return Math.round(n * 100) / 100;
}
/** Compact numeric literal: integers bare, others to ≤4 dp (mirrors plugins.ts). */
function fmt(n: number): string {
  return Number.isInteger(n) ? String(n) : String(Number(n.toFixed(4)));
}

// ── Exact values under the pictures ────────────────────────────────────────

/** One value the sound designer shows as a field under a picture. Times are
 *  in milliseconds there, since envelope times are mostly short. */
export interface ShapeField { name: string; unit?: string; min: number; max: number; step: number; scale: "linear" | "log"; default: number }

export type EnvelopeKey = keyof Envelope;

export const ENVELOPE_FIELDS: Readonly<Record<EnvelopeKey, ShapeField>> = {
  attack: { name: "attack", unit: "ms", min: 0.5, max: 8000, step: 0.5, scale: "log", default: 5 },
  decay: { name: "decay", unit: "ms", min: 0.5, max: 8000, step: 0.5, scale: "log", default: 100 },
  sustain: { name: "sustain", min: 0, max: 1, step: 0.01, scale: "linear", default: 0.7 },
  release: { name: "release", unit: "ms", min: 0.5, max: 8000, step: 0.5, scale: "log", default: 200 },
};

/** The value an envelope field shows: milliseconds for a time, the level
 *  for the sustain. */
export function envelopeFieldValue(env: Envelope, key: EnvelopeKey): number {
  return key === "sustain" ? round(env.sustain) : Math.round(env[key] * 1000 * 2) / 2;
}

/** `expr` with one envelope field set from the value the field shows. */
export function withEnvelopeField(expr: string, env: Envelope, key: EnvelopeKey, value: number): string {
  const field = ENVELOPE_FIELDS[key];
  const shown = clamp(value, field.min, field.max);
  return withEnvelope(expr, { ...env, [key]: key === "sustain" ? shown : shown / 1000 });
}

export const FILTER_FIELDS = {
  cutoff: { name: "cutoff", unit: "Hz", min: 20, max: 20000, step: 1, scale: "log", default: 1000 },
  resonance: { name: "resonance", min: 0, max: 1, step: 0.01, scale: "linear", default: 0.3 },
  depth: { name: "amount", unit: "Hz", min: -12000, max: 12000, step: 10, scale: "linear", default: 3000 },
} as const satisfies Record<string, ShapeField>;

/** `expr` with the filter's cutoff and resonance set. It writes the real
 *  source call (`lpf`, `lpf_vel`, …) and the resonance at its own place. */
export function withFilterValues(expr: string, filter: Filter, cutoff: number, resonance: number): string {
  const fn = filter.srcFn ?? filter.kind;
  const next = withChainArg(expr, fn, "freq", 0, Math.round(clamp(cutoff, FILTER_FIELDS.cutoff.min, FILTER_FIELDS.cutoff.max)));
  return withChainArg(next, fn, filter.resKey ?? "res", filter.resIndex ?? 1, round(clamp01(resonance)));
}

/** The field for how far the envelope (`lpf_env`) or the velocity
 *  (`lpf_vel`) moves the cutoff, or null for a filter that does not move.
 *  The amount is in Hz, the unit both functions take: the cutoff at the
 *  envelope's peak, or at full velocity, is the cutoff plus the amount. A
 *  negative amount closes the filter instead. */
export function filterDepthField(filter: Filter): ShapeField | null {
  if (filter.envTracking) return { ...FILTER_FIELDS.depth, name: "env amount" };
  if (filter.velTracking) return { ...FILTER_FIELDS.depth, name: "vel amount" };
  return null;
}

/** `expr` with the amount of its moving filter set to `hz`. The amount keeps
 *  its unit and its name. A left-out amount is added after the cutoff, or by
 *  name when the call already has named arguments. A fixed filter is left
 *  alone. */
export function withFilterDepth(expr: string, hz: number): string {
  const filter = extractFilter(expr);
  if (!filter?.srcFn || !filterDepthField(filter)) return expr;
  const field = FILTER_FIELDS.depth;
  const value = Math.round(clamp(hz, field.min, field.max) / field.step) * field.step;
  const loc = locateCall(expr, filter.srcFn);
  if (!loc) return expr;
  const named = loc.spans.find((s) => s.key === "depth" || s.key === "env_depth" || s.key === "vel_depth");
  const positional = loc.spans.filter((s) => s.key == null);
  const target = named ?? positional[1];
  if (target) return expr.slice(0, target.valStart) + formatWithUnit(value, target.raw) + expr.slice(target.valEnd);
  const insert = positional.length === loc.spans.length && positional.length === 1 ? `, ${fmt(value)}` : `, depth: ${fmt(value)}`;
  return expr.slice(0, loc.close) + insert + expr.slice(loc.close);
}

/** The cutoff at the envelope's peak (or at full velocity), kept between
 *  20 Hz and 20 kHz as the engine keeps it. Null for a filter that does not
 *  move. */
export function filterPeakCutoff(filter: Filter): number | null {
  if (!filterDepthField(filter) || filter.velDepth == null) return null;
  return clamp(filter.cutoff + filter.velDepth, 20, 20000);
}

/** The outline of the range a moving filter sweeps: along the curve at rest,
 *  then back along the curve at the envelope's peak. Null when the filter
 *  does not move. */
export function filterRangePath(filter: Filter, w: number, h: number): string | null {
  const peak = filterPeakCutoff(filter);
  if (peak == null || Math.abs(peak - filter.cutoff) < 1e-9) return null;
  const rest = filterResponsePath(filter, w, h);
  const top = filterResponsePath({ ...filter, cutoff: peak }, w, h).slice(2).split(" L ").reverse();
  return `${rest} L ${top.join(" L ")} Z`;
}

/** A time as people read it: "10 ms", "1.20 s". */
export function formatEnvelopeTime(seconds: number): string {
  return seconds >= 1 ? `${seconds.toFixed(2)} s` : `${Math.round(seconds * 1000)} ms`;
}

/** The label an envelope handle shows while the pointer is over it. */
export function envelopeHandleLabel(handle: "a" | "ds" | "r", env: Envelope): string {
  if (handle === "a") return `Attack ${formatEnvelopeTime(env.attack)}`;
  if (handle === "r") return `Release ${formatEnvelopeTime(env.release)}`;
  return `Decay ${formatEnvelopeTime(env.decay)} · Sustain ${env.sustain.toFixed(2)}`;
}

// ── stages of the source chain ──────────────────────────────────────────────

/** The text of each stage of `source`, split at its top-level arrows. Text
 *  in strings and comments, and inside parentheses, stays whole. */
function sourceStages(source: string): { text: string; start: number; end: number }[] {
  const out: { text: string; start: number; end: number }[] = [];
  let depth = 0;
  let quote = "";
  let start = 0;
  const push = (end: number) => {
    let s = start;
    let e = end;
    while (s < e && /\s/.test(source.charAt(s))) s++;
    while (e > s && /\s/.test(source.charAt(e - 1))) e--;
    if (e > s) out.push({ text: source.slice(s, e), start: s, end: e });
  };
  for (let i = 0; i < source.length; i++) {
    const c = source.charAt(i);
    if (quote) {
      if (c === "\\") i++;
      else if (c === quote) quote = "";
      continue;
    }
    if (c === '"' || c === "'") quote = c;
    else if (c === "(" || c === "[" || c === "{") depth++;
    else if (c === ")" || c === "]" || c === "}") depth = Math.max(0, depth - 1);
    else if (depth === 0 && c === "-" && source[i + 1] === ">") {
      push(i);
      start = i + 2;
      i++;
    }
  }
  push(source.length);
  return out;
}

/** The stage of `expr`'s source chain that is a call to `fn`, when there is
 *  one, with its place in `expr`. */
function stageCall(expr: string, fn: string): { stage: { text: string; start: number; end: number }; call: Call } | null {
  const source = readSoundExpressionEffects(expr).sourceExpression;
  for (const stage of sourceStages(source)) {
    const parsed = parseLeadingCall(stage.text);
    if (parsed && parsed.call.fn === fn && parsed.end === stage.text.length - 1) return { stage, call: parsed.call };
  }
  return null;
}

/** `expr` with `text` as a new stage just before the first stage that ends
 *  the part every note plays (`adsr`, `ar`, `reverb`, `delay`), or at the end
 *  of the source chain. The managed effects after it stay as they are. */
function withStageBeforeEnvelope(expr: string, text: string): string {
  const { sourceExpression, effects } = readSoundExpressionEffects(expr);
  const stages = sourceStages(sourceExpression);
  const end = stages.find((s, i) => i > 0 && /^(adsr|ar|reverb|reverb_mod|delay|delay_mod)\s*\(/.test(s.text));
  const source = end
    ? `${sourceExpression.slice(0, end.start)}${text} -> ${sourceExpression.slice(end.start)}`
    : `${sourceExpression.trimEnd()} -> ${text}`;
  return effects.length ? writeSoundExpressionEffects(source, effects) : expr.replace(sourceExpression, source);
}

/** `expr` with the stage `stage` (found in the source chain) and one of the
 *  arrows next to it taken out. */
function withoutStage(expr: string, stage: { start: number; end: number }): string {
  const { sourceExpression } = readSoundExpressionEffects(expr);
  const before = sourceExpression.slice(0, stage.start);
  const after = sourceExpression.slice(stage.end);
  const arrowBefore = /\s*->\s*$/.exec(before);
  const source = arrowBefore
    ? before.slice(0, arrowBefore.index) + after
    : before + after.replace(/^\s*->\s*/, "");
  return expr.replace(sourceExpression, source);
}

// ── the LFO ─────────────────────────────────────────────────────────────────

export type LfoShape = "sine" | "triangle" | "square" | "saw";
export const LFO_SHAPES: readonly LfoShape[] = ["sine", "triangle", "square", "saw"];

/** The note lengths an LFO can take for one cycle, longest first. */
export const LFO_SYNC_LENGTHS = ["4/1", "2/1", "1/1", "1/2", "1/4", "1/8", "1/16", "1/32"] as const;

/** A sound's LFO, as `modulate(rate, shape, pitch:, cutoff:, level:,
 *  retrigger:)` writes it. The rate is in Hz, or a note length for one cycle
 *  that follows the song's tempo. `pitch` is semitones each way, `cutoff`
 *  octaves each way, `level` how deep the level dips (0..1). */
export interface Lfo {
  rate: { hz: number } | { note: string };
  shape: LfoShape;
  pitch: number;
  cutoff: number;
  level: number;
  /** True when every note starts the LFO from the start of its cycle. */
  retrigger: boolean;
}

export const LFO_FIELDS = {
  rate: { name: "Rate", unit: "Hz", min: 0.05, max: 50, step: 0.01, scale: "log", default: 5 },
  pitch: { name: "Vibrato", unit: "st", min: -24, max: 24, step: 0.01, scale: "linear", default: 0 },
  cutoff: { name: "Wobble", unit: "oct", min: -8, max: 8, step: 0.01, scale: "linear", default: 0 },
  level: { name: "Tremolo", unit: "%", min: 0, max: 100, step: 1, scale: "linear", default: 0 },
} as const satisfies Record<string, ShapeField>;

const TARGET_SLOTS = { pitch: 2, cutoff: 3, level: 4 } as const;

/** The sound's LFO, or null when it has none the editor can show: a rate or
 *  a depth that is not a plain number, a shape other than the four, or a
 *  rate in bars or beats. */
export function extractLfo(expr: string): Lfo | null {
  const found = stageCall(expr, "modulate");
  if (!found) return null;
  const { call } = found;
  const raw = (key: string, index: number) =>
    call.args.find((a) => a.key === key)?.raw ?? call.args.filter((a) => a.key == null)[index]?.raw;
  const rateRaw = raw("rate", 0);
  let rate: Lfo["rate"];
  if (rateRaw != null && (LFO_SYNC_LENGTHS as readonly string[]).includes(rateRaw.replace(/\s+/g, ""))) {
    rate = { note: rateRaw.replace(/\s+/g, "") };
  } else {
    const hz = rateRaw == null ? null : rateRaw.trim().match(/^\d+(\.\d+)?(hz)?$/i) ? parseScalar(rateRaw) : null;
    if (hz == null) return null;
    rate = { hz };
  }
  const shapeRaw = raw("shape", 1);
  const shape = shapeRaw == null ? "sine" : shapeRaw.match(/^"(sine|triangle|square|saw)"$/)?.[1];
  if (!shape) return null;
  const target = (key: keyof typeof TARGET_SLOTS) => {
    const text = raw(key, TARGET_SLOTS[key]);
    return text == null ? 0 : parseScalar(text);
  };
  const [pitch, cutoff, level] = [target("pitch"), target("cutoff"), target("level")];
  if (pitch == null || cutoff == null || level == null) return null;
  const retriggerRaw = raw("retrigger", 5);
  if (retriggerRaw != null && retriggerRaw !== "true" && retriggerRaw !== "false") return null;
  return { rate, shape: shape as LfoShape, pitch, cutoff, level, retrigger: retriggerRaw !== "false" };
}

/** The `modulate(...)` text of `lfo`. A target at zero is left out, and so
 *  is `retrigger` when every note restarts the LFO. */
function lfoText(lfo: Lfo): string {
  const f = LFO_FIELDS;
  const rate = "note" in lfo.rate
    ? lfo.rate.note
    : `${fmt(Math.round(clamp(lfo.rate.hz, f.rate.min, f.rate.max) * 100) / 100)}hz`;
  const parts = [rate, `"${lfo.shape}"`];
  const pitch = Math.round(clamp(lfo.pitch, f.pitch.min, f.pitch.max) * 100) / 100;
  const cutoff = Math.round(clamp(lfo.cutoff, f.cutoff.min, f.cutoff.max) * 100) / 100;
  const level = Math.round(clamp01(lfo.level) * 100) / 100;
  if (pitch !== 0) parts.push(`pitch: ${fmt(pitch)}`);
  if (cutoff !== 0) parts.push(`cutoff: ${fmt(cutoff)}`);
  if (level !== 0) parts.push(`level: ${fmt(level)}`);
  if (!lfo.retrigger) parts.push("retrigger: false");
  return `modulate(${parts.join(", ")})`;
}

/** `expr` with its LFO set to `lfo`. Only the `modulate` stage changes. A
 *  sound without one gets it before its envelope. */
export function withLfo(expr: string, lfo: Lfo): string {
  const found = stageCall(expr, "modulate");
  if (!found) return withStageBeforeEnvelope(expr, lfoText(lfo));
  // An LFO the editor cannot show is the code's to change.
  const current = extractLfo(expr);
  if (!current || JSON.stringify(current) === JSON.stringify(lfo)) return expr;
  const { sourceExpression } = readSoundExpressionEffects(expr);
  const source = sourceExpression.slice(0, found.stage.start) + lfoText(lfo) + sourceExpression.slice(found.stage.end);
  return expr.replace(sourceExpression, source);
}

/** `expr` with a gentle vibrato, unless it already has an LFO. */
export function withDefaultLfo(expr: string): string {
  if (stageCall(expr, "modulate")) return expr;
  return withLfo(expr, { rate: { hz: 5 }, shape: "sine", pitch: 0.2, cutoff: 0, level: 0, retrigger: true });
}

/** `expr` without its LFO. */
export function withoutLfo(expr: string): string {
  const found = stageCall(expr, "modulate");
  return found && extractLfo(expr) ? withoutStage(expr, found.stage) : expr;
}

/** The LFO's value, from -1 to 1, `cycles` cycles after its start, as the
 *  engine plays it (`src/audio/sound_lfo.rs`). */
export function lfoValueAt(shape: LfoShape, cycles: number): number {
  const p = ((cycles % 1) + 1) % 1;
  switch (shape) {
    case "sine": return Math.sin(p * 2 * Math.PI);
    case "triangle": return p < 0.25 ? 4 * p : p < 0.75 ? 2 - 4 * p : 4 * p - 4;
    case "saw": return 2 * ((p + 0.5) % 1) - 1;
    case "square": return p < 0.5 ? 1 : -1;
  }
}

/** `cycles` cycles of the LFO's wave as an SVG path in a `w`×`h` box. */
export function lfoWavePath(shape: LfoShape, cycles: number, w: number, h: number, pad = 2): string {
  const n = Math.min(2000, Math.max(64, Math.ceil(cycles * 48)));
  const mid = h / 2;
  const amp = h / 2 - pad;
  const pts: string[] = [];
  for (let i = 0; i <= n; i++) {
    const t = i / n;
    pts.push(`${round(pad + t * (w - 2 * pad))} ${round(mid - lfoValueAt(shape, t * cycles) * amp)}`);
  }
  return `M ${pts.join(" L ")}`;
}

// ── parts the editor cannot show ────────────────────────────────────────────

/** The text of each stage of the sound's source chain that no section of the
 *  editor shows. The editor shows them as they are, so nothing is lost. */
export function customStages(expr: string): string[] {
  const source = readSoundExpressionEffects(expr).sourceExpression;
  const stages = sourceStages(source);
  const shown = new Set<number>();
  const firstWhere = (test: (fn: string) => boolean) =>
    stages.findIndex((s) => { const p = parseLeadingCall(s.text); return !!p && p.end === s.text.length - 1 && test(p.call.fn); });
  // The source: an oscillator the editor shows, or a drum.
  const [firstStage] = stages;
  if (firstStage && (oscillatorMode(expr) || extractMorph(expr) || drumVoice(expr))) {
    const head = parseLeadingCall(firstStage.text);
    if (head && head.end === firstStage.text.length - 1) shown.add(0);
  }
  const filterAt = firstWhere((fn) => FILTER_KINDS.has(fn));
  if (filterAt >= 0 && extractFilter(expr)) shown.add(filterAt);
  const envAt = firstWhere((fn) => fn === "adsr" || fn === "ar");
  if (envAt >= 0 && extractEnvelope(expr)) shown.add(envAt);
  const lfoAt = firstWhere((fn) => fn === "modulate");
  if (lfoAt >= 0 && extractLfo(expr)) shown.add(lfoAt);
  const blendAt = firstWhere((fn) => fn === "blend");
  if (blendAt >= 0 && extractBlend(expr)) shown.add(blendAt);
  const voicesAt = firstWhere((fn) => fn === "voices");
  if (voicesAt >= 0 && extractVoicing(expr)) shown.add(voicesAt);
  return stages.filter((_, i) => !shown.has(i)).map((s) => s.text);
}

// ── the second oscillator ───────────────────────────────────────────────────

/** A second oscillator, a sub and noise, as `blend(wave, semitones:, cents:,
 *  mix:, sub:, noise:)` writes them right after the sound's oscillator.
 *  `mix` runs from the first oscillator alone (0) to the second alone (1).
 *  `sub` is a sine one octave below the note, `noise` white noise. The
 *  engine divides the sum by `1 + sub + noise`. */
export interface Blend {
  wave: BasicWave;
  semitones: number;
  cents: number;
  mix: number;
  sub: number;
  noise: number;
}

export const BLEND_FIELDS = {
  semitones: { name: "Pitch", unit: "st", min: -48, max: 48, step: 1, scale: "linear", default: 0 },
  cents: { name: "Fine", unit: "ct", min: -100, max: 100, step: 1, scale: "linear", default: 0 },
  mix: { name: "Mix", unit: "%", min: 0, max: 100, step: 1, scale: "linear", default: 50 },
  sub: { name: "Sub", unit: "%", min: 0, max: 100, step: 1, scale: "linear", default: 0 },
  noise: { name: "Noise", unit: "%", min: 0, max: 100, step: 1, scale: "linear", default: 0 },
} as const satisfies Record<string, ShapeField>;

const BLEND_SLOTS = { semitones: 1, cents: 2, mix: 3, sub: 4, noise: 5 } as const;

/** The sound's second oscillator, or null when it has none the editor can
 *  show: a wave other than the four, or a value that is not a plain number. */
export function extractBlend(expr: string): Blend | null {
  const found = stageCall(expr, "blend");
  if (!found) return null;
  const { call } = found;
  const raw = (key: string, index: number) =>
    call.args.find((a) => a.key === key)?.raw ?? call.args.filter((a) => a.key == null)[index]?.raw;
  const wave = raw("wave", 0)?.match(/^"(sine|triangle|saw|square)"$/)?.[1];
  if (!wave) return null;
  const value = (key: keyof typeof BLEND_SLOTS, fallback: number) => {
    const text = raw(key, BLEND_SLOTS[key]);
    return text == null ? fallback : parseScalar(text);
  };
  const blend = {
    wave: wave as BasicWave,
    semitones: value("semitones", 0),
    cents: value("cents", 0),
    mix: value("mix", 0.5),
    sub: value("sub", 0),
    noise: value("noise", 0),
  };
  return Object.values(blend).some((v) => v == null) ? null : (blend as Blend);
}

/** The `blend(...)` text of `blend`. A pitch, sub or noise at zero is left
 *  out. The mix is always written. */
function blendText(blend: Blend): string {
  const f = BLEND_FIELDS;
  const semitones = Math.round(clamp(blend.semitones, f.semitones.min, f.semitones.max));
  const cents = Math.round(clamp(blend.cents, f.cents.min, f.cents.max));
  const level = (v: number) => Math.round(clamp01(v) * 100) / 100;
  const parts = [`"${blend.wave}"`];
  if (semitones !== 0) parts.push(`semitones: ${semitones}`);
  if (cents !== 0) parts.push(`cents: ${cents}`);
  parts.push(`mix: ${fmt(level(blend.mix))}`);
  if (level(blend.sub) !== 0) parts.push(`sub: ${fmt(level(blend.sub))}`);
  if (level(blend.noise) !== 0) parts.push(`noise: ${fmt(level(blend.noise))}`);
  return `blend(${parts.join(", ")})`;
}

/** `expr` with its second oscillator set to `blend`. Only the `blend` stage
 *  changes. A sound without one gets it right after its oscillator. */
export function withBlend(expr: string, blend: Blend): string {
  const found = stageCall(expr, "blend");
  const { sourceExpression } = readSoundExpressionEffects(expr);
  if (!found) {
    const head = sourceStages(sourceExpression)[0];
    if (!head) return expr;
    const source = `${sourceExpression.slice(0, head.end)} -> ${blendText(blend)}${sourceExpression.slice(head.end)}`;
    return expr.replace(sourceExpression, source);
  }
  // A blend the editor cannot show is the code's to change.
  const current = extractBlend(expr);
  if (!current || JSON.stringify(current) === JSON.stringify(blend)) return expr;
  const source = sourceExpression.slice(0, found.stage.start) + blendText(blend) + sourceExpression.slice(found.stage.end);
  return expr.replace(sourceExpression, source);
}

/** `expr` with a second saw seven cents up, mixed half and half, unless it
 *  already has a second oscillator. */
export function withDefaultBlend(expr: string): string {
  if (stageCall(expr, "blend")) return expr;
  return withBlend(expr, { wave: "saw", semitones: 0, cents: 7, mix: 0.5, sub: 0, noise: 0 });
}

/** `expr` without its second oscillator. */
export function withoutBlend(expr: string): string {
  const found = stageCall(expr, "blend");
  return found && extractBlend(expr) ? withoutStage(expr, found.stage) : expr;
}

/** One sample of a basic wave at `p` cycles, as the pictures draw it. */
function basicWaveAt(wave: BasicWave, p: number): number {
  const t = ((p % 1) + 1) % 1;
  switch (wave) {
    case "sine": return Math.sin(t * 2 * Math.PI);
    case "triangle": return t < 0.25 ? 4 * t : t < 0.75 ? 2 - 4 * t : 4 * t - 4;
    case "saw": return 2 * t - 1;
    case "square": return t < 0.5 ? 1 : -1;
  }
}

/** `n` samples of two cycles of the sound's summed wave: the first
 *  oscillator's `first` wave, the second oscillator, the sub and the noise,
 *  mixed as the engine mixes them. The noise is the same on every draw. */
export function blendWaveSamples(first: BasicWave, blend: Blend, n: number): number[] {
  const ratio = 2 ** ((blend.semitones + blend.cents / 100) / 12);
  const scale = 1 / (1 + blend.sub + blend.noise);
  let seed = 12345;
  const noise = () => {
    seed = (seed * 1103515245 + 12345) % 2147483648;
    return (seed / 2147483648) * 2 - 1;
  };
  const out: number[] = [];
  for (let i = 0; i < n; i++) {
    const p = (2 * i) / n;
    const v = (1 - blend.mix) * basicWaveAt(first, p) + blend.mix * basicWaveAt(blend.wave, p * ratio)
      + blend.sub * Math.sin(Math.PI * p) + blend.noise * noise();
    out.push(v * scale);
  }
  return out;
}

/** The summed wave of {@link blendWaveSamples} as an SVG path in a `w`×`h`
 *  box, on the same scale as one oscillator at full level. */
export function blendWavePath(first: BasicWave, blend: Blend, w: number, h: number, pad = 2): string {
  const n = 192;
  const samples = blendWaveSamples(first, blend, n);
  const mid = h / 2;
  const amp = h / 2 - pad;
  return `M ${samples.map((v, i) => `${round(pad + (i / (n - 1)) * (w - 2 * pad))} ${round(mid - v * amp)}`).join(" L ")}`;
}

// ── the voices ─────────────────────────────────────────────────────────────

export type VoiceMode = "poly" | "mono" | "legato";
export const VOICE_MODES: readonly VoiceMode[] = ["poly", "mono", "legato"];

/** How a sound plays its notes, as `voices(mode, glide:, legato_glide:,
 *  unison:, detune:, spread:, drift:)` writes it. `glide` is in seconds.
 *  `detune` is the cents from the note to the outermost copies, `spread` how
 *  far they sit toward the sides (0..1), and `drift` how far each copy
 *  wanders from its tuning over time, in cents rms. */
export interface Voicing {
  mode: VoiceMode;
  glide: number;
  /** True when the pitch glides only between overlapping notes. */
  legatoGlide: boolean;
  unison: number;
  detune: number;
  spread: number;
  drift: number;
}

/** A sound with no `voices` stage. */
export const POLY: Readonly<Voicing> = { mode: "poly", glide: 0, legatoGlide: false, unison: 1, detune: 0, spread: 0, drift: 0 };

export const VOICE_FIELDS = {
  glide: { name: "Glide", unit: "ms", min: 0, max: 5000, step: 1, scale: "linear", default: 80 },
  unison: { name: "Unison", min: 1, max: 8, step: 1, scale: "linear", default: 1 },
  detune: { name: "Detune", unit: "ct", min: 0, max: 100, step: 1, scale: "linear", default: 15 },
  spread: { name: "Spread", unit: "%", min: 0, max: 100, step: 1, scale: "linear", default: 50 },
  drift: { name: "Drift", unit: "ct", min: 0, max: 50, step: 0.5, scale: "linear", default: 4 },
} as const satisfies Record<string, ShapeField>;

const VOICE_SLOTS = { mode: 0, glide: 1, legato_glide: 2, unison: 3, detune: 4, spread: 5, drift: 6 } as const;

/** The sound's voices: {@link POLY} when it has no `voices` stage, and null
 *  when its stage holds something the editor cannot show. */
export function extractVoicing(expr: string): Voicing | null {
  const found = stageCall(expr, "voices");
  if (!found) return { ...POLY };
  const { call } = found;
  const raw = (key: keyof typeof VOICE_SLOTS) =>
    call.args.find((a) => a.key === key)?.raw ?? call.args.filter((a) => a.key == null)[VOICE_SLOTS[key]]?.raw;
  const modeRaw = raw("mode");
  const mode = modeRaw == null ? "poly" : modeRaw.match(/^"(poly|mono|legato)"$/)?.[1];
  if (!mode) return null;
  const overlapRaw = raw("legato_glide");
  if (overlapRaw != null && overlapRaw !== "true" && overlapRaw !== "false") return null;
  const number = (key: "glide" | "unison" | "detune" | "spread" | "drift", fallback: number) => {
    const text = raw(key);
    return text == null ? fallback : parseScalar(text);
  };
  const voicing = {
    mode: mode as VoiceMode,
    glide: number("glide", 0),
    legatoGlide: overlapRaw === "true",
    unison: number("unison", 1),
    detune: number("detune", 0),
    spread: number("spread", 0),
    drift: number("drift", 0),
  };
  if (voicing.unison != null && !Number.isInteger(voicing.unison)) return null;
  return Object.values(voicing).some((v) => v == null) ? null : (voicing as Voicing);
}

/** `voicing` inside what the engine takes, with the parts that mean nothing
 *  on their own set back: the overlap without a glide, the detune and the
 *  spread without unison. */
function clampVoicing(voicing: Voicing): Voicing {
  const f = VOICE_FIELDS;
  const glide = Math.round(clamp(voicing.glide * 1000, f.glide.min, f.glide.max)) / 1000;
  const unison = Math.round(clamp(voicing.unison, f.unison.min, f.unison.max));
  return {
    mode: voicing.mode,
    glide,
    legatoGlide: glide > 0 && voicing.legatoGlide,
    unison,
    detune: unison > 1 ? Math.round(clamp(voicing.detune, f.detune.min, f.detune.max) * 10) / 10 : 0,
    spread: unison > 1 ? Math.round(clamp01(voicing.spread) * 100) / 100 : 0,
    drift: Math.round(clamp(voicing.drift, f.drift.min, f.drift.max) * 10) / 10,
  };
}

/** The `voices(...)` text of `voicing`. The mode is always written. A
 *  setting at its default is left out. */
function voicingText(voicing: Voicing): string {
  const v = clampVoicing(voicing);
  const parts = [`"${v.mode}"`];
  if (v.glide > 0) parts.push(`glide: ${fmt(Math.round(v.glide * 1000))}ms`);
  if (v.legatoGlide) parts.push("legato_glide: true");
  if (v.unison > 1) parts.push(`unison: ${v.unison}`);
  if (v.detune !== 0) parts.push(`detune: ${fmt(v.detune)}`);
  if (v.spread !== 0) parts.push(`spread: ${fmt(v.spread)}`);
  if (v.drift !== 0) parts.push(`drift: ${fmt(v.drift)}`);
  return `voices(${parts.join(", ")})`;
}

/** `expr` playing its notes as `voicing` says. Only the `voices` stage
 *  changes. A sound without one gets it before its envelope. A sound set
 *  back to poly, with no glide and no unison, loses the stage. */
export function withVoicing(expr: string, voicing: Voicing): string {
  const current = extractVoicing(expr);
  // Voices the editor cannot show are the code's to change.
  if (!current) return expr;
  const next = clampVoicing(voicing);
  if (JSON.stringify(clampVoicing(current)) === JSON.stringify(next)) return expr;
  const found = stageCall(expr, "voices");
  const plain = JSON.stringify(next) === JSON.stringify(POLY);
  if (!found) return plain ? expr : withStageBeforeEnvelope(expr, voicingText(next));
  if (plain) return withoutStage(expr, found.stage);
  const { sourceExpression } = readSoundExpressionEffects(expr);
  const source = sourceExpression.slice(0, found.stage.start) + voicingText(next) + sourceExpression.slice(found.stage.end);
  return expr.replace(sourceExpression, source);
}

/** Where each copy of a unison stack sits, as the engine places them
 *  (`src/audio/voicing.rs`): evenly spaced, from the lowest pitch on the
 *  left to the highest on the right. */
export function unisonCopies(voicing: Voicing): { cents: number; pan: number }[] {
  const n = Math.max(1, Math.round(voicing.unison));
  return Array.from({ length: n }, (_, i) => {
    const position = n === 1 ? 0 : (2 * i) / (n - 1) - 1;
    return { cents: voicing.detune * position + 0, pan: voicing.spread * position + 0 };
  });
}
