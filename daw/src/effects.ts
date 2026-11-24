import { createSignal } from "solid-js";
import { EQUALIZER_KIND, EQUALIZER_PARAMS, equalizerCall, parseEqualizerCall } from "./equalizer";
import { NOTE_LENGTHS } from "./timeEffects";
import type { AutoPoint, CurveKind, EffectSpec } from "./types";

export interface EffectParam {
  name: string;
  /** Optional unit label shown after the value, e.g. "Hz", "s". */
  unit?: string;
  min: number;
  max: number;
  step: number;
  default: number;
  /** A setting that picks one of a few options. The stored number is the
   *  chosen option's `value`, so an effect stays a plain list of numbers. */
  choices?: readonly EffectChoice[];
  /** The `.lace` name of a setting written as a named argument
   *  (`compress(…, knee: 6)`). Absent for a positional one. */
  arg?: string;
  /** For a named choice: the `.lace` text of each choice, by its `value`. */
  texts?: readonly string[];
  /** What the engine uses when a call leaves the setting out, when that
   *  differs from `default` (the value a new effect starts with). */
  engineDefault?: number;
  /** "log" spreads the slider by ratio, as for a filter's Q. A Hz setting
   *  is on a log scale without it. */
  scale?: "linear" | "log";
}

export interface EffectChoice {
  value: number;
  label: string;
}

/** The filter slopes `lpf` and `hpf` offer, in dB per octave. */
const SLOPES: readonly EffectChoice[] = [
  { value: 12, label: "12 dB/oct" },
  { value: 24, label: "24 dB/oct" },
  { value: 48, label: "48 dB/oct" },
];

/** Frequencies are heard by ratio, so a slider for a Hz param spreads its range
 *  on a log scale. Every other param stays linear. */
export function effectParamScale(param: EffectParam | undefined): "linear" | "log" {
  if (param?.scale) return param.scale;
  return param?.unit === "Hz" && param.min > 0 ? "log" : "linear";
}

export interface EffectDef {
  kind: string;
  label: string;
  description: string;
  /** Picker section ("Filters", "Dynamics", …). Plugin effects group under
   *  "Plugins" when absent. */
  category?: string;
  params: EffectParam[];
  /** The fewest settings a stored effect may have. An effect saved before
   *  later settings existed has fewer, and plays as it did. Default: all. */
  minParams?: number;
  /** True for effects contributed by a plugin package (see `plugins.ts`),
   *  false/undefined for the built-in catalog below. The picker tags these so
   *  it's clear which effects come from a plugin. */
  isPlugin?: boolean;
}

/** Post-instrument effects the rack can add. Each renders as
 *  `… -> kind(p1, p2, …)` in the emitted `.lace`, in catalog order within a
 *  track's chain. Every kind here is covered by a render test in
 *  `daw/src-tauri/src/session.rs` (`catalog_effect_kinds_render_in_a_chain`).
 *  Grouped filters → dynamics → EQ → distortion → modulation → time so the
 *  "add effect" menu reads top-to-bottom like a console strip. */
