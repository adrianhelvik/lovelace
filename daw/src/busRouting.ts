// What a bus does to the tracks that feed it, in a form the track header and
// the mixer can show. A track reaches a bus in two ways: the bus lists the
// track as an input, or the track has a send to the bus.

import { effectLabel } from "./effects";
import type { Bus, Duck, EffectSpec, MasterMixEntry, Track } from "./types";
import { duckEndLabel } from "./trackDucks";
import { formatDb } from "./units";

/** The buses that a track's sound passes through, in bus order. */
export function busesFedBy(track: Track, buses: readonly Bus[]): Bus[] {
  const sendTargets = new Set((track.sends ?? []).map((send) => send.bus));
  return buses.filter((bus) => (bus.inputs ?? []).includes(track.id) || sendTargets.has(bus.name));
}

/** The tracks that feed a bus, in track order. */
export function tracksFeeding(bus: Bus, tracks: readonly Track[]): Track[] {
  return tracks.filter((track) => !track.is_group && busesFedBy(track, [bus]).length > 0);
}

/** The ducks that lower this bus or track. */
export function ducksOn(name: string, ducks: readonly Duck[]): Duck[] {
  return ducks.filter((duck) => duck.target === name);
}

/** The ducks that this bus or track drives. */
export function ducksFrom(name: string, ducks: readonly Duck[]): Duck[] {
  return ducks.filter((duck) => duck.trigger === name);
}

/** The number of effects that are switched on. */
export function activeEffectCount(effects: readonly EffectSpec[] | undefined): number {
  return (effects ?? []).filter((effect) => effect.enabled !== false).length;
}

/** The bus level in the master mix. A bus that has no entry plays at 0 dB. */
export function busLevelDb(bus: Bus, masterMix: readonly MasterMixEntry[] | undefined): number {
  return masterMix?.find((entry) => entry.bus === bus.name)?.gain_db ?? 0;
}

/** "Low-pass filter, Chorus (off), Reverb". */
export function effectList(effects: readonly EffectSpec[] | undefined): string {
  return (effects ?? [])
    .map((effect) => `${effectLabel(effect.kind)}${effect.enabled === false ? " (off)" : ""}`)
    .join(", ");
}

/** The chip label: "→ pad_bus" or "→ pad_bus · 3 fx". */
export function busChipLabel(bus: Bus): string {
  const count = activeEffectCount(bus.effects);
  return count > 0 ? `→ ${bus.name} · ${count} fx` : `→ ${bus.name}`;
}

/** Plain sentences that say what a bus does to a track that feeds it. A duck
 *  end that is a track is said by the track's name. */
export function busRouteDescription(bus: Bus, ducks: readonly Duck[], tracks: readonly Track[] = []): string {
  const lines = [`This track plays through ${bus.name}.`];
  const effects = effectList(bus.effects);
  lines.push(effects ? `Effects on ${bus.name}: ${effects}.` : `${bus.name} has no effects.`);
  for (const duck of ducksOn(bus.name, ducks)) {
    lines.push(`${duckEndLabel(duck.trigger, tracks)} ducks ${bus.name} by ${formatDb(duck.amount_db)} when it plays.`);
  }
  for (const duck of ducksFrom(bus.name, ducks)) {
    lines.push(`${bus.name} ducks ${duckEndLabel(duck.target, tracks)} by ${formatDb(duck.amount_db)}.`);
  }
  lines.push("Click to open its effects.");
  return lines.join("\n");
}
