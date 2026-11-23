/**
 * The frequency response of the filters and EQs, computed from the same
 * coefficients the engine uses, so a picture can follow a drag without asking
 * the engine.
 *
 * Each function here is a port of one processor:
 * - `lpf`, `hpf` at 12 dB/oct: `Lpf` and `Hpf` in `src/stdlib/filter.rs`,
 * - `lpf`, `hpf` at 24 and 48 dB/oct: `SteepFilter` in the same file,
 * - `bpf`: `Bpf`, which reads its second setting as the filter's Q,
 * - `ladder`: `LadderFilter`, as heard by a quiet signal (its stages bend a
 *   loud one),
 * - `eq`, `eq_peak`: `Eq` in `src/stdlib/fx.rs`,
 * - `equalizer`: `Equalizer` in `src/stdlib/equalizer.rs`, whose bands are
 *   the cuts of `lpf` and `hpf`, the bell of `eq_peak` and the shelves of
 *   `eq` with a steepness of their own,
 * - `tilt`: `TiltEq` in the same file,
 * - `mono_below`: what `MonoBelow` in `src/stdlib/stereo_fx.rs` leaves of the
 *   side signal.
 *
 * `effectResponse.fixture.test.ts` checks every curve against the real
 * processors, measured by `tests/effect_response_fixture.rs`.
 */

import { BANDS, EQUALIZER_KIND, bandParams } from "./equalizer";

/** The sample rate the pictures assume. Only the top octave depends on it. */
export const PICTURE_SAMPLE_RATE = 48000;

/** A complex number, for the response of one frequency. */
interface Complex {
  re: number;
  im: number;
}

const mul = (a: Complex, b: Complex): Complex => ({ re: a.re * b.re - a.im * b.im, im: a.re * b.im + a.im * b.re });
const add = (a: Complex, b: Complex): Complex => ({ re: a.re + b.re, im: a.im + b.im });
const scale = (a: Complex, k: number): Complex => ({ re: a.re * k, im: a.im * k });
const div = (a: Complex, b: Complex): Complex => {
  const d = b.re * b.re + b.im * b.im;
  return { re: (a.re * b.re + a.im * b.im) / d, im: (a.im * b.re - a.re * b.im) / d };
};
const ONE: Complex = { re: 1, im: 0 };
const magnitude = (a: Complex) => Math.hypot(a.re, a.im);

/** One second-order section, normalised so `a0 = 1`. */
interface Coeffs {
  b0: number;
  b1: number;
  b2: number;
  a1: number;
  a2: number;
}

/** `z⁻¹` at `freq`: the delay of one sample. */
function delayAt(freq: number, sampleRate: number): Complex {
  const w = (2 * Math.PI * freq) / sampleRate;
  return { re: Math.cos(w), im: -Math.sin(w) };
}

function sectionAt(c: Coeffs, z1: Complex): Complex {
  const z2 = mul(z1, z1);
  const num = add(add({ re: c.b0, im: 0 }, scale(z1, c.b1)), scale(z2, c.b2));
  const den = add(add(ONE, scale(z1, c.a1)), scale(z2, c.a2));
  return div(num, den);
}

/** `freq` limited to what a filter can reach at `sampleRate`, as
 *  `cutoff_for_rate` does. */
export function cutoffForRate(freq: number, sampleRate: number): number {
  const top = Math.min(0.45 * sampleRate, 20000);
  return Math.min(top, Math.max(Math.min(20, top), freq));
}

/** The Q of the 12 dB/oct filters for a resonance from 0 to 1. */
const resonanceToQ = (resonance: number) => 0.707 + resonance * resonance * 9.293;

const clamp = (x: number, lo: number, hi: number) => Math.min(hi, Math.max(lo, x));

function omegaAlpha(freq: number, q: number, sampleRate: number) {
  const w = (2 * Math.PI * cutoffForRate(freq, sampleRate)) / sampleRate;
  const alpha = Math.sin(w) / (2 * Math.max(q, 1e-3));
  return { cos: Math.cos(w), alpha, a0: 1 + alpha };
}

