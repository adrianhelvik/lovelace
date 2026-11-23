import type { EffectParam } from "./effects";
import { hzText } from "./pictureFrame";
import type { EffectSpec } from "./types";

/**
 * The bands of the EQ effect (`equalizer` in `.lace`) and where each band's
 * values sit in the effect's list of numbers.
 *
 * The effect is stored as 28 numbers, four per band, in band order. A band's
 * numbers are its frequency, then its gain (a cut: its resonance), then its
 * Q (a cut: its slope), then 1 for on and 0 for off. The engine keeps the
 * same layout (`src/stdlib/equalizer.rs`), and so does the DAW's backend
 * (`daw/src-tauri/src/equalizer.rs`).
 */
export const EQUALIZER_KIND = "equalizer";

export type BandKind = "low cut" | "low shelf" | "bell" | "high shelf" | "high cut";

export interface Band {
  /** The band's named argument in `.lace`. */
  name: string;
  /** "Low cut", "Bell 2". */
  label: string;
  kind: BandKind;
  /** The colour of its handle and its chip. */
  color: string;
  freq: number;
  /** A bell's or a shelf's gain in dB, or a cut's resonance from 0 to 1. */
  level: number;
  /** A bell's or a shelf's Q, or a cut's slope in dB per octave. */
  shape: number;
  on: boolean;
}

/** The seven bands of a new EQ, from low to high. It is flat: the gains are
 *  0 dB and the cuts are off. */
export const BANDS: readonly Band[] = [
  { name: "low_cut", label: "Low cut", kind: "low cut", color: "#e5484d", freq: 40, level: 0, shape: 24, on: false },
  { name: "low_shelf", label: "Low shelf", kind: "low shelf", color: "#f76b15", freq: 100, level: 0, shape: 0.707, on: true },
  { name: "bell1", label: "Bell 1", kind: "bell", color: "#ffc53d", freq: 250, level: 0, shape: 1, on: true },
  { name: "bell2", label: "Bell 2", kind: "bell", color: "#46a758", freq: 1000, level: 0, shape: 1, on: true },
  { name: "bell3", label: "Bell 3", kind: "bell", color: "#12a594", freq: 4000, level: 0, shape: 1, on: true },
  { name: "high_shelf", label: "High shelf", kind: "high shelf", color: "#3e63dd", freq: 8000, level: 0, shape: 0.707, on: true },
  { name: "high_cut", label: "High cut", kind: "high cut", color: "#8e4ec6", freq: 18000, level: 0, shape: 24, on: false },
];

export const VALUES_PER_BAND = 4;

export const isCut = (kind: BandKind) => kind === "low cut" || kind === "high cut";

/** Where each of a band's values sits in the effect's numbers. */
export function bandParams(band: number): { freq: number; level: number; shape: number; on: number } {
  const base = band * VALUES_PER_BAND;
  return { freq: base, level: base + 1, shape: base + 2, on: base + 3 };
}

/** The band of stored number `param`, and which of its values it is. */
export function bandOfParam(param: number): { band: number; value: number } {
  return { band: Math.floor(param / VALUES_PER_BAND), value: param % VALUES_PER_BAND };
}

/** The values of band `band` of `effect`. A number the effect leaves out
 *  gets the band's default. */
export function bandValues(effect: EffectSpec, band: number): Band {
  const slot = BANDS[band];
  if (!slot) throw new RangeError(`The EQ has no band ${band}.`);
  const p = bandParams(band);
  const at = (i: number, fallback: number) => effect.params[i] ?? fallback;
  return { ...slot, freq: at(p.freq, slot.freq), level: at(p.level, slot.level), shape: at(p.shape, slot.shape), on: at(p.on, slot.on ? 1 : 0) >= 0.5 };
}

/** Whether a band changes the sound: a cut that is on, or a bell or a shelf
 *  with a gain. */
export function bandHeard(band: Band): boolean {
  return band.on && (isCut(band.kind) || band.level !== 0);
}

const SLOPE_CHOICES = [
  { value: 12, label: "12 dB/oct" },
  { value: 24, label: "24 dB/oct" },
  { value: 48, label: "48 dB/oct" },
];
const ON_CHOICES = [{ value: 0, label: "Off" }, { value: 1, label: "On" }];

/** The four values of one band, as the effect catalogue lists them. */
function paramsOf(band: Band): EffectParam[] {
  const name = band.label.toLowerCase();
  const on: EffectParam = { name: `${name} on`, min: 0, max: 1, step: 1, default: band.on ? 1 : 0, choices: ON_CHOICES };
  const freq: EffectParam = { name: `${name} frequency`, unit: "Hz", min: 20, max: 20000, step: 1, default: band.freq };
  if (isCut(band.kind)) {
    return [
      freq,
      { name: `${name} resonance`, min: 0, max: 1, step: 0.01, default: band.level },
      { name: `${name} slope`, unit: "dB/oct", min: 12, max: 48, step: 12, default: band.shape, choices: SLOPE_CHOICES },
      on,
    ];
  }
  // A bell's Q is its width. A shelf's Q is how steep its step is, and 1 is
  // the steepest step without a bump.
  const q: EffectParam = band.kind === "bell"
    ? { name: `${name} Q`, min: 0.1, max: 18, step: 0.01, default: band.shape, scale: "log" }
    : { name: `${name} Q`, min: 0.1, max: 1, step: 0.01, default: band.shape };
  return [freq, { name: `${name} gain`, unit: "dB", min: -24, max: 24, step: 0.1, default: band.level }, q, on];
}

