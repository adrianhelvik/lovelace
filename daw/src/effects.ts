import type { EffectSpec } from "./types";

export interface EffectParam {
  name: string;
  /** Optional unit label shown after the value, e.g. "Hz", "s". */
  unit?: string;
  min: number;
  max: number;
  step: number;
  default: number;
}

export interface EffectDef {
  kind: string;
  label: string;
  description: string;
  params: EffectParam[];
}

/** Post-instrument effects the rack can add. Each renders as
 *  `… -> kind(p1, p2, …)` in the emitted `.lace`. Every kind here is covered
 *  by a render test in `daw/src-tauri/src/session.rs`. */
export const EFFECT_CATALOG: EffectDef[] = [
  {
    kind: "lpf",
    label: "Low-pass filter",
    description: "Rolls off high frequencies above the cutoff.",
    params: [
      { name: "cutoff", unit: "Hz", min: 20, max: 18000, step: 10, default: 2000 },
      { name: "resonance", min: 0, max: 1, step: 0.01, default: 0.4 },
    ],
  },
  {
    kind: "hpf",
    label: "High-pass filter",
    description: "Rolls off low frequencies below the cutoff.",
    params: [
      { name: "cutoff", unit: "Hz", min: 20, max: 8000, step: 10, default: 150 },
      { name: "resonance", min: 0, max: 1, step: 0.01, default: 0.3 },
    ],
  },
  {
    kind: "drive",
    label: "Overdrive",
    description: "Asymmetric soft-clipping warmth and grit.",
    params: [{ name: "amount", min: 0, max: 1, step: 0.01, default: 0.3 }],
  },
  {
    kind: "saturate",
    label: "Saturation",
    description: "Smooth tape-style saturation.",
    params: [{ name: "amount", min: 0, max: 1, step: 0.01, default: 0.4 }],
  },
  {
    kind: "bitcrush",
    label: "Bitcrush",
    description: "Reduces bit depth and sample rate for lo-fi crunch.",
    params: [
      { name: "bits", min: 1, max: 16, step: 1, default: 8 },
      { name: "downsample", min: 1, max: 32, step: 1, default: 4 },
    ],
  },
  {
    kind: "chorus",
    label: "Chorus",
    description: "Doubled, slightly detuned voices for width.",
    params: [
      { name: "rate", unit: "Hz", min: 0.1, max: 8, step: 0.05, default: 1.5 },
      { name: "depth", min: 0, max: 1, step: 0.01, default: 0.5 },
      { name: "mix", min: 0, max: 1, step: 0.01, default: 0.4 },
    ],
  },
  {
    kind: "tremolo",
    label: "Tremolo",
    description: "Periodic amplitude modulation.",
    params: [
      { name: "rate", unit: "Hz", min: 0.1, max: 20, step: 0.1, default: 4 },
      { name: "depth", min: 0, max: 1, step: 0.01, default: 0.5 },
      { name: "mix", min: 0, max: 1, step: 0.01, default: 1 },
    ],
  },
  {
    kind: "delay",
    label: "Delay",
    description: "Feedback echo.",
    params: [
      { name: "time", unit: "s", min: 0.02, max: 1.5, step: 0.01, default: 0.25 },
      { name: "feedback", min: 0, max: 0.95, step: 0.01, default: 0.35 },
      { name: "mix", min: 0, max: 1, step: 0.01, default: 0.3 },
    ],
  },
  {
    kind: "reverb",
    label: "Reverb",
    description: "Room-style spatial reverberation.",
    params: [
      { name: "size", min: 0, max: 1, step: 0.01, default: 0.6 },
      { name: "damping", min: 0, max: 1, step: 0.01, default: 0.5 },
      { name: "mix", min: 0, max: 1, step: 0.01, default: 0.3 },
    ],
  },
];

export function effectDef(kind: string): EffectDef | undefined {
  return EFFECT_CATALOG.find((e) => e.kind === kind);
}

export function effectLabel(kind: string): string {
  return effectDef(kind)?.label ?? kind;
}

export function createDefaultEffect(kind: string): EffectSpec {
  const def = effectDef(kind);
  return { kind, params: def ? def.params.map((p) => p.default) : [], enabled: true };
}