function lowPass(freq: number, q: number, sampleRate: number): Coeffs {
  const { cos, alpha, a0 } = omegaAlpha(freq, q, sampleRate);
  return { b0: (1 - cos) / 2 / a0, b1: (1 - cos) / a0, b2: (1 - cos) / 2 / a0, a1: (-2 * cos) / a0, a2: (1 - alpha) / a0 };
}

function highPass(freq: number, q: number, sampleRate: number): Coeffs {
  const { cos, alpha, a0 } = omegaAlpha(freq, q, sampleRate);
  return { b0: (1 + cos) / 2 / a0, b1: -(1 + cos) / a0, b2: (1 + cos) / 2 / a0, a1: (-2 * cos) / a0, a2: (1 - alpha) / a0 };
}

function bandPass(freq: number, q: number, sampleRate: number): Coeffs {
  const { cos, alpha, a0 } = omegaAlpha(freq, q, sampleRate);
  return { b0: alpha / a0, b1: 0, b2: -alpha / a0, a1: (-2 * cos) / a0, a2: (1 - alpha) / a0 };
}

/** The sections of a 24 or 48 dB/oct Butterworth filter. Resonance raises
 *  the Q of the last pole pair, which has the highest Q. */
function steepSections(highPassKind: boolean, freq: number, resonance: number, slope: number, sampleRate: number): Coeffs[] {
  const sections = slope >= 48 ? 4 : 2;
  const order = 2 * sections;
  const boost = resonanceToQ(clamp(resonance, 0, 1)) / resonanceToQ(0);
  return Array.from({ length: sections }, (_, k) => {
    let q = 1 / (2 * Math.cos((Math.PI * (2 * k + 1)) / (2 * order)));
    if (k + 1 === sections) q *= boost;
    return highPassKind ? highPass(freq, q, sampleRate) : lowPass(freq, q, sampleRate);
  });
}

/** The low or high shelf of `Eq`. A gain within 0.001 dB of zero passes
 *  the sound unchanged, as the engine skips the section. `steepness` is the
 *  cookbook's shelf slope, from 0.1 to 1. `eq` uses 0.707. */
function shelf(high: boolean, freq: number, gainDb: number, sampleRate: number, steepness = 0.707): Coeffs | null {
  if (Math.abs(gainDb) <= 0.001) return null;
  const w = (2 * Math.PI * cutoffForRate(freq, sampleRate)) / sampleRate;
  const a = 10 ** (gainDb / 40);
  const cos = Math.cos(w);
  const s = clamp(steepness, 0.1, 1);
  const alpha = (Math.sin(w) / 2) * Math.sqrt(Math.max(0, (a + 1 / a) * (1 / s - 1) + 2));
  const root = 2 * Math.sqrt(a) * alpha;
  if (!high) {
    const a0 = a + 1 + (a - 1) * cos + root;
    return {
      b0: (a * (a + 1 - (a - 1) * cos + root)) / a0,
      b1: (2 * a * (a - 1 - (a + 1) * cos)) / a0,
      b2: (a * (a + 1 - (a - 1) * cos - root)) / a0,
      a1: (-2 * (a - 1 + (a + 1) * cos)) / a0,
      a2: (a + 1 + (a - 1) * cos - root) / a0,
    };
  }
  const a0 = a + 1 - (a - 1) * cos + root;
  return {
    b0: (a * (a + 1 + (a - 1) * cos + root)) / a0,
    b1: (-2 * a * (a - 1 + (a + 1) * cos)) / a0,
    b2: (a * (a + 1 + (a - 1) * cos - root)) / a0,
    a1: (2 * (a - 1 - (a + 1) * cos)) / a0,
    a2: (a + 1 - (a - 1) * cos - root) / a0,
  };
}

