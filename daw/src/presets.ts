import { createSignal } from "solid-js";
import { GM_KIT, printKit, type Kit } from "./kit";
import presetLibrary from "./presets.json";
import { firstOscFn, type BasicWave } from "./synthShape";

/** Drag data that carries a preset's name next to its expression
 *  (`application/x-lovelace-instrument`), so a dropped preset keeps its name. */
export const PRESET_NAME_MIME = "application/x-lovelace-instrument-name";

export interface InstrumentPreset {
  category: string;
  name: string;
  description: string;
  /** Words for the sound's character, such as "warm" or "squelchy". */
  tags?: string[];
  expression: string;
}

/** A synthesis-engine family, derived from an instrument expression's leading
 *  call. Surfaces *what kind of synth you're playing* — subtractive, FM,
 *  wavetable, physical model… — which the expression alone doesn't telegraph
 *  to non-readers of `.lace`. */
export interface SynthesisType {
  id: "subtractive" | "fm" | "wavetable" | "physical" | "vocal" | "noise" | "supersaw" | "sample" | "drum" | "kit" | "custom";
  /** Short badge text ("Subtractive", "FM", …). */
  label: string;
  /** One-line tooltip explaining the family. */
  blurb: string;
}

const SYNTHESIS_TYPES: Record<SynthesisType["id"], SynthesisType> = {
  subtractive: {
    id: "subtractive",
    label: "Subtractive",
    blurb: "Oscillator shaped by a filter and envelope — the classic analog recipe.",
  },
  fm: {
    id: "fm",
    label: "FM",
    blurb: "Frequency modulation — a modulator warps the carrier's pitch for bells, tines, and growls.",
  },
  wavetable: {
    id: "wavetable",
    label: "Wavetable",
    blurb: "Morphs through a bank of waveforms (sine → triangle → saw → square).",
  },
  physical: {
    id: "physical",
    label: "Physical",
    blurb: "Karplus-Strong plucked-string model — an excited, decaying delay line.",
  },
  vocal: {
    id: "vocal",
    label: "Vocal",
    blurb: "Glottal-pulse source through formant filters — a model of the human voice.",
  },
  noise: {
    id: "noise",
    label: "Noise",
    blurb: "Filtered noise — unpitched, so every key sounds the same. Great for percussion and air.",
  },
  supersaw: {
    id: "supersaw",
    label: "Supersaw",
    blurb: "A stack of detuned saws — the wide trance/EDM lead engine.",
  },
  sample: {
    id: "sample",
    label: "Sample",
    blurb: "Plays an audio file.",
  },
  drum: {
    id: "drum",
    label: "Drum",
    blurb: "A drum-machine voice. Each hit plays to its natural end.",
  },
  kit: {
    id: "kit",
    label: "Kit",
    blurb: "Pads on rows. Each row plays a sound of its own, so one phrase plays a whole beat.",
  },
  custom: {
    id: "custom",
    label: "Custom",
    blurb: "A hand-written Lovelace chain.",
  },
};

