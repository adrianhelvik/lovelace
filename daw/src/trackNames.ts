// Names for tracks. Every creation path (add track, insert track, drums,
// audio, sample, placing a phrase in a song, file import) uses `newTrackName`,
// so a new track is called after its sound and numbered: "Piano 1", "Piano 2".
// A track keeps that name until its sound changes. Then `followSoundNames`
// names it after the new sound, unless the person gave it a name.

import { pluginInstrumentPresets } from "./plugins";
import { INSTRUMENT_PRESETS, loadUserPresets } from "./presets";
import { firstOscFn } from "./synthShape";
import type { Session, Track } from "./types";

const titleCase = (text: string) => text.trim().replace(/(^|\s)(\S)/g, (_, space: string, first: string) => space + first.toUpperCase());

/** A track name for `sound` that no track in `tracks` has: the sound as the
 *  sound list writes it and the lowest free number. The number counts tracks
 *  of the same sound, not the track's position, so moving tracks never
 *  renames them. */
export function newTrackName(tracks: readonly { name: string }[], sound: string): string {
  const base = sound.trim() || "Track";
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
    const path = (sample[1] ?? "").replace(/\\\\/g, "\\");
    const file = path.slice(Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\")) + 1);
    return file.replace(/\.[^.]+$/, "") || "Sample";
  }
  const preset = [...loadUserPresets(), ...pluginInstrumentPresets(), ...INSTRUMENT_PRESETS]
    .find((item) => item.expression === expression);
  if (preset) return preset.name;
  const wave = firstOscFn(trimmed);
  return wave ? titleCase(wave) : "Synth";
}

/** The name of the sound `track` plays: the shared sound of its phrases, or
 *  its own sound. Null when its phrases play more than one sound. */
export function trackSoundName(session: Session, track: Track): string | null {
  const ids = new Set(track.clips.flatMap((clip) => {
    const phrase = clip.pattern_id == null ? undefined : session.patterns?.find((p) => p.id === clip.pattern_id);
    return phrase?.instrument_id == null ? [] : [phrase.instrument_id];
  }));
  if (ids.size > 1) return null;
  if (ids.size === 1) return session.instruments?.find((i) => i.id === [...ids][0])?.name ?? null;
  return track.instrument ? soundName(track.instrument) : null;
}

/** True when the sound `track` plays has a name a person picked: a shared
 *  sound, a preset or a sample file. A track's own edited sound has only its
 *  oscillator's name, which is no pick. */
function soundHasPickedName(session: Session, track: Track): boolean {
  const shared = track.clips.some((clip) => {
    const phrase = clip.pattern_id == null ? undefined : session.patterns?.find((p) => p.id === clip.pattern_id);
    return phrase?.instrument_id != null;
  });
  if (shared) return true;
  const expression = track.instrument?.trim() ?? "";
  if (expression.startsWith("drum_kit(") || /^file\(/.test(expression)) return true;
  return [...loadUserPresets(), ...pluginInstrumentPresets(), ...INSTRUMENT_PRESETS].some((item) => item.expression === track.instrument);
}

const escapeRegExp = (text: string) => text.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");

/** True when `name` is a name `newTrackName` gives a track of `sound`, in any
 *  case, so a track the person never renamed is known by its name. */
export function isSoundTrackName(name: string, sound: string): boolean {
  return new RegExp(`^${escapeRegExp(sound.trim())}( \\d+)?$`, "i").test(name.trim());
}

/** `after` with each track the person has not renamed named after its new
 *  sound, when its sound changed since `before`. Returns `after` itself when
 *  no name changes. */
export function followSoundNames(before: Session, after: Session): Session {
  if (before.tracks === after.tracks && before.instruments === after.instruments && before.patterns === after.patterns) return after;
  let changed = false;
  const tracks = after.tracks.map((track) => {
    if (track.is_group) return track;
    const old = before.tracks.find((t) => t.id === track.id);
    if (!old || old.name !== track.name) return track;
    const was = trackSoundName(before, old);
    const now = trackSoundName(after, track);
    if (!was || !now || was === now || !isSoundTrackName(track.name, was)) return track;
    // Editing a sound never renames it. Only a sound picked by its name, such
    // as a preset or a sample, gives the track a new name.
    if (!soundHasPickedName(after, track)) return track;
    changed = true;
    return { ...track, name: newTrackName(after.tracks.filter((t) => t.id !== track.id), now) };
  });
  return changed ? { ...after, tracks } : after;
}