export const EFFECT_CATALOG: EffectDef[] = [
  // ── Filters ────────────────────────────────────────────────────────────
  {
    kind: "lpf",
    category: "Filters",
    label: "Low-pass filter",
    description: "Rolls off high frequencies above the cutoff.",
    minParams: 2,
    params: [
      { name: "cutoff", unit: "Hz", min: 20, max: 18000, step: 10, default: 2000 },
      { name: "resonance", min: 0, max: 1, step: 0.01, default: 0.4, engineDefault: 0 },
      { name: "slope", unit: "dB/oct", min: 12, max: 48, step: 12, default: 12, choices: SLOPES, arg: "slope" },
    ],
  },
  {
    kind: "hpf",
    category: "Filters",
    label: "High-pass filter",
    description: "Rolls off low frequencies below the cutoff.",
    minParams: 2,
    params: [
      { name: "cutoff", unit: "Hz", min: 20, max: 8000, step: 10, default: 150 },
      { name: "resonance", min: 0, max: 1, step: 0.01, default: 0.3, engineDefault: 0 },
      { name: "slope", unit: "dB/oct", min: 12, max: 48, step: 12, default: 12, choices: SLOPES, arg: "slope" },
    ],
  },
  {
    kind: "bpf",
    category: "Filters",
    label: "Band-pass filter",
    description: "Passes a band around the centre frequency, attenuating the rest.",
    params: [
      { name: "cutoff", unit: "Hz", min: 50, max: 16000, step: 10, default: 1000 },
      // The filter's Q: the centre frequency over the band's width. 0.7 is
      // about two octaves wide, 10 is a narrow peak.
      { name: "Q", min: 0.1, max: 20, step: 0.01, default: 0.7, scale: "log" },
    ],
  },
  {
    kind: "ladder",
    category: "Filters",
    label: "Ladder filter",
    description: "4-pole Moog-style low-pass that self-oscillates at high resonance.",
    params: [
      { name: "cutoff", unit: "Hz", min: 50, max: 16000, step: 10, default: 1200 },
      { name: "resonance", min: 0, max: 1, step: 0.01, default: 0.5 },
    ],
  },
  // ── Dynamics ───────────────────────────────────────────────────────────
  {
    kind: "compress",
    category: "Dynamics",
    label: "Compressor",
    description: "Levels out dynamics above the threshold by the chosen ratio.",
    minParams: 4,
    params: [
      { name: "threshold", unit: "dB", min: -60, max: 0, step: 1, default: -20 },
      { name: "ratio", min: 1, max: 20, step: 0.5, default: 4 },
      { name: "attack", unit: "s", min: 0.001, max: 0.5, step: 0.001, default: 0.01 },
      { name: "release", unit: "s", min: 0.01, max: 1, step: 0.01, default: 0.1 },
      { name: "makeup", unit: "dB", min: 0, max: 24, step: 0.5, default: 0 },
      { name: "knee", unit: "dB", min: 0, max: 24, step: 0.5, default: 6, arg: "knee" },
      {
        name: "detector", min: 0, max: 1, step: 1, default: 0, arg: "detector", texts: ["peak", "rms"],
        choices: [{ value: 0, label: "Peak" }, { value: 1, label: "RMS" }],
      },
      // 0 is off. Around 100 Hz keeps a kick or a bass note from pumping the mix.
      { name: "detector high-pass", unit: "Hz", min: 0, max: 500, step: 5, default: 0, arg: "detector_hpf" },
      { name: "mix", min: 0, max: 1, step: 0.01, default: 1, arg: "mix" },
    ],
  },
  {
    kind: "multiband",
    category: "Dynamics",
    label: "Multiband compressor",
    description: "Compresses four frequency bands on their own, for mastering.",
    params: [
      { name: "low crossover", unit: "Hz", min: 40, max: 500, step: 5, default: 120 },
      { name: "mid crossover", unit: "Hz", min: 300, max: 5000, step: 10, default: 1000 },
      { name: "high crossover", unit: "Hz", min: 2000, max: 16000, step: 50, default: 6000 },
      { name: "low threshold", unit: "dB", min: -60, max: 0, step: 1, default: -20 },
      { name: "low mid threshold", unit: "dB", min: -60, max: 0, step: 1, default: -20 },
      { name: "high mid threshold", unit: "dB", min: -60, max: 0, step: 1, default: -22 },
      { name: "high threshold", unit: "dB", min: -60, max: 0, step: 1, default: -26 },
      { name: "ratio", min: 1, max: 10, step: 0.1, default: 1.5 },
      { name: "attack", unit: "s", min: 0.001, max: 0.2, step: 0.001, default: 0.02 },
      { name: "release", unit: "s", min: 0.01, max: 1, step: 0.01, default: 0.2 },
      { name: "makeup", unit: "dB", min: 0, max: 12, step: 0.5, default: 0 },
      { name: "knee", unit: "dB", min: 0, max: 24, step: 0.5, default: 6 },
    ],
  },
  {
    kind: "limit",
    category: "Dynamics",
    label: "Limiter",
    description: "Holds the true peak at the ceiling. Use it last on the master.",
    params: [
      { name: "ceiling", unit: "dBTP", min: -12, max: 0, step: 0.1, default: -1 },
      { name: "release", unit: "s", min: 0.01, max: 1, step: 0.01, default: 0.05 },
    ],
  },
  {
    kind: "clip",
    category: "Dynamics",
    label: "Clipper",
    description: "Shaves the highest peaks before a limiter.",
    params: [
      { name: "ceiling", unit: "dB", min: -36, max: 0, step: 0.1, default: -1 },
      { name: "softness", min: 0, max: 1, step: 0.01, default: 0.2 },
    ],
  },
  {
    kind: "gate",
    category: "Dynamics",
    label: "Noise gate",
    description: "Mutes signal below the threshold — tightens up tails and bleed.",
    params: [
      { name: "threshold", unit: "dB", min: -80, max: 0, step: 1, default: -36 },
      { name: "attack", unit: "s", min: 0.0001, max: 0.2, step: 0.001, default: 0.004 },
      { name: "release", unit: "s", min: 0.001, max: 1, step: 0.01, default: 0.08 },
    ],
  },
  {
    kind: "transient",
    category: "Dynamics",
    label: "Transient shaper",
    description: "Adds or softens the attack and sustain of percussive material.",
    params: [
      { name: "attack", min: -1, max: 2, step: 0.05, default: 0.5 },
      { name: "sustain", min: -1, max: 2, step: 0.05, default: 0 },
      { name: "mix", min: 0, max: 1, step: 0.01, default: 1 },
    ],
  },
  // ── Stereo and level ───────────────────────────────────────────────────
  {
    kind: "width",
    category: "Stereo",
    label: "Stereo width",
    description: "Narrows or widens the stereo image. 0 is mono, 1 leaves it unchanged.",
    params: [{ name: "width", min: 0, max: 4, step: 0.05, default: 1 }],
  },
  {
    kind: "mono_below",
    category: "Stereo",
    label: "Mono low end",
    description: "Plays everything below the frequency in the centre.",
    params: [{ name: "below", unit: "Hz", min: 20, max: 500, step: 5, default: 120 }],
  },
  {
    kind: "gain",
    category: "Level",
    label: "Gain",
    description: "Turns the level up or down.",
    params: [{ name: "gain", unit: "dB", min: -24, max: 24, step: 0.1, default: 0 }],
  },
  // ── EQ ─────────────────────────────────────────────────────────────────
  {
    kind: EQUALIZER_KIND,
    category: "EQ",
    label: "EQ",
    description: "An equalizer with seven bands on one curve: low cut, low shelf, three bells, high shelf and high cut.",
    params: EQUALIZER_PARAMS,
  },
  {
    kind: "eq",
    category: "EQ",
    label: "Shelf EQ",
    description: "Low- and high-shelf tone control.",
    params: [
      { name: "low freq", unit: "Hz", min: 30, max: 1000, step: 10, default: 120 },
      { name: "low gain", unit: "dB", min: -24, max: 24, step: 0.5, default: 0 },
      { name: "high freq", unit: "Hz", min: 1000, max: 16000, step: 50, default: 8000 },
      { name: "high gain", unit: "dB", min: -24, max: 24, step: 0.5, default: 0 },
    ],
  },
  {
    kind: "eq_peak",
    category: "EQ",
    label: "Parametric band",
    description: "A single bell — boost or cut a frequency with an adjustable Q.",
    params: [
      { name: "freq", unit: "Hz", min: 30, max: 16000, step: 10, default: 1000 },
      { name: "gain", unit: "dB", min: -24, max: 24, step: 0.5, default: 0 },
      { name: "Q", min: 0.3, max: 10, step: 0.1, default: 1 },
    ],
  },
  {
    kind: "tilt",
    category: "EQ",
    label: "Tilt EQ",
    description: "Pivots the spectrum around a point — darker on one side, brighter on the other.",
    params: [
      { name: "amount", unit: "dB", min: -24, max: 24, step: 0.5, default: 0 },
      { name: "pivot", unit: "Hz", min: 60, max: 12000, step: 10, default: 1200 },
      { name: "mix", min: 0, max: 1, step: 0.01, default: 1 },
    ],
  },
  // ── Distortion ─────────────────────────────────────────────────────────
  {
    kind: "drive",
    category: "Distortion",
    label: "Overdrive",
    description: "Asymmetric soft-clipping warmth and grit.",
    params: [
      { name: "amount", min: 0, max: 1, step: 0.01, default: 0.3 },
      { name: "mix", min: 0, max: 1, step: 0.01, default: 1 },
    ],
  },
  {
    kind: "saturate",
    category: "Distortion",
    label: "Saturation",
    description: "Smooth tape-style saturation.",
    params: [{ name: "amount", min: 0, max: 1, step: 0.01, default: 0.4 }],
  },
  {
    kind: "exciter",
    category: "Distortion",
    label: "Exciter",
    description: "Adds bright synthetic harmonics above a cutoff for air and presence.",
    params: [
      { name: "amount", min: 0, max: 1, step: 0.01, default: 0.5 },
      { name: "cutoff", unit: "Hz", min: 500, max: 12000, step: 100, default: 4500 },
      { name: "mix", min: 0, max: 1, step: 0.01, default: 1 },
    ],
  },
  {
    kind: "wavefold",
    category: "Distortion",
    label: "Wavefolder",
    description: "Folds the waveform back on itself — rich, metallic harmonics.",
    params: [
      { name: "amount", min: 0, max: 10, step: 0.1, default: 2 },
      { name: "symmetry", min: -1, max: 1, step: 0.05, default: 0 },
      { name: "mix", min: 0, max: 1, step: 0.01, default: 1 },
    ],
  },
  {
    kind: "bitcrush",
    category: "Distortion",
    label: "Bitcrush",
    description: "Reduces bit depth and sample rate for lo-fi crunch.",
    params: [
      { name: "bits", min: 1, max: 16, step: 1, default: 8 },
      { name: "downsample", min: 1, max: 32, step: 1, default: 4 },
    ],
  },
  // ── Modulation ─────────────────────────────────────────────────────────
  {
    kind: "chorus",
    category: "Modulation",
    label: "Chorus",
    description: "Doubled, slightly detuned voices for width.",
    params: [
      // The pitch of a voice wavers by about π × rate × depth. At 0.8 Hz and
      // 3 ms that is under 1 %, a gentle chorus. Faster or deeper gets seasick.
      { name: "rate", unit: "Hz", min: 0.1, max: 8, step: 0.05, default: 0.8 },
      // The sweep of each voice's delay around its 17 to 23 ms centre, in
      // milliseconds.
      { name: "depth", unit: "ms", min: 0, max: 15, step: 0.1, default: 3 },
      { name: "mix", min: 0, max: 1, step: 0.01, default: 0.35 },
    ],
  },
  {
    kind: "doubler",
    category: "Modulation",
    label: "Doubler",
    description: "A short detuned delay tap — thickens a single voice into two.",
    params: [
      { name: "time", unit: "s", min: 0.005, max: 0.08, step: 0.001, default: 0.022 },
      { name: "depth", unit: "s", min: 0, max: 0.02, step: 0.0005, default: 0.0035 },
      { name: "rate", unit: "Hz", min: 0.05, max: 3, step: 0.05, default: 0.35 },
      { name: "mix", min: 0, max: 1, step: 0.01, default: 0.5 },
    ],
  },
  {
    kind: "tremolo",
    category: "Modulation",
    label: "Tremolo",
    description: "Periodic amplitude modulation.",
    params: [
      { name: "rate", unit: "Hz", min: 0.1, max: 20, step: 0.1, default: 4 },
      { name: "depth", min: 0, max: 1, step: 0.01, default: 0.5 },
      { name: "mix", min: 0, max: 1, step: 0.01, default: 1 },
    ],
  },
  {
    kind: "vibrato",
    category: "Modulation",
    label: "Vibrato",
    description: "Periodic pitch modulation.",
    params: [
      { name: "rate", unit: "Hz", min: 0.05, max: 12, step: 0.05, default: 5 },
      // The pitch wavers by about π × rate × depth. At 5 Hz, 0.0005 s is
      // about 0.8 %, a singer's vibrato of roughly 14 cents.
      { name: "depth", unit: "s", min: 0, max: 0.01, step: 0.0001, default: 0.0005 },
      { name: "mix", min: 0, max: 1, step: 0.01, default: 1 },
    ],
  },
  {
    kind: "flanger",
    category: "Modulation",
    label: "Flanger",
    description: "Sweeping comb filter with feedback — jet-plane whoosh.",
    params: [
      { name: "rate", unit: "Hz", min: 0.05, max: 5, step: 0.05, default: 0.5 },
      { name: "depth", min: 0, max: 1, step: 0.01, default: 0.7 },
      { name: "feedback", min: 0, max: 0.95, step: 0.01, default: 0.5 },
    ],
  },
  {
    kind: "phaser",
    category: "Modulation",
    label: "Phaser",
    description: "Sweeping all-pass stages — swirly, vowel-like motion.",
    params: [
      { name: "rate", unit: "Hz", min: 0.05, max: 5, step: 0.05, default: 0.5 },
      { name: "depth", min: 0, max: 1, step: 0.01, default: 0.7 },
      { name: "stages", min: 2, max: 12, step: 1, default: 4 },
    ],
  },
  // ── Time-based ─────────────────────────────────────────────────────────
  {
    kind: "delay",
    category: "Time",
    label: "Delay",
    description: "Feedback echo.",
    minParams: 3,
    params: [
      { name: "time", unit: "s", min: 0.02, max: 1.5, step: 0.01, default: 0.25 },
      { name: "feedback", min: 0, max: 0.95, step: 0.01, default: 0.35 },
      { name: "mix", min: 0, max: 1, step: 0.01, default: 0.3 },
      // The note length in beats when the delay follows the tempo. The call
      // then writes it as the time (`delay(0.75beats, …)`) in place of the
      // seconds. 0, or a delay with three settings, has a free time.
      {
        name: "note length", unit: "beats", min: 0, max: 6, step: 0.0001, default: 0.75, engineDefault: 0,
        choices: NOTE_LENGTHS.map((length) => ({ value: length.beats, label: length.label })),
      },
    ],
  },
  {
    kind: "reverb",
    category: "Time",
    label: "Reverb",
    description: "Room-style spatial reverberation.",
    params: [
      { name: "size", min: 0, max: 1, step: 0.01, default: 0.6 },
      { name: "damping", min: 0, max: 1, step: 0.01, default: 0.5 },
      { name: "mix", min: 0, max: 1, step: 0.01, default: 0.3 },
    ],
  },
];

