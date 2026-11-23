// What a bus does to the tracks that feed it, in a form the track header and
// the mixer can show. A track reaches a bus in two ways: the bus lists the
// track as an input, or the track has a send to the bus.

import { effectLabel } from "./effects";
import type { Bus, Duck, EffectSpec, MasterMixEntry, Session, Track } from "./types";
import { duckEndLabel } from "./trackDucks";
import { formatDb, gainToDb } from "./units";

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

/** The quietest bus level the fader writes, in dB. The song text needs a
 *  number, so a fader at the bottom writes this level and not minus infinity. */
export const BUS_FLOOR_DB = -96;

/** A bus level in dB as the linear gain a fader shows. The floor is silence. */
export function busFaderGain(levelDb: number): number {
  return levelDb <= BUS_FLOOR_DB ? 0 : 10 ** (levelDb / 20);
}

/** A fader position as a bus level in dB, rounded to 0.1 dB so the song text
 *  stays short. A fader at the bottom gives the floor. */
export function busLevelFromFaderGain(gain: number): number {
  const db = gainToDb(gain);
  if (db <= BUS_FLOOR_DB) return BUS_FLOOR_DB;
  const rounded = Math.round(db * 10) / 10;
  return rounded === 0 ? 0 : rounded;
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

/** Plain sentences that say what a bus does to a track that feeds it. A
 *  track that only sends to the bus keeps its own path and sends a copy. A
 *  duck end that is a track is said by the track's name. */
export function busRouteDescription(bus: Bus, ducks: readonly Duck[], tracks: readonly Track[] = [], viaSend = false): string {
  const lines = [viaSend ? `This track keeps its own path and sends a copy to ${bus.name}.` : `This track plays through ${bus.name}.`];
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

/** The master mix with `busName` at `gainDb`. A bus without an entry gets one. */
export function withBusLevel(masterMix: readonly MasterMixEntry[], busName: string, gainDb: number): MasterMixEntry[] {
  return masterMix.some((entry) => entry.bus === busName)
    ? masterMix.map((entry) => (entry.bus === busName ? { ...entry, gain_db: gainDb } : entry))
    : [...masterMix, { bus: busName, gain_db: gainDb }];
}

/** The session with bus `busId` playing `effects`. An edited bus is written
 *  from its fields from then on. */
export function withBusEffects(session: Session, busId: number, effects: EffectSpec[]): Session {
  return {
    ...session,
    buses: (session.buses ?? []).map((bus) => (bus.id === busId ? { ...bus, effects, modified: true } : bus)),
  };
}

/** A new, empty bus for `buses`: the next free id and a name such as
 *  "Bus3". The number is the id, or the next one no other bus is called. */
export function newBus(buses: readonly Bus[]): Bus {
  const id = buses.reduce((max, bus) => Math.max(max, bus.id), 0) + 1;
  let number = id;
  while (buses.some((bus) => bus.name === `Bus${number}`)) number += 1;
  return { id, name: `Bus${number}`, inputs: [], effects: [], modified: true };
}

/** Words the `.lace` language keeps for itself. */
const LACE_KEYWORDS = new Set([
  "fn", "let", "var", "const", "ctx", "type", "match", "if", "else", "for", "while", "in",
  "return", "break", "continue", "import", "export", "from", "as", "synth", "instrument",
  "effect", "track", "pattern", "drums", "section", "song", "piece", "layer", "bus", "master",
  "node", "mod", "audio", "sample", "duck", "true", "false", "none", "and", "or", "not",
  "with", "at", "plays", "over", "out",
]);

/** The bus name for what the user typed, or null when no name fits. The song
 *  text writes a bus name as one bare word, so spaces become underscores and
 *  other signs are dropped. A name cannot start with a digit, be a word of the
 *  language, look like a note ("A4") or look like a track ("t_3"). */
export function busNameFromText(text: string): string | null {
  const name = text.replace(/[^\p{L}\p{N}_\s]/gu, "").trim().replace(/\s+/g, "_");
  if (!name || !/^[\p{L}_]/u.test(name)) return null;
  if (LACE_KEYWORDS.has(name)) return null;
  if (/^[A-G][#b]?(-1|\d)$/.test(name)) return null;
  if (/^t_\d+$/.test(name)) return null;
  return name;
}

/** The session with bus `busId` called `name`. The master mix, the sends and
 *  the ducks that use the old name follow it, so no reference is left
 *  pointing at nothing. The name goes through `busNameFromText`. Returns the
 *  session unchanged when no name fits or another bus has it. */
export function renameBus(session: Session, busId: number, name: string): Session {
  const next = busNameFromText(name);
  const buses = session.buses ?? [];
  const bus = buses.find((b) => b.id === busId);
  if (!bus || !next || next === bus.name || buses.some((b) => b.name === next)) return session;
  const old = bus.name;
  return {
    ...session,
    buses: buses.map((b) => (b.id === busId ? { ...b, name: next, modified: true } : b)),
    master_mix: session.master_mix?.map((entry) => (entry.bus === old ? { ...entry, bus: next } : entry)),
    tracks: session.tracks.map((track) => track.sends?.some((send) => send.bus === old)
      ? { ...track, sends: track.sends.map((send) => (send.bus === old ? { ...send, bus: next, modified: true } : send)) }
      : track),
    ducks: session.ducks?.map((duck) => duck.trigger === old || duck.target === old
      ? { ...duck, trigger: duck.trigger === old ? next : duck.trigger, target: duck.target === old ? next : duck.target, modified: true }
      : duck),
  };
}

/** The session with track `trackId` playing through bus `busId` and no other
 *  bus input. A send from the track to that bus goes, because a track either
 *  plays through a bus or sends to it, never both. Sends to other buses stay. */
export function routeTrackToBus(session: Session, trackId: number, busId: number): Session {
  const target = session.buses?.find((bus) => bus.id === busId);
  if (!target) return session;
  return {
    ...session,
    buses: (session.buses ?? []).map((bus) => {
      const inputs = bus.inputs ?? [];
      if (bus.id === busId) return inputs.includes(trackId) ? bus : { ...bus, inputs: [...inputs, trackId], modified: true };
      return inputs.includes(trackId) ? { ...bus, inputs: inputs.filter((id) => id !== trackId), modified: true } : bus;
    }),
    tracks: session.tracks.map((track) => track.id === trackId && track.sends?.some((send) => send.bus === target.name)
      ? { ...track, sends: track.sends.filter((send) => send.bus !== target.name) }
      : track),
  };
}

/** The session with track `trackId` taken out of every bus input, so it
 *  plays straight into the master. Its sends stay: each adds a copy. */
export function routeTrackToMaster(session: Session, trackId: number): Session {
  if (!(session.buses ?? []).some((bus) => (bus.inputs ?? []).includes(trackId))) return session;
  return {
    ...session,
    buses: (session.buses ?? []).map((bus) => (bus.inputs ?? []).includes(trackId)
      ? { ...bus, inputs: (bus.inputs ?? []).filter((id) => id !== trackId), modified: true }
      : bus),
  };
}

/** True when the engine plays `track` straight into the master: no bus has
 *  it as an input. A send does not change this, because a send adds a copy
 *  and leaves the track's own path as it is. */
export function playsStraightToMaster(track: Track, buses: readonly Bus[]): boolean {
  return !buses.some((bus) => (bus.inputs ?? []).includes(track.id));
}

/** The session without bus `busId`, and a notice that says what changed.
 *  The tracks that played through the bus play into the master. The sends
 *  to it, its ducks and its master mix entry go with it, so nothing is left
 *  pointing at a bus that is gone. */
export function removeBus(session: Session, busId: number): { session: Session; notice: string } | null {
  const bus = session.buses?.find((b) => b.id === busId);
  if (!bus) return null;
  const fed = session.tracks.filter((track) => !track.is_group && (bus.inputs ?? []).includes(track.id));
  const sending = session.tracks.filter((track) => track.sends?.some((send) => send.bus === bus.name));
  const next: Session = {
    ...session,
    buses: (session.buses ?? []).filter((b) => b.id !== busId),
    master_mix: session.master_mix?.filter((entry) => entry.bus !== bus.name),
    tracks: session.tracks.map((track) => sending.includes(track)
      ? { ...track, sends: track.sends!.filter((send) => send.bus !== bus.name) }
      : track),
    ducks: session.ducks?.filter((duck) => duck.trigger !== bus.name && duck.target !== bus.name),
  };
  const names = (tracks: readonly Track[]) => listNames(tracks.map((track) => track.name));
  const parts = [`Removed bus ${bus.name}.`];
  if (fed.length > 0) parts.push(`${names(fed)} ${fed.length === 1 ? "plays" : "play"} into the master.`);
  if (sending.length > 0) parts.push(`Removed the ${sending.length === 1 ? "send" : "sends"} from ${names(sending)}.`);
  const ducks = (session.ducks?.length ?? 0) - (next.ducks?.length ?? 0);
  if (ducks > 0) parts.push(`Removed ${ducks === 1 ? "its duck" : `its ${ducks} ducks`}.`);
  return { session: next, notice: parts.join(" ") };
}

/** "Kick", "Kick and Bass", "Kick, Bass and Pad". */
function listNames(names: readonly string[]): string {
  if (names.length <= 1) return names[0] ?? "";
  return `${names.slice(0, -1).join(", ")} and ${names[names.length - 1]}`;
}
