import { rankSearch } from "./soundSearch";
import { YOUR_SOUNDS, synthesisType, type InstrumentPreset, type SynthesisType } from "./presets";

/** The instrument a sound is built on, as the sound picker lists it. Close
 *  engines share one entry: a kit and a drum voice are both "Drum machine". */
export function engineOf(expression: string): string {
  return ENGINE_NAMES[synthesisType(expression).id];
}

const ENGINE_NAMES: Record<SynthesisType["id"], string> = {
  subtractive: "Analog",
  supersaw: "Supersaw",
  fm: "FM",
  wavetable: "Wavetable",
  physical: "Plucked string",
  vocal: "Voice",
  noise: "Noise",
  drum: "Drum machine",
  kit: "Drum machine",
  sample: "Sampler",
  custom: "Custom",
};

/** Categories that say where a sound comes from, not what kind it is. The
 *  picker lists them under "Yours". */
export const SOURCE_CATEGORIES = new Set(["Plugins", YOUR_SOUNDS]);

/** The name a category has in the picker. */
export function kindLabel(category: string): string {
  return category === "Synth Drums" ? "Drums" : category;
}

/** What the picker shows: everything, one kind of sound, one engine, or one
 *  of the person's own lists. A kind and an engine combine. */
export interface PickerFilter {
  kind: string | null;
  engine: string | null;
  own: "favourites" | "recent" | "plugins" | "saved" | null;
}

export const NO_FILTER: PickerFilter = { kind: null, engine: null, own: null };

/** The sounds `filter` and `query` let through, the best search match first.
 *  Recent sounds keep the order they were used in. */
export function pickerResults(
  sounds: readonly InstrumentPreset[],
  filter: PickerFilter,
  query: string,
  own: { favourites: ReadonlySet<string>; recent: readonly string[] },
): InstrumentPreset[] {
  let shown = sounds.filter((sound) =>
    (filter.kind == null || sound.category === filter.kind) &&
    (filter.engine == null || engineOf(sound.expression) === filter.engine) &&
    (filter.own !== "favourites" || own.favourites.has(sound.name)) &&
    (filter.own !== "plugins" || sound.category === "Plugins") &&
    (filter.own !== "saved" || sound.category === YOUR_SOUNDS));
  if (filter.own === "recent") {
    shown = own.recent.map((name) => shown.find((sound) => sound.name === name)).filter((sound): sound is InstrumentPreset => !!sound);
  }
  return rankSearch(query, shown, (sound) => ({
    name: sound.name,
    words: [kindLabel(sound.category), engineOf(sound.expression), ...(sound.tags ?? [])],
    text: [sound.description],
  }));
}

/** The sounds in groups of one kind, in the order the kinds first appear. */
export function groupByKind(sounds: readonly InstrumentPreset[]): { kind: string; sounds: InstrumentPreset[] }[] {
  const groups = new Map<string, InstrumentPreset[]>();
  for (const sound of sounds) {
    const group = groups.get(sound.category) ?? [];
    group.push(sound);
    groups.set(sound.category, group);
  }
  return [...groups].map(([kind, list]) => ({ kind, sounds: list }));
}

const RECENT_KEY = "lovelace-daw:recent-sounds:v1";
const RECENT_MAX = 8;

/** The names of the sounds picked last, the latest first. */
export function loadRecentSounds(): string[] {
  try {
    const parsed = JSON.parse(window.localStorage?.getItem(RECENT_KEY) ?? "[]") as unknown;
    return Array.isArray(parsed) ? parsed.filter((name): name is string => typeof name === "string").slice(0, RECENT_MAX) : [];
  } catch {
    return [];
  }
}

/** Puts `name` first in the recently used sounds, and returns the list. */
export function rememberRecentSound(name: string): string[] {
  const next = [name, ...loadRecentSounds().filter((other) => other !== name)].slice(0, RECENT_MAX);
  try {
    window.localStorage?.setItem(RECENT_KEY, JSON.stringify(next));
  } catch {
    // Storage is full or off. The list is a convenience.
  }
  return next;
}