// Effect defs contributed by plugin packages, populated by `plugins.ts` after
// it fetches the catalog from the backend. Kept as a signal so the EffectRack's
// picker updates reactively once plugins finish loading (they load async, and a
// picker may already be open). Separate from the built-in `EFFECT_CATALOG` so
// the curated order of built-ins is preserved and plugins are clearly tagged.
const [pluginEffectDefs, setPluginEffectDefs] = createSignal<EffectDef[]>([]);

/** Replace the registered plugin effect defs (called once on plugin load). */
export function registerPluginEffects(defs: EffectDef[]): void {
  setPluginEffectDefs(defs.map((d) => ({ ...d, isPlugin: true })));
}

/** The full picker catalog: built-ins first, then plugin effects (reactive). */
export function effectCatalog(): EffectDef[] {
  return [...EFFECT_CATALOG, ...pluginEffectDefs()];
}

export function effectDef(kind: string): EffectDef | undefined {
  return EFFECT_CATALOG.find((e) => e.kind === kind)
    ?? pluginEffectDefs().find((e) => e.kind === kind);
}

/** True when a curve sets value `param` of `effect`. */
export function paramAutomated(effect: EffectSpec, param: number): boolean {
  return (effect.param_automation?.[param]?.length ?? 0) >= 2;
}