/** The bell of `eq_peak`. */
function peak(freq: number, gainDb: number, q: number, sampleRate: number): Coeffs | null {
  if (Math.abs(gainDb) <= 0.001) return null;
  const w = (2 * Math.PI * cutoffForRate(freq, sampleRate)) / sampleRate;
  const a = 10 ** (gainDb / 40);
  const alpha = Math.sin(w) / (2 * Math.max(q, 0.1));
  const cos = Math.cos(w);
  const norm = 1 + alpha / a;
  return { b0: (1 + alpha * a) / norm, b1: (-2 * cos) / norm, b2: (1 - alpha * a) / norm, a1: (-2 * cos) / norm, a2: (1 - alpha / a) / norm };
}

/** The response of a chain of sections. */
const sections = (list: (Coeffs | null)[]) => (z1: Complex) =>
  list.reduce<Complex>((acc, c) => (c ? mul(acc, sectionAt(c, z1)) : acc), ONE);

/** The quiet-signal response of the four-stage ladder: four one-pole stages
 *  made with the bilinear transform, and the state of the last stage fed
 *  back to the input with gain `4 · resonance`. */
function ladder(freq: number, resonance: number, sampleRate: number) {
  const f = clamp(clamp(freq, 20, 20000), 20, sampleRate * 0.45);
  const g = Math.tan((Math.PI * f) / sampleRate);
  const big = g / (1 + g);
  const k = 4 * clamp(resonance, 0, 1.25);
  return (z1: Complex) => {
    const stage = div(scale(add(ONE, z1), big), add(ONE, scale(z1, -(1 - 2 * big))));
    const four = mul(mul(stage, stage), mul(stage, stage));
    const state = div(scale(z1, 2), add(ONE, z1));
    return div(four, add(ONE, scale(mul(state, four), k)));
  };
}

/** The tilt EQ: a one-pole low-pass at the pivot splits the sound, the low
 *  part goes down by half the amount and the high part up by half. */
function tilt(amountDb: number, pivot: number, mix: number, sampleRate: number) {
  const amount = clamp(amountDb, -24, 24);
  const wet = clamp(mix, 0, 1);
  const w = (2 * Math.PI * cutoffForRate(clamp(pivot, 60, 12000), sampleRate)) / sampleRate;
  const a = clamp(Math.exp(-w), 0, 0.999999);
  const lowGain = 10 ** (-0.5 * amount / 20);
  const highGain = 10 ** (0.5 * amount / 20);
  return (z1: Complex) => {
    const low = div({ re: 1 - a, im: 0 }, add(ONE, scale(z1, -a)));
    const high = add(ONE, scale(low, -1));
    const shaped = add(scale(low, lowGain), scale(high, highGain));
    return add({ re: 1 - wet, im: 0 }, scale(shaped, wet));
  };
}

/** What a Linkwitz-Riley high-pass at `freq` leaves: two Butterworth
 *  high-pass sections. */
function linkwitzRileyHigh(freq: number, sampleRate: number) {
  const c = highPass(clamp(freq, 20, 20000), Math.SQRT1_2, sampleRate);
  return sections([c, c]);
}

/** The sections of a low-pass or a high-pass at `slope` dB per octave, as
 *  `lpf` and `hpf` make them. */
function cutSections(high: boolean, freq: number, resonance: number, slope: number, sampleRate: number): Coeffs[] {
  if (slope > 12) return steepSections(high, freq, resonance, slope, sampleRate);
  const q = resonanceToQ(clamp(resonance, 0, 1));
  return [high ? highPass(freq, q, sampleRate) : lowPass(freq, q, sampleRate)];
}

/** The sections of band `band` of an EQ with `params`, as the engine runs
 *  them (see `equalizer.ts` for the layout). A band that is off, or a bell
 *  or a shelf at 0 dB, has none. */