/** Classify an instrument expression by its leading call. */
export function synthesisType(expression: string): SynthesisType {
  if (/^\s*kit\s*\{/.test(expression)) return SYNTHESIS_TYPES.kit;
  const m = /^\s*([a-z_][a-z0-9_]*)\s*\(/.exec(expression.trim());
  // A layered sound, such as `mix(sine(@pitch), saw(@pitch) -> …)`, is the
  // kind its first layer is.
  if (m?.[1] === "mix") return synthesisType(expression.trim().slice(m[0].length));
  switch (m?.[1]) {
    case "drum_kit":
      return SYNTHESIS_TYPES.kit;
    case "kick":
    case "snare":
    case "clap":
    case "hat":
    case "tom":
    case "crash":
    case "ride":
      return SYNTHESIS_TYPES.drum;
    case "fm":
      return SYNTHESIS_TYPES.fm;
    case "wavetable":
    case "wavetable_mod":
    case "wavetable_file":
    case "morph_env":
    case "morph_vel":
      return SYNTHESIS_TYPES.wavetable;
    case "pluck":
      return SYNTHESIS_TYPES.physical;
    case "glottal":
      return SYNTHESIS_TYPES.vocal;
    case "noise":
      return SYNTHESIS_TYPES.noise;
    case "supersaw":
      return SYNTHESIS_TYPES.supersaw;
    case "file":
      return SYNTHESIS_TYPES.sample;
    case "sine":
    case "saw":
    case "square":
    case "triangle":
    case "tri":
      return SYNTHESIS_TYPES.subtractive;
    default:
      return SYNTHESIS_TYPES.custom;
  }
}

// Curated to be *distinct*: one preset per sound, honest names (an "FM Bass"
// contains fm()), and the engine's full breadth on display — subtractive,
// FM, wavetable, physical-model, vocal, and noise synthesis all surface here.
//
// The list lives in presets.json so that a Rust test in daw/src-tauri can
// render every preset through the engine. Each preset sets its level with an
// `amp(…)` stage just before its `adsr`. The levels bring one held note of
// each preset to about the same loudness.
const LIBRARY_PRESETS: InstrumentPreset[] = presetLibrary.instruments;

type LibraryPad = { pitch: number; name: string; preset: string; levelDb?: number };

/** A kit whose pads play sounds of the library, each on its General MIDI
 *  row. */
function kitFromLibrary(kitName: string, pads: readonly LibraryPad[]): Kit {
  return {
    pads: pads.map(({ pitch, name, preset, levelDb }) => {
      const sound = LIBRARY_PRESETS.find((p) => p.name === preset);
      if (!sound) throw new Error(`The ${kitName} uses "${preset}", which the sound library does not have.`);
      return { pitch, name, sound: sound.expression, levelDb: levelDb ?? 0, pan: 0 };
    }),
  };
}

/** The kit the "Drum kit" entry makes: the library's own kick, snare, clap
 *  and hats. The pads play louder than the library's drums alone, so that a
 *  first beat sits at the level of a first bassline. A test in
 *  daw/src-tauri/src/presets.rs measures both. */
export const STARTER_KIT: Kit = kitFromLibrary("starter kit", presetLibrary.starterKit);

/** A harder kit for club and hip hop beats, at the starter kit's level. */
export const PUNCH_KIT: Kit = kitFromLibrary("punch kit", presetLibrary.punchKit);

/** The kits the sound picker offers at the top of the drums. */
export const KIT_PRESETS: InstrumentPreset[] = [
  {
    category: "Synth Drums",
    name: "Drum kit",
    description: "Kick, snare, clap and two hats in one sound. Click a beat into its rows.",
    expression: printKit(STARTER_KIT),
  },
  {
    category: "Synth Drums",
    name: "Punch kit",
    description: "A hard kick, a fat snare, snaps, trap hats, rim, cowbell and shaker.",
    expression: printKit(PUNCH_KIT),
  },
  {
    category: "Synth Drums",
    name: "GM drum kit",
    description: "Eleven drums on the General MIDI rows, with toms and cymbals.",
    expression: printKit(GM_KIT),
  },
];

/** The library, with the kits first among the drums. */
export const INSTRUMENT_PRESETS: InstrumentPreset[] = (() => {
  const firstDrum = LIBRARY_PRESETS.findIndex((p) => p.category === "Synth Drums");
  const at = firstDrum < 0 ? LIBRARY_PRESETS.length : firstDrum;
  return [...LIBRARY_PRESETS.slice(0, at), ...KIT_PRESETS, ...LIBRARY_PRESETS.slice(at)];
})();

/** The sounds a new instrument track takes in turn. */
export const DEFAULT_INSTRUMENTS: readonly string[] = presetLibrary.newTrackInstruments;

export const PRESET_CATEGORIES = Array.from(
  new Set(INSTRUMENT_PRESETS.map((p) => p.category)),
);

// User-defined presets — saved from the track header context menu's
// "Save sound as preset…" action. Persisted to localStorage so they
// survive reloads. The "User" category sorts above the built-ins in the
// browser sidebar.
const USER_PRESETS_KEY = "lovelace-daw:user-presets:v1";
export const USER_CATEGORY = "User";
/** The heading the sound picker shows above the presets a person saved. */
export const YOUR_SOUNDS = "Your sounds";

export function loadUserPresets(): InstrumentPreset[] {
  try {
    const raw = window.localStorage?.getItem(USER_PRESETS_KEY);
    if (!raw) return [];
    const parsed = JSON.parse(raw) as unknown;
    if (!Array.isArray(parsed)) return [];
    return parsed.filter(
      (p): p is InstrumentPreset =>
        !!p &&
        typeof (p as InstrumentPreset).name === "string" &&
        typeof (p as InstrumentPreset).expression === "string" &&
        typeof (p as InstrumentPreset).category === "string" &&
        typeof (p as InstrumentPreset).description === "string",
    );
  } catch {
    return [];
  }
}

export function saveUserPresets(presets: InstrumentPreset[]): void {
  try {
    window.localStorage?.setItem(USER_PRESETS_KEY, JSON.stringify(presets));
  } catch {
    // Quota / unavailable — drop silently.
  }
}

/** The name a preset saved as `name` gets. */
const userPresetName = (name: string) => name.trim() || "Untitled";

/** Add a preset under the "User" category (or replace one with the same
 *  name). Returns the updated list so callers can refresh their state. */
export function addUserPreset(name: string, expression: string, description: string): InstrumentPreset[] {
  const trimmed = userPresetName(name);
  const existing = userPresetList();
  const next = existing.filter((p) => p.name !== trimmed);
  next.unshift({
    category: USER_CATEGORY,
    name: trimmed,
    description: description.trim() || expression,
    expression,
  });
  saveUserPresets(next);
  setUserPresetList(next);
  return next;
}

export function removeUserPreset(name: string): InstrumentPreset[] {
  const next = userPresetList().filter((p) => p.name !== name);
  saveUserPresets(next);
  setUserPresetList(next);
  return next;
}

/** The presets a person saved, newest first. Every picker reads this list,
 *  so a sound saved in one place shows in all of them at once. */
const [userPresetList, setUserPresetList] = createSignal<InstrumentPreset[]>(typeof window === "undefined" ? [] : loadUserPresets());
export { userPresetList };

/** Save `expression` as a preset called `name`, and return the notice that
 *  says where to find it. */
export function saveSoundAsPreset(name: string, expression: string): string {
  addUserPreset(name, expression, "");
  return `Saved \u201c${userPresetName(name)}\u201d. Find it under ${YOUR_SOUNDS} in the sound picker.`;
}

// Favourite-preset names (by preset.name). Surfaced in a pinned "Favorites"
// category at the very top of the browser, before User.
export const FAV_CATEGORY = "Favorites";
const FAVORITES_KEY = "lovelace-daw:preset-favorites:v1";

export function loadFavorites(): ReadonlySet<string> {
  try {
    const raw = window.localStorage?.getItem(FAVORITES_KEY);
    if (!raw) return new Set();
    const parsed = JSON.parse(raw) as unknown;
    if (!Array.isArray(parsed)) return new Set();
    return new Set(parsed.filter((s): s is string => typeof s === "string"));
  } catch {
    return new Set();
  }
}

export function saveFavorites(favs: ReadonlySet<string>): void {
  try {
    window.localStorage?.setItem(FAVORITES_KEY, JSON.stringify([...favs]));
  } catch {
    // Quota / unavailable — silent.
  }
}

export function toggleFavorite(current: ReadonlySet<string>, name: string): Set<string> {
  const next = new Set(current);
  if (next.has(name)) next.delete(name);
  else next.add(name);
  saveFavorites(next);
  return next;
}

/** The picture on a sound's tile in the picker: the wave of a plain
 *  oscillator, a drum for a kit or a drum voice, and two letters for the
 *  rest, such as "FM". */
export type PresetTileIcon = { kind: "wave"; wave: BasicWave } | { kind: "drum" } | { kind: "text"; text: string };

export function presetTileIcon(expression: string): PresetTileIcon {
  const family = synthesisType(expression);
  if (family.id === "kit" || family.id === "drum") return { kind: "drum" };
  const wave = firstOscFn(expression);
  if (wave) return { kind: "wave", wave };
  return { kind: "text", text: family.id === "supersaw" ? "7×" : family.label.slice(0, 2).toUpperCase() };
}