/** `value` held inside the range of setting `param` of `kind` and moved to
 *  its nearest step, as the setting's slider does. */
export function fitEffectParam(kind: string, param: number, value: number): number {
  const spec = effectDef(kind)?.params[param];
  if (!spec || !Number.isFinite(value)) return value;
  const held = Math.min(spec.max, Math.max(spec.min, value));
  const step = spec.step > 0 ? spec.step : 1;
  return Number((spec.min + Math.round((held - spec.min) / step) * step).toFixed(10));
}

export function effectLabel(kind: string): string {
  return effectDef(kind)?.label ?? kind;
}

/** Whether a stored effect has a number of settings its kind accepts: all
 *  of them, or as few as an older version of the effect had. */
export function fitsParamCount(def: EffectDef, count: number): boolean {
  return count <= def.params.length && count >= (def.minParams ?? def.params.length);
}

/** The `.lace` call of an effect, as the DAW's backend writes it
 *  (`EffectSpec::to_call` in `session.rs`): plain numbers in order, a named
 *  argument for a setting with an `arg`, `fader(…db)` for a gain, and the
 *  array form of a four-band `multiband`. With `curves`, a plain number
 *  that has a curve is written as that curve. */
export function effectCall(effect: EffectSpec, options: { curves?: boolean } = {}): string {
  const def = effectDef(effect.kind);
  const p = effect.params;
  const curved = (i: number) => (options.curves ? curveText(effect.param_automation?.[i]) : null);
  if (effect.kind === "gain" && p.length === 1) return `fader(${p[0]}db)`;
  // A delay with a note length writes it as the time, so the engine reads it
  // at the song's tempo.
  const beats = p[3];
  if (effect.kind === "delay" && beats !== undefined) {
    const time = beats > 0 ? `${Number(beats.toFixed(6))}beats` : String(p[0]);
    return `delay(${time}, ${p[1]}, ${p[2]})`;
  }
  if (effect.kind === EQUALIZER_KIND) return equalizerCall(effect);
  if (effect.kind === "multiband" && p.length === 12) {
    return `multiband([${p.slice(0, 3).join(", ")}], threshold: [${p.slice(3, 7).join(", ")}], ratio: ${p[7]}, attack: ${p[8]}, release: ${p[9]}, makeup: ${p[10]}, knee: ${p[11]})`;
  }
  const args = p.map((value, i) => {
    const param = def?.params[i];
    if (!param?.arg) return curved(i) ?? String(value);
    const text = param.texts?.[Math.round(value)];
    return text != null ? `${param.arg}: "${text}"` : `${param.arg}: ${value}`;
  });
  return `${effect.kind}(${args.join(", ")})`;
}