function bandSections(params: readonly number[], band: number, sampleRate: number): Coeffs[] {
  const slot = BANDS[band];
  if (!slot) return [];
  const p = bandParams(band);
  const at = (i: number, fallback: number) => params[i] ?? fallback;
  const freq = clamp(at(p.freq, slot.freq), 20, 20000);
  if (at(p.on, slot.on ? 1 : 0) < 0.5) return [];
  const level = at(p.level, slot.level);
  const shape = at(p.shape, slot.shape);
  switch (slot.kind) {
    case "low cut": return cutSections(true, freq, level, shape >= 36 ? 48 : shape >= 18 ? 24 : 12, sampleRate);
    case "high cut": return cutSections(false, freq, level, shape >= 36 ? 48 : shape >= 18 ? 24 : 12, sampleRate);
    case "low shelf": return [shelf(false, freq, clamp(level, -30, 30), sampleRate, shape)].filter((c): c is Coeffs => c != null);
    case "high shelf": return [shelf(true, freq, clamp(level, -30, 30), sampleRate, shape)].filter((c): c is Coeffs => c != null);
    case "bell": return [peak(freq, clamp(level, -30, 30), clamp(shape, 0.1, 18), sampleRate)].filter((c): c is Coeffs => c != null);
  }
}

/** The gain in dB at a frequency of band `band` alone of an EQ with
 *  `params`. 0 dB everywhere for a band that is off. */
export function equalizerBandResponse(params: readonly number[], band: number, sampleRate = PICTURE_SAMPLE_RATE): (freq: number) => number {
  const at = sections(bandSections(params, band, sampleRate));
  return (freq) => 20 * Math.log10(Math.max(magnitude(at(delayAt(freq, sampleRate))), 1e-12));
}

/** The kinds that have a frequency response. */
export const FREQUENCY_KINDS = ["lpf", "hpf", "bpf", "ladder", "eq", "eq_peak", "equalizer", "tilt", "mono_below"] as const;

/** A function that gives the gain in dB at a frequency for `kind` with
 *  `params`, or null for a kind with no frequency response. Settings a stored
 *  effect leaves out get the value the engine uses. */
export function frequencyResponse(kind: string, params: readonly number[], sampleRate = PICTURE_SAMPLE_RATE): ((freq: number) => number) | null {
  const p = (i: number, fallback: number) => params[i] ?? fallback;
  let response: ((z1: Complex) => Complex) | null = null;
  switch (kind) {
    case "lpf":
    case "hpf": {
      const high = kind === "hpf";
      const slope = p(2, 12);
      if (slope > 12) response = sections(steepSections(high, p(0, 1000), p(1, 0), slope, sampleRate));
      else {
        const q = resonanceToQ(clamp(p(1, 0.5), 0, 1));
        response = sections([high ? highPass(p(0, 1000), q, sampleRate) : lowPass(p(0, 1000), q, sampleRate)]);
      }
      break;
    }
    case "bpf":
      response = sections([bandPass(p(0, 1000), Math.max(p(1, 1), 0.1), sampleRate)]);
      break;
    case "ladder":
      response = ladder(p(0, 1000), p(1, 0.5), sampleRate);
      break;
    case "eq":
      response = sections([shelf(false, p(0, 100), p(1, 0), sampleRate), shelf(true, p(2, 8000), p(3, 0), sampleRate)]);
      break;
    case "eq_peak":
      response = sections([peak(p(0, 1000), p(1, 0), p(2, 1), sampleRate)]);
      break;
    case EQUALIZER_KIND:
      response = sections(BANDS.flatMap((_, band) => bandSections(params, band, sampleRate)));
      break;
    case "tilt":
      response = tilt(p(0, 0), p(1, 1200), p(2, 1), sampleRate);
      break;
    case "mono_below":
      response = linkwitzRileyHigh(p(0, 120), sampleRate);
      break;
  }
  if (!response) return null;
  const at = response;
  return (freq) => 20 * Math.log10(Math.max(magnitude(at(delayAt(freq, sampleRate))), 1e-12));
}
