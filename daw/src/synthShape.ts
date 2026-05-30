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
    return km ? { key: km[1], raw: km[2].trim() } : { raw: a };
  });
  return { call: { fn: m[1], args }, end };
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

/** SVG path for the envelope inside a `w`×`h` box (y down). The held portion is
 *  drawn as a fixed fraction of the width so a long release still reads; the
 *  attack/decay/release segments share the remaining width in proportion to
 *  their durations. A pure shape, not a time axis — exactly how a synth's ADSR
 *  display reads. */
export function envelopePath(env: Envelope, w: number, h: number, pad = 2): string {
  const top = pad;
  const bottom = h - pad;
  const left = pad;
  const right = w - pad;
  const span = right - left;
  const yFor = (level: number) => bottom - clamp01(level) * (bottom - top);

  // The sustain hold takes a fixed slice; A/D/R split the rest by duration.
  const HOLD_FRAC = 0.18;
  const moving = env.attack + env.decay + env.release;
  const movingW = span * (1 - HOLD_FRAC);
  const unit = moving > 0 ? movingW / moving : 0;
  const xa = left + env.attack * unit;
  const xd = xa + env.decay * unit;
  const xh = xd + span * HOLD_FRAC;
  const xr = right;

  const p = (x: number, y: number) => `${round(x)} ${round(y)}`;
  return [
    `M ${p(left, bottom)}`, // start silent
    `L ${p(xa, top)}`, // attack → peak
    `L ${p(xd, yFor(env.sustain))}`, // decay → sustain
    `L ${p(xh, yFor(env.sustain))}`, // hold at sustain
    `L ${p(xr, bottom)}`, // release → silent
  ].join(" ");
}

// ── filter response ──────────────────────────────────────────────────────

export type FilterKind = "lpf" | "hpf" | "bpf" | "ladder";

export interface Filter {
  kind: FilterKind;
  /** Hz */
  cutoff: number;
  /** mapped Q (see resonanceToQ) */
  q: number;
}

const FILTER_KINDS: ReadonlySet<string> = new Set(["lpf", "hpf", "bpf", "ladder"]);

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
    const cutoff = arg(call, "freq", 0);
    if (cutoff == null || cutoff <= 0) return null;
    const res = arg(call, "res", 1) ?? arg(call, "q", 1) ?? arg(call, "resonance", 1);
    const q = res == null ? 0.707 : resonanceToQ(res);
    return { kind: call.fn as FilterKind, cutoff, q };
  }
  return null;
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