/** A curve as the song text writes it, with times in beats:
 *  `line { 0: 8000, 4beats: 200 }`, or `curve("exponential") { … }` for a
 *  shaped one. Null without points. The whole curve has the shape of its
 *  first shaped point, as the engine plays one shape per curve. */
function curveText(points: readonly AutoPoint[] | undefined): string | null {
  if (!points || points.length === 0) return null;
  const sorted = [...points].sort((a, b) => a.beat - b.beat);
  const body = sorted.map((point) => `${point.beat <= 1e-9 ? "0" : `${Number(point.beat.toFixed(6))}beats`}: ${Number(point.value.toFixed(6))}`).join(", ");
  const shape = sorted.slice(0, -1).find((point) => point.curve && point.curve !== "linear")?.curve;
  return shape ? `curve(${JSON.stringify(shape)}) { ${body} }` : `line { ${body} }`;
}

/** The points of a curve that {@link curveText} writes, or null when `text`
 *  is not one. */
function readCurve(text: string): [AutoPoint, ...AutoPoint[]] | null {
  const match = /^(?:line|curve\(\s*"(linear|exponential|logarithmic|step)"\s*\))\s*\{([\s\S]*)\}$/.exec(text.trim());
  if (!match) return null;
  const [, shapeName = "linear", body = ""] = match;
  const shape = shapeName as CurveKind;
  const points: AutoPoint[] = [];
  for (const entry of body.split(",").map((part) => part.trim()).filter(Boolean)) {
    const point = /^(0|[+-]?(?:\d+(?:\.\d*)?|\.\d+)beats?)\s*:\s*([+-]?(?:\d+(?:\.\d*)?|\.\d+)(?:[eE][+-]?\d+)?)$/.exec(entry);
    if (!point) return null;
    const [, beatText = "", valueText] = point;
    const beat = beatText === "0" ? 0 : Number.parseFloat(beatText);
    points.push(shape === "linear" ? { beat, value: Number(valueText) } : { beat, value: Number(valueText), curve: shape });
  }
  const [first, ...rest] = points;
  return first ? [first, ...rest] : null;
}