/** The 28 values of the EQ, for the effect catalogue. */
export const EQUALIZER_PARAMS: EffectParam[] = BANDS.flatMap(paramsOf);

/** The value names of a band in `.lace`, in the order of its numbers. */
const FIELDS = (kind: BandKind) => (isCut(kind) ? ["freq", "res", "slope", "on"] : ["freq", "gain", "q", "on"]);

const plain = (v: number) => String(v);

/** The `.lace` call of an EQ, as the DAW's backend writes it
 *  (`daw/src-tauri/src/equalizer.rs`): only the bands that differ from a new
 *  EQ, each with its frequency and the values that differ. A written band is
 *  on unless it says `on: false`. Curves are not written here. */
export function equalizerCall(effect: EffectSpec): string {
  const bands: string[] = [];
  BANDS.forEach((slot, b) => {
    const band = bandValues(effect, b);
    const differs = band.freq !== slot.freq || band.level !== slot.level || band.shape !== slot.shape || band.on !== slot.on;
    if (!differs) return;
    const fields = FIELDS(slot.kind);
    const texts: string[] = [`freq: ${plain(band.freq)}hz`];
    if (isCut(slot.kind)) {
      if (band.level !== slot.level) texts.push(`res: ${plain(band.level)}`);
      texts.push(`slope: ${band.shape >= 36 ? 48 : band.shape >= 18 ? 24 : 12}`);
    } else {
      if (band.level !== slot.level) texts.push(`gain: ${plain(band.level)}db`);
      if (band.shape !== slot.shape) texts.push(`q: ${plain(band.shape)}`);
    }
    if (!band.on) texts.push("on: false");
    // The backend writes the values in the order of the band's numbers.
    const fieldOf = (text: string) => text.slice(0, text.indexOf(":"));
    texts.sort((a, b) => fields.indexOf(fieldOf(a)) - fields.indexOf(fieldOf(b)));
    bands.push(`${slot.name}: { ${texts.join(", ")} }`);
  });
  return `${EQUALIZER_KIND}(${bands.join(", ")})`;
}

/** The EQ an `equalizer(…)` call describes, or null when the call holds
 *  something the 28 numbers cannot: a positional argument, a band or a
 *  value the EQ does not have, or a value that is not a plain number. */
export function parseEqualizerCall(args: string): EffectSpec | null {
  const params = BANDS.flatMap((band) => [band.freq, band.level, band.shape, band.on ? 1 : 0]);
  const bandPattern = /([A-Za-z_][A-Za-z0-9_]*)\s*:\s*\{([^{}]*)\}\s*(,|$)/y;
  const text = args.trim();
  let at = 0;
  while (at < text.length) {
    bandPattern.lastIndex = at;
    const match = bandPattern.exec(text);
    if (!match) return null;
    const [, bandName, body = ""] = match;
    const b = BANDS.findIndex((band) => band.name === bandName);
    const slot = BANDS[b];
    if (!slot) return null;
    const p = bandParams(b);
    const fields = FIELDS(slot.kind);
    params[p.on] = 1;
    for (const field of body.split(",").map((f) => f.trim()).filter(Boolean)) {
      const named = field.match(/^([a-z]+)\s*:\s*(.+)$/);
      if (!named) return null;
      const [, name = "", valueText = ""] = named;
      const index = fields.indexOf(name === "frequency" ? "freq" : name === "resonance" ? "res" : name);
      if (index < 0) return null;
      const raw = valueText.trim();
      const value = raw === "true" ? 1 : raw === "false" ? 0 : number(raw);
      if (value == null) return null;
      params[bandParams(b).freq + index] = value;
    }
    at = bandPattern.lastIndex;
    while (at < text.length && /\s/.test(text.charAt(at))) at++;
  }
  return { kind: EQUALIZER_KIND, params };
}

/** A number with an optional unit: `40hz`, `2.5khz`, `-3db`, `0.8`. */
function number(text: string): number | null {
  const match = text.match(/^([+-]?(?:\d+(?:\.\d*)?|\.\d+)(?:[eE][+-]?\d+)?)\s*(hz|khz|db)?$/i);
  if (!match) return null;
  const value = Number(match[1]);
  return match[2]?.toLowerCase() === "khz" ? value * 1000 : value;
}

/** A gain as a short text: "+3 dB", "−4.5 dB". */
const gainText = (db: number) => `${db > 0 ? "+" : db < 0 ? "−" : ""}${Number(Math.abs(db).toFixed(1))} dB`;

/** A band's values in a few words: "40 Hz 24 dB/oct", "350 Hz −3 dB". */
export function bandText(band: Band): string {
  if (isCut(band.kind)) return `${hzText(band.freq)} ${band.shape >= 36 ? 48 : band.shape >= 18 ? 24 : 12} dB/oct`;
  return `${hzText(band.freq)} ${gainText(band.level)}`;
}

/** The bands that change the sound, for an effect row's closed line, such as
 *  "Low cut 40 Hz · Bell 1 −3 dB". "Flat" when no band does. A value a
 *  curve sets says "auto". */
export function equalizerSummary(effect: EffectSpec): string {
  const parts = BANDS.map((_, b) => bandValues(effect, b)).flatMap((band, b) => {
    const p = bandParams(b);
    const automated = [p.freq, p.level, p.shape, p.on].some((i) => (effect.param_automation?.[i]?.length ?? 0) >= 2);
    if (!bandHeard(band) && !automated) return [];
    const what = automated ? "auto" : isCut(band.kind) ? hzText(band.freq) : gainText(band.level);
    return [`${band.label} ${what}`];
  });
  return parts.length === 0 ? "Flat" : parts.join(" · ");
}
