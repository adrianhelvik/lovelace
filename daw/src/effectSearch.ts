// Searching the effect picker.
//
// The search shares its rule with the sound picker: a query word finds the
// start of a word, and a match in the name ranks above one in the everyday
// words, which ranks above one in the description.

import type { EffectDef } from "./effects";
import { rankSearch } from "./soundSearch";

/** Phrases people type, turned into one word the effects' words use. */
const EVERYDAY_PHRASES: ReadonlyArray<readonly [RegExp, string]> = [
  [/\blow[\s-]?cut\b/g, "lowcut"],
  [/\bhigh[\s-]?cut\b/g, "highcut"],
  [/\bequali[sz]ers?\b/g, "eq"],
  [/\blo[\s-]?fi\b/g, "lofi"],
];

/** The words people search with for each kind of effect, beside its name. */
const EVERYDAY_WORDS: Readonly<Record<string, readonly string[]>> = {
  lpf: ["highcut", "lowpass", "darker"],
  hpf: ["lowcut", "highpass", "rumble"],
  bpf: ["bandpass", "telephone"],
  ladder: ["moog", "lowpass"],
  compress: ["comp", "dynamics", "squash", "glue"],
  multiband: ["comp", "dynamics", "mastering"],
  limit: ["dynamics", "loudness", "mastering", "ceiling"],
  clip: ["distortion", "peaks"],
  gate: ["dynamics", "noise"],
  transient: ["attack", "punch", "dynamics"],
  width: ["stereo", "wide", "widen", "imager", "spread"],
  mono_below: ["mono", "bass", "width"],
  gain: ["volume", "level", "trim", "utility"],
  equalizer: ["eq", "tone", "lowcut", "highcut", "bell", "shelf", "parametric"],
  eq: ["eq", "tone", "bass", "treble", "shelf"],
  eq_peak: ["eq", "bell", "peak", "boost", "cut"],
  tilt: ["eq", "tone", "brighter", "darker"],
  drive: ["distortion", "dirt", "grit", "warmth"],
  saturate: ["distortion", "tape", "warmth"],
  exciter: ["air", "brighter", "presence"],
  wavefold: ["distortion"],
  bitcrush: ["distortion", "lofi", "crusher"],
  chorus: ["width", "modulation"],
  doubler: ["width", "double"],
  tremolo: ["modulation"],
  vibrato: ["modulation", "pitch"],
  flanger: ["modulation"],
  phaser: ["modulation"],
  delay: ["echo"],
  reverb: ["verb", "room", "hall", "space", "ambience"],
};

/** The effects a query finds, best first. An empty query keeps the order. */
export function rankEffects(query: string, defs: readonly EffectDef[]): EffectDef[] {
  return rankSearch(query, defs, (def) => ({
    name: def.label,
    words: [def.kind, ...(EVERYDAY_WORDS[def.kind] ?? []), def.category ?? ""],
    text: [def.description ?? ""],
  }), EVERYDAY_PHRASES);
}

/** A line the picker shows above the results when the query asks for
 *  something that no effect does here, such as a sidechain. */
export function effectSearchHint(query: string): string | null {
  if (/\b(side[\s-]?chain|duck(ing)?|pump(ing)?)\b/i.test(query)) {
    return "To turn this track down while another one plays, use + Duck in the Output part.";
  }
  return null;
}
