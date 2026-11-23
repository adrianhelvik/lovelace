// Which notes suit a sound: the rows the note editor opens at, and whether the
// sound is one drum hit that needs one row instead of a keyboard.

import drumLanes from "./drumLanes.json";
import { padLabel, parseKit } from "./kit";
import { INSTRUMENT_PRESETS } from "./presets";
import type { Note } from "./types";

export type SoundRange =
  /** One drum sound, like a kick or a hat. It is written at one pitch. */
  | { kind: "drum hit"; name: string; pitch: number }
  /** A drum kit: each pitch plays a different drum. A kit made of sounds
   *  lists its pads, in pitch order. The built-in kit has none. */
  | { kind: "kit"; pads?: KitRow[] }
  /** A sound played across the keyboard, best between `low` and `high`. */
  | { kind: "notes"; low: number; high: number };

/** One pad of a kit, as the note editor shows it: a row with a name. */
export interface KitRow {
  pitch: number;
  name: string;
}

const lanePitch = (name: string) => drumLanes.find((lane) => lane.name === name)!.pitch;

/** Words in a sound's name that mark it as one drum, with the kit row it is
 *  written on. The first match wins, so "open hat" comes before "hat". */
const DRUM_WORDS: Array<[RegExp, number]> = [
  [/\bkick|\bbass ?drum/i, lanePitch("Kick")],
  [/\bsnare/i, lanePitch("Snare")],
  [/\bclap|\bsnap/i, lanePitch("Clap")],
  // The drum view has no lane for these. They go on their General MIDI rows.
  [/\brim/i, 37],
  [/\bcowbell/i, 56],
  [/\bshaker|\bmaracas/i, 70],
  [/\bopen ?hat|\bhat ?open/i, lanePitch("OpHat")],
  [/\b(hi-?)?hat|\bhh\b/i, lanePitch("ClHat")],
  [/\btom\b/i, lanePitch("LoTom")],
  [/\bcrash/i, lanePitch("Crash")],
  [/\bride\b/i, lanePitch("Ride")],
];

/** Rows that suit each catalogue category, as MIDI pitches (C1 = 24, C4 = 60). */
const CATEGORY_RANGES: Record<string, { low: number; high: number }> = {
  Bass: { low: 24, high: 48 },
  Lead: { low: 60, high: 84 },
  Bells: { low: 72, high: 96 },
};
const DEFAULT_RANGE = { low: 48, high: 72 };

/** Name without a trailing copy number: "Synth Kick 2" → "Synth Kick". */
const baseName = (name: string) => name.trim().replace(/\s+\d+$/, "");

/** What the sound catalogue says about a sound. The catalogue entry is found by
 *  the sound's expression, else by its name. A sound the catalogue lacks is
 *  judged by the words in its name. */
export function soundRange(sound: { name?: string; expression?: string }): SoundRange {
  const expression = sound.expression?.trim() ?? "";
  if (expression.startsWith("drum_kit(")) return { kind: "kit" };
  const kit = parseKit(expression);
  if (kit) return { kind: "kit", pads: kit.pads.map((pad) => ({ pitch: pad.pitch, name: padLabel(pad) })) };
  const name = baseName(sound.name ?? "");
  const preset =
    INSTRUMENT_PRESETS.find((p) => expression !== "" && p.expression.trim() === expression) ??
    INSTRUMENT_PRESETS.find((p) => name !== "" && p.name.toLowerCase() === name.toLowerCase());
  const label = preset?.name ?? name;
  const drumsByCategory = preset?.category === "Synth Drums";
  if (drumsByCategory || !preset) {
    const drum = DRUM_WORDS.find(([words]) => words.test(label));
    if (drum) return { kind: "drum hit", name: label, pitch: drum[1] };
  }
  const category = preset?.category ?? (/\b(sub|bass)\b/i.test(name) ? "Bass" : /\blead\b/i.test(name) ? "Lead" : "");
  return { kind: "notes", ...(CATEGORY_RANGES[category] ?? DEFAULT_RANGE) };
}

/** The pitch the note editor centres on when it opens. Notes win, so a phrase
 *  with notes opens on them. An empty phrase opens on its sound's rows. */
export function openingPitch(notes: readonly Note[], range: SoundRange, kitFocusPitch: number): number {
  if (notes.length > 0) return Math.round(notes.reduce((sum, n) => sum + n.pitch, 0) / notes.length);
  if (range.kind === "drum hit") return range.pitch;
  if (range.kind === "kit") return range.pads?.[0]?.pitch ?? kitFocusPitch;
  return Math.round((range.low + range.high) / 2);
}