/** `text` split at the commas outside brackets and braces. */
function splitArgs(text: string): string[] {
  const parts: string[] = [];
  let depth = 0, start = 0, quote = false;
  for (let i = 0; i < text.length; i++) {
    const c = text.charAt(i);
    if (c === '"') quote = !quote;
    if (quote) continue;
    if (c === "(" || c === "[" || c === "{") depth++;
    else if (c === ")" || c === "]" || c === "}") depth--;
    else if (c === "," && depth === 0) { parts.push(text.slice(start, i).trim()); start = i + 1; }
  }
  parts.push(text.slice(start).trim());
  return parts;
}

/** An effect read back from a call that {@link effectCall} writes, or null
 *  when the call is not one. Named arguments go to their settings, and a gap
 *  before one gets the setting's default. */
export function parseEffectCall(stage: string): EffectSpec | null {
  const match = stage.trim().match(/^([A-Za-z_][A-Za-z0-9_]*)\s*\(([\s\S]*)\)$/);
  if (!match) return null;
  const numeric = /^[+-]?(?:\d+(?:\.\d*)?|\.\d+)(?:[eE][+-]?\d+)?$/;
  const [, kind = "", inner = ""] = match;
  const raw = inner.trim();
  if (kind === "fader") {
    const db = raw.match(/^([+-]?(?:\d+(?:\.\d*)?|\.\d+))db$/);
    return db ? { kind: "gain", params: [Number(db[1])] } : null;
  }
  if (kind === EQUALIZER_KIND) return parseEqualizerCall(raw);
  const def = effectDef(kind);
  if (!def || kind === "multiband") return null;
  const args = raw === "" ? [] : splitArgs(raw);
  const beats = kind === "delay" ? args[0]?.match(/^([+-]?(?:\d+(?:\.\d*)?|\.\d+))beats?$|^beat\(\s*([+-]?(?:\d+(?:\.\d*)?|\.\d+))\s*\)$/) : null;
  if (beats) {
    // A delay in beats follows the tempo. Its free time keeps the default,
    // and a left-out feedback and mix get the engine's 0.4 and 0.5.
    const rest = args.slice(1);
    const [time] = def.params;
    if (!time || rest.length > 2 || !rest.every((arg) => numeric.test(arg))) return null;
    return { kind: "delay", params: [time.default, Number(rest[0] ?? 0.4), Number(rest[1] ?? 0.5), Number(beats[1] ?? beats[2])] };
  }
  const params: number[] = [];
  const curves: Record<number, AutoPoint[]> = {};
  for (const arg of args) {
    const curve = readCurve(arg);
    if (curve) {
      if (params.length >= def.params.length || def.params[params.length]?.arg) return null;
      curves[params.length] = curve;
      params.push(curve[0].value);
      continue;
    }
    const named = arg.match(/^([A-Za-z_][A-Za-z0-9_]*)\s*:\s*([\s\S]+)$/);
    if (!named) {
      if (!numeric.test(arg) || params.length >= def.params.length || def.params[params.length]?.arg) return null;
      params.push(Number(arg));
      continue;
    }
    const [, argName, argText = ""] = named;
    const at = def.params.findIndex((param) => param.arg === argName);
    const param = def.params[at];
    if (!param) return null;
    const text = argText.match(/^"(.*)"$/);
    const value = text ? param.texts?.indexOf(text[1] ?? "") ?? -1 : numeric.test(argText) ? Number(argText) : NaN;
    if (!Number.isFinite(value) || value < 0 && text) return null;
    params.push(...def.params.slice(params.length, at).map((gap) => gap.engineDefault ?? gap.default));
    params[at] = value;
  }
  if (!fitsParamCount(def, params.length)) return null;
  return Object.keys(curves).length > 0 ? { kind, params, param_automation: curves } : { kind, params };
}

