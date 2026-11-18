// Names for new tracks. Every creation path (add track, insert track, drums,
// audio, sample, placing a phrase in a song, file import) uses `newTrackName`,
// so a new track is called after its sound and numbered: "Piano 1", "Piano 2".
// Existing tracks keep the name they were saved with.

import { pluginInstrumentPresets } from "./plugins";
import { INSTRUMENT_PRESETS, loadUserPresets } from "./presets";
import { firstOscFn } from "./synthShape";

const titleCase = (text: string) => text.trim().replace(/(^|\s)(\S)/g, (_, space: string, first: string) => space + first.toUpperCase());

/** A track name for `sound` that no track in `tracks` has: the sound in title
 *  case and the lowest free number. The number counts tracks of the same sound,
 *  not the track's position, so moving tracks never renames them. */
export function newTrackName(tracks: readonly { name: string }[], sound: string): string {
  const base = titleCase(sound) || "Track";
  const taken = new Set(tracks.map(({ name }) => name.trim().toLowerCase()));
  let n = 1;
  while (taken.has(`${base} ${n}`.toLowerCase())) n++;
  return `${base} ${n}`;
}

/** The name a user knows a sound by: its preset, its sample file, or its
 *  oscillator. */
export function soundName(expression: string): string {
  const trimmed = expression.trim();
  if (trimmed.startsWith("drum_kit(")) return "Drums";
  const sample = /^file\("((?:[^"\\]|\\.)*)"\)/.exec(trimmed);
  if (sample) {
    const path = sample[1]!.replace(/\\\\/g, "\\");
    const file = path.slice(Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\")) + 1);
    return file.replace(/\.[^.]+$/, "") || "Sample";
  }
  const preset = [...loadUserPresets(), ...pluginInstrumentPresets(), ...INSTRUMENT_PRESETS]
    .find((item) => item.expression === expression);
  if (preset) return preset.name;
  const wave = firstOscFn(trimmed);
  return wave ? titleCase(wave) : "Synth";
}