/** `effect` with setting `param` at `value`. A setting past the stored ones
 *  is added, and a gap before it gets the engine's default, so an effect
 *  saved before a setting existed can still take it. */
export function withEffectParam(effect: EffectSpec, param: number, value: number): EffectSpec {
  const specs = effectDef(effect.kind)?.params ?? [];
  if (param >= Math.max(specs.length, effect.params.length)) return effect;
  const params = [...effect.params];
  params.push(...specs.slice(params.length, param).map((spec) => spec.engineDefault ?? spec.default));
  params[param] = value;
  return { ...effect, params };
}

export function createDefaultEffect(kind: string): EffectSpec {
  const def = effectDef(kind);
  return { kind, params: def ? def.params.map((p) => p.default) : [], enabled: true };
}

// User-defined effect-chain presets. Persisted to localStorage; loaded on App
// mount and surfaced under a "User chains" section in the Effects tab.
const USER_EFFECT_CHAINS_KEY = "lovelace-daw:user-effect-chains:v1";

export interface UserEffectChain {
  name: string;
  description: string;
  chain: EffectSpec[];
}

export function loadUserEffectChains(): UserEffectChain[] {
  try {
    const raw = window.localStorage?.getItem(USER_EFFECT_CHAINS_KEY);
    if (!raw) return [];
    const parsed = JSON.parse(raw) as unknown;
    if (!Array.isArray(parsed)) return [];
    return parsed.filter(
      (p): p is UserEffectChain =>
        !!p &&
        typeof (p as UserEffectChain).name === "string" &&
        typeof (p as UserEffectChain).description === "string" &&
        Array.isArray((p as UserEffectChain).chain),
    );
  } catch {
    return [];
  }
}

export function saveUserEffectChains(chains: UserEffectChain[]): void {
  try {
    window.localStorage?.setItem(USER_EFFECT_CHAINS_KEY, JSON.stringify(chains));
  } catch {
    // Quota / unavailable — silent.
  }
}

export function addUserEffectChain(name: string, chain: EffectSpec[], description: string): UserEffectChain[] {
  const trimmed = name.trim() || "Untitled chain";
  const desc =
    description.trim() ||
    chain.map((c) => effectDef(c.kind)?.label ?? c.kind).join(" → ");
  const existing = loadUserEffectChains();
  const next = existing.filter((p) => p.name !== trimmed);
  next.unshift({ name: trimmed, description: desc, chain: structuredClone(chain) });
  saveUserEffectChains(next);
  return next;
}

export function removeUserEffectChain(name: string): UserEffectChain[] {
  const next = loadUserEffectChains().filter((p) => p.name !== name);
  saveUserEffectChains(next);
  return next;
}

// Favorite effect kinds — starred entries get sorted to the top of the
// EffectRack's "Add effect" picker when no filter is active. Persisted to
// localStorage in the same key namespace as the instrument-preset
// favorites. Each entry is an `effectDef().kind` ("reverb", "lpf", …).
const FX_FAVORITES_KEY = "lovelace-daw:fx-favorites:v1";

export function loadFxFavorites(): ReadonlySet<string> {
  try {
    const raw = window.localStorage?.getItem(FX_FAVORITES_KEY);
    if (!raw) return new Set();
    const parsed = JSON.parse(raw) as unknown;
    if (!Array.isArray(parsed)) return new Set();
    return new Set(parsed.filter((s): s is string => typeof s === "string"));
  } catch {
    return new Set();
  }
}

export function saveFxFavorites(favs: ReadonlySet<string>): void {
  try {
    window.localStorage?.setItem(FX_FAVORITES_KEY, JSON.stringify([...favs]));
  } catch {
    // Quota / unavailable — silent.
  }
}

export function toggleFxFavorite(current: ReadonlySet<string>, kind: string): Set<string> {
  const next = new Set(current);
  if (next.has(kind)) next.delete(kind);
  else next.add(kind);
  saveFxFavorites(next);
  return next;
}

// Most-recently-added effect kinds. The EffectRack pushes each `addEffect`
// onto this list (deduped, capped at 8) so a "Recent" header in the picker
// surfaces the user's last few choices when no filter / favorites pin them.
const FX_RECENT_KEY = "lovelace-daw:fx-recent:v1";
const FX_RECENT_CAP = 8;

export function loadFxRecent(): ReadonlyArray<string> {
  try {
    const raw = window.localStorage?.getItem(FX_RECENT_KEY);
    if (!raw) return [];
    const parsed = JSON.parse(raw) as unknown;
    if (!Array.isArray(parsed)) return [];
    return parsed.filter((s): s is string => typeof s === "string");
  } catch {
    return [];
  }
}

export function pushFxRecent(current: ReadonlyArray<string>, kind: string): string[] {
  const filtered = current.filter((k) => k !== kind);
  const next = [kind, ...filtered].slice(0, FX_RECENT_CAP);
  try {
    window.localStorage?.setItem(FX_RECENT_KEY, JSON.stringify(next));
  } catch {
    // quota / unavailable — silent
  }
  return next;
}

/** A fresh `kind` effect in the place of `old`. The on/off state and the
 *  automation curves carry over when both kinds have the same number of
 *  settings. A curve for one kind's setting means nothing to another kind's. */
export function replacedEffect(old: EffectSpec | undefined, kind: string): EffectSpec {
  const fresh = createDefaultEffect(kind);
  return old && fresh.params.length === old.params.length
    ? { ...fresh, enabled: old.enabled, param_automation: old.param_automation }
    : fresh;
}

/** The drag type of one effect dragged from the Sounds browser. The data is
 *  the effect kind. */
export const EFFECT_MIME = "application/x-lovelace-effect";
/** The drag type of a saved effect chain dragged from the Sounds browser. The
 *  data is the chain as JSON. */
export const EFFECT_CHAIN_MIME = "application/x-lovelace-effect-chain";

/** The effects a Sounds-browser drag carries, or null when it carries none.
 *  Kinds the catalog does not know and malformed entries are left out. */
export function effectsFromDrag(data: { getData: (type: string) => string } | null | undefined): EffectSpec[] | null {
  if (!data) return null;
  const kind = data.getData(EFFECT_MIME);
  if (kind) return effectDef(kind) ? [createDefaultEffect(kind)] : null;
  const chain = data.getData(EFFECT_CHAIN_MIME);
  if (!chain) return null;
  try {
    const parsed = JSON.parse(chain) as unknown;
    if (!Array.isArray(parsed)) return null;
    const valid = parsed.filter((candidate: unknown): candidate is EffectSpec => {
      const effect = candidate as EffectSpec | null | undefined;
      const def = effectDef((effect as EffectSpec)?.kind);
      // An effect saved before a setting was added has fewer numbers, which
      // still play as they did.
      return !!def && !!effect && Array.isArray(effect.params) && fitsParamCount(def, effect.params.length)
        && effect.params.every((p: unknown) => typeof p === "number" && Number.isFinite(p));
    });
    return valid.length > 0 ? structuredClone(valid) : null;
  } catch {
    return null;
  }
}
