// A song's signal path as boxes and cables, read from the session alone.
//
// Each track is one row: its sound, the sound's own effects, the track's
// effects and its fader. The fader feeds the buses the track plays through
// and the buses it sends to. A track that reaches no bus plays straight into
// the master. Each bus is a row: the bus itself, then its effects. The master
// is the last row: the mix of everything, the master effects, the output.
// Ducks are dashed cables from the end that triggers them to the end they
// lower.
//
// The rules follow the engine. A track that is a bus input reaches the master
// only through that bus. A send adds a copy into a bus and leaves the track's
// own path as it is. Every bus with something feeding it reaches the master
// at its master-mix level, 0 dB when it has no entry.

import { EQUALIZER_KIND, equalizerSummary } from "./equalizer";
import { busLevelDb, playsStraightToMaster } from "./busRouting";
import { single } from "./lists";
import { effectDef } from "./effects";
import { readSoundExpressionEffects } from "./soundExpressionEffects";
import { parseChain } from "./synthShape";
import { delayBeats, noteLengthOfBeats } from "./timeEffects";
import { trackOfDuckEnd } from "./trackDucks";
import { soundName } from "./trackNames";
import type { Bus, EffectSpec, Session, Track } from "./types";
import { formatDecimal } from "./units";

/** Whose effect chain an effect sits in. A sound owns the effects inside its
 *  expression after the envelope. They play once on the sum of the notes and
 *  travel with the sound. */
export type EffectOwner =
  | { kind: "sound"; trackId: number }
  | { kind: "track"; trackId: number }
  | { kind: "bus"; busId: number }
  | { kind: "master" };

/** A place in an effect chain: before the effect at `index`, or at the end
 *  when `index` is the chain length. */
export interface EffectSlot { owner: EffectOwner; index: number }

/** One sound a track plays. A track whose phrases use several sounds has
 *  several. */
export interface SoundRef {
  name: string;
  /** The synth expression. Undefined for an audio file. */
  expression?: string;
  /** The shared sound's id, when the sound is one of the project's sounds. */
  instrumentId?: number;
}

/** Why an effect does not change the sound: switched off itself, or its
 *  whole chain is bypassed. */
export type Bypass = "off" | "chain" | null;

interface BoxBase { id: string; rowId: string }
export type PatchBox =
  /** `otherUses` counts the phrases outside this track that play the same
   *  shared sound. An edit of the sound changes them too. */
  | BoxBase & { kind: "sound"; trackId: number; sounds: SoundRef[]; otherUses: number }
  | BoxBase & { kind: "effect"; owner: EffectOwner; index: number; effect: EffectSpec; bypass: Bypass }
  | BoxBase & { kind: "fader"; trackId: number }
  | BoxBase & { kind: "bus"; busId: number; name: string; levelDb: number; fed: boolean }
  | BoxBase & { kind: "mix" }
  | BoxBase & { kind: "output" };

export type PatchBoxKind = PatchBox["kind"];

interface CableBase {
  id: string;
  from: string;
  to: string;
  /** False when nothing audible flows through the cable, such as the cable
   *  of a muted track or of a bus that nothing feeds. */
  audible: boolean;
}
export type PatchCable =
  /** The signal from one box to the next in a row. `insert` is the place a
   *  new effect goes when it is dropped on this cable. */
  | CableBase & { kind: "chain"; insert?: EffectSlot }
  /** A fader into a bus or the master, or a bus into the master. */
  | CableBase & { kind: "route"; trackId?: number; busId?: number; levelDb?: number; insert?: EffectSlot }
  /** A track's send into a bus, at the level the engine plays it. */
  | CableBase & { kind: "send"; trackId: number; sendIndex: number; levelDb: number }
  /** A duck: `from` triggers it, `to` gets quieter. */
  | CableBase & { kind: "duck"; duckIndex: number; amountDb: number };

export interface PatchRow {
  id: string;
  kind: "track" | "bus" | "master";
  trackId?: number;
  busId?: number;
  /** The row's boxes, left to right. */
  boxIds: string[];
  /** The boxes inside the sound's outline: the sound and its own effects. */
  soundBoxIds: string[];
  /** The folder the track belongs to, for its label. */
  groupName?: string;
}

export interface PatchGraph {
  rows: PatchRow[];
  boxes: Map<string, PatchBox>;
  cables: PatchCable[];
  /** References the engine cannot follow, in words. */
  problems: string[];
}

export const trackRowId = (trackId: number) => `track:${trackId}`;
export const busRowId = (busId: number) => `bus:${busId}`;
export const MASTER_ROW_ID = "master";
export const soundBoxId = (trackId: number) => `track:${trackId}:sound`;
export const soundEffectBoxId = (trackId: number, index: number) => `track:${trackId}:sfx:${index}`;
export const faderBoxId = (trackId: number) => `track:${trackId}:fader`;
export const busBoxId = (busId: number) => `bus:${busId}:bus`;
export const MIX_BOX_ID = "master:mix";
export const OUTPUT_BOX_ID = "master:out";

export function effectBoxId(owner: EffectOwner, index: number): string {
  switch (owner.kind) {
    case "sound": return soundEffectBoxId(owner.trackId, index);
    case "track": return `track:${owner.trackId}:fx:${index}`;
    case "bus": return `bus:${owner.busId}:fx:${index}`;
    case "master": return `master:fx:${index}`;
  }
}

export function sameOwner(a: EffectOwner, b: EffectOwner): boolean {
  if (a.kind !== b.kind) return false;
  if (a.kind === "track" || a.kind === "sound") return a.trackId === (b as typeof a).trackId;
  if (a.kind === "bus") return a.busId === (b as typeof a).busId;
  return true;
}

/** The effects the engine runs for `track`: its shared chain when it uses
 *  one, else its own list. */
export function trackEffects(session: Session, track: Track): EffectSpec[] {
  if (track.effect_chain_id != null) {
    const chain = session.effect_chains?.find((c) => c.id === track.effect_chain_id);
    if (chain) return chain.effects;
  }
  return track.effects ?? [];
}

/** The one synth sound a track plays, when it plays exactly one. Only such a
 *  sound has effects the canvas can read and write. */
export function editableTrackSound(session: Session, trackId: number): SoundRef | undefined {
  const track = session.tracks.find((t) => t.id === trackId);
  if (!track || track.is_group) return undefined;
  const sounds = trackSounds(session, track);
  const only = single(sounds);
  return only?.expression != null ? only : undefined;
}

/** The chain an owner holds. */
export function ownerEffects(session: Session, owner: EffectOwner): EffectSpec[] {
  switch (owner.kind) {
    case "sound": {
      const sound = editableTrackSound(session, owner.trackId);
      return sound ? readSoundExpressionEffects(sound.expression!).effects : [];
    }
    case "track": {
      const track = session.tracks.find((t) => t.id === owner.trackId);
      return track ? trackEffects(session, track) : [];
    }
    case "bus": return session.buses?.find((b) => b.id === owner.busId)?.effects ?? [];
    case "master": return session.master_effects ?? [];
  }
}

/** The sounds `track` plays. A clip plays its phrase's sound or audio file.
 *  A track without clips keeps the sound it was made with. */
export function trackSounds(session: Session, track: Track): SoundRef[] {
  const out: SoundRef[] = [];
  const add = (sound: SoundRef) => {
    const same = out.some((s) => (sound.instrumentId != null ? s.instrumentId === sound.instrumentId
      : s.instrumentId == null && s.expression === sound.expression && s.name === sound.name));
    if (!same) out.push(sound);
  };
  for (const clip of track.clips) {
    const phrase = clip.pattern_id == null ? undefined : session.patterns?.find((p) => p.id === clip.pattern_id);
    const audio = clip.audio ?? phrase?.audio;
    if (audio) { add({ name: soundName(audio) }); continue; }
    const instrument = phrase?.instrument_id == null ? undefined : session.instruments?.find((i) => i.id === phrase.instrument_id);
    if (instrument) add({ name: instrument.name, expression: instrument.expression, instrumentId: instrument.id });
    else add({ name: soundName(track.instrument), expression: track.instrument });
  }
  if (out.length === 0) add({ name: soundName(track.instrument), expression: track.instrument });
  return out;
}

/** How many phrases outside `track` play its one shared sound. */
function otherUses(session: Session, track: Track, sounds: SoundRef[]): number {
  const id = single(sounds)?.instrumentId;
  if (id == null) return 0;
  const own = new Set(track.clips.flatMap((clip) => (clip.pattern_id == null ? [] : [clip.pattern_id])));
  return (session.patterns ?? []).filter((phrase) => phrase.instrument_id === id && !own.has(phrase.id)).length;
}

/** Each item with the one after it, in order. */
function adjacentPairs<T>(items: readonly T[]): [from: T, to: T][] {
  const pairs: [from: T, to: T][] = [];
  const [first, ...rest] = items;
  if (first === undefined) return pairs;
  let from: T = first;
  for (const to of rest) {
    pairs.push([from, to]);
    from = to;
  }
  return pairs;
}

/** Whether the engine plays `track` at all, after mute and solo. A folder's
 *  mute and solo apply to its members. */
export function trackAudible(track: Track, tracks: readonly Track[]): boolean {
  const group = (t: Track) => (t.group_id == null ? undefined : tracks.find((g) => g.is_group && g.id === t.group_id));
  const soloed = (t: Track) => !!t.solo || !!group(t)?.solo;
  const anySolo = tracks.some((t) => !t.is_group && soloed(t));
  const muted = !!track.muted || !!group(track)?.muted;
  return !muted && (!anySolo || soloed(track) || !!track.solo_defeat);
}

/** The boxes and cables of a song's signal path. */
export function buildPatchGraph(session: Session): PatchGraph {
  const rows: PatchRow[] = [];
  const boxes = new Map<string, PatchBox>();
  const cables: PatchCable[] = [];
  const problems: string[] = [];
  const buses = session.buses ?? [];
  const tracks = session.tracks.filter((t) => !t.is_group);
  const add = (box: PatchBox) => { boxes.set(box.id, box); return box.id; };
  const audibleTrack = new Map(tracks.map((t) => [t.id, trackAudible(t, session.tracks)]));

  // The master's first box takes every cable into the master.
  const masterEffects = session.master_effects ?? [];
  const masterInput = MIX_BOX_ID;

  for (const track of tracks) {
    const rowId = trackRowId(track.id);
    const ids: string[] = [];
    const sounds = trackSounds(session, track);
    ids.push(add({ kind: "sound", id: soundBoxId(track.id), rowId, trackId: track.id, sounds, otherUses: otherUses(session, track, sounds) }));
    // A sound's own effects are known only when the track plays one synth.
    const soundOwner: EffectOwner = { kind: "sound", trackId: track.id };
    ownerEffects(session, soundOwner).forEach((effect, index) => ids.push(add({
      kind: "effect", id: effectBoxId(soundOwner, index), rowId, owner: soundOwner, index, effect, bypass: null,
    })));
    const soundBoxIds = [...ids];
    const owner: EffectOwner = { kind: "track", trackId: track.id };
    const effects = trackEffects(session, track);
    effects.forEach((effect, index) => ids.push(add({
      kind: "effect", id: effectBoxId(owner, index), rowId, owner, index, effect,
      bypass: track.fx_bypass ? "chain" : effect.enabled === false ? "off" : null,
    })));
    ids.push(add({ kind: "fader", id: faderBoxId(track.id), rowId, trackId: track.id }));
    const group = track.group_id == null ? undefined : session.tracks.find((g) => g.is_group && g.id === track.group_id);
    rows.push({ id: rowId, kind: "track", trackId: track.id, boxIds: ids, soundBoxIds, groupName: group?.name });

    const audible = audibleTrack.get(track.id)!;
    for (const [from, to] of adjacentPairs(ids)) {
      const toBox = boxes.get(to)!;
      // A new effect goes before the box the cable leads to. The cable that
      // leaves the sound's outline leads to the track's first effect.
      const insert: EffectSlot | undefined = toBox.kind === "effect" ? { owner: toBox.owner, index: toBox.index }
        : toBox.kind === "fader" ? { owner, index: effects.length } : undefined;
      cables.push({ kind: "chain", id: `${from}->${to}`, from, to, insert, audible });
    }

    const fader = faderBoxId(track.id);
    for (const bus of buses) {
      if (!(bus.inputs ?? []).includes(track.id)) continue;
      cables.push({ kind: "route", id: `${fader}->${busBoxId(bus.id)}`, from: fader, to: busBoxId(bus.id), trackId: track.id, busId: bus.id, audible });
    }
    (track.sends ?? []).forEach((send, sendIndex) => {
      const bus = buses.find((b) => b.name === send.bus);
      if (!bus) { problems.push(`${track.name} sends to ${send.bus}, but no bus has that name.`); return; }
      cables.push({ kind: "send", id: `${fader}~send${sendIndex}->${busBoxId(bus.id)}`, from: fader, to: busBoxId(bus.id), trackId: track.id, sendIndex, levelDb: sendLevelDb(send.gain_db), audible });
    });
    if (playsStraightToMaster(track, buses)) {
      cables.push({ kind: "route", id: `${fader}->${masterInput}`, from: fader, to: masterInput, trackId: track.id, audible });
    }
  }

  for (const bus of buses) {
    const rowId = busRowId(bus.id);
    const feeders = tracks.filter((t) => (bus.inputs ?? []).includes(t.id) || (t.sends ?? []).some((s) => s.bus === bus.name));
    const fed = feeders.length > 0;
    const audible = feeders.some((t) => audibleTrack.get(t.id));
    const busBox = add({ kind: "bus", id: busBoxId(bus.id), rowId, busId: bus.id, name: bus.name, levelDb: busLevelDb(bus, session.master_mix), fed });
    const ids = [busBox];
    const owner: EffectOwner = { kind: "bus", busId: bus.id };
    const effects = bus.effects ?? [];
    effects.forEach((effect, index) => ids.push(add({
      kind: "effect", id: effectBoxId(owner, index), rowId, owner, index, effect, bypass: effect.enabled === false ? "off" : null,
    })));
    rows.push({ id: rowId, kind: "bus", busId: bus.id, boxIds: ids, soundBoxIds: [] });
    adjacentPairs(ids).forEach(([from, to], index) => {
      cables.push({ kind: "chain", id: `${from}->${to}`, from, to, insert: { owner, index }, audible });
    });
    // The engine leaves a bus with nothing in it out of the mix.
    const last = ids[ids.length - 1] ?? busBox;
    cables.push({ kind: "route", id: `${last}->${masterInput}`, from: last, to: masterInput, busId: bus.id,
      levelDb: busLevelDb(bus, session.master_mix), insert: { owner, index: effects.length }, audible: fed && audible });
  }

  {
    const rowId = MASTER_ROW_ID;
    const ids = [add({ kind: "mix", id: MIX_BOX_ID, rowId })];
    const owner: EffectOwner = { kind: "master" };
    masterEffects.forEach((effect, index) => ids.push(add({
      kind: "effect", id: effectBoxId(owner, index), rowId, owner, index, effect,
      bypass: session.master_fx_bypass ? "chain" : effect.enabled === false ? "off" : null,
    })));
    ids.push(add({ kind: "output", id: OUTPUT_BOX_ID, rowId }));
    rows.push({ id: rowId, kind: "master", boxIds: ids, soundBoxIds: [] });
    adjacentPairs(ids).forEach(([from, to], index) => {
      cables.push({ kind: "chain", id: `${from}->${to}`, from, to, insert: { owner, index }, audible: !session.master_muted });
    });
  }

  (session.ducks ?? []).forEach((duck, duckIndex) => {
    const from = duckEndBox(duck.trigger, tracks, buses);
    const to = duckEndBox(duck.target, tracks, buses);
    if (!from || !to) {
      problems.push(`A duck from ${duck.trigger} to ${duck.target} uses a name that no track or bus has.`);
      return;
    }
    cables.push({ kind: "duck", id: `duck${duckIndex}`, from, to, duckIndex, amountDb: duck.amount_db, audible: true });
  });

  return { rows, boxes, cables, problems };
}

/** The box a duck end stands for: a track's fader, or a bus. A bus name wins
 *  over a track name, as in the engine, where buses are found by name first. */
function duckEndBox(name: string, tracks: readonly Track[], buses: readonly Bus[]): string | undefined {
  const bus = buses.find((b) => b.name === name);
  if (bus) return busBoxId(bus.id);
  const track = trackOfDuckEnd(name, tracks);
  return track ? faderBoxId(track.id) : undefined;
}

/** The level the engine plays a send at. The engine reads it as a gain no
 *  higher than unity, so a boost plays at 0 dB. */
export function sendLevelDb(gainDb: number | undefined): number {
  return Math.min(0, gainDb ?? 0);
}

// ── Layout ──────────────────────────────────────────────────────────────

export interface Rect { x: number; y: number; width: number; height: number }
export interface Point { x: number; y: number }

export const PATCH_SIZES: Record<PatchBoxKind, { width: number; height: number }> = {
  sound: { width: 148, height: 64 },
  effect: { width: 116, height: 56 },
  fader: { width: 196, height: 84 },
  bus: { width: 164, height: 72 },
  mix: { width: 64, height: 56 },
  output: { width: 160, height: 76 },
};

/** The height of one row, the gap between boxes in a row, and the room
 *  between the faders, the buses and the master for the cables to turn. */
export const ROW_PITCH = 104;
export const BOX_GAP = 28;
export const ROUTE_GAP = 132;
/** The space between a sound's outline and the boxes inside it. */
export const OUTLINE_PAD = 8;
/** The lanes in the space after the faders that the duck cables run along,
 *  as distances from the faders' right edge. Each duck has a lane of its
 *  own. The cables to each bus run along lanes to the right of them. */
const DUCK_LANE = 18;
const DUCK_LANE_STEP = 5;
const FIRST_BUS_LANE = 48;
/** How far below a box a duck cable turns, into the gap between rows. */
const DUCK_DROP = 10;

export interface PatchLayout {
  boxes: Map<string, Rect>;
  rows: Map<string, Rect>;
  /** The outline around each track's sound and its own effects, by row id. */
  soundOutlines: Map<string, Rect>;
  /** The outline around the master row. */
  masterOutline: Rect;
  /** Each cable as the corners of its path, by cable id. Every part of a
   *  path is level or upright. */
  cables: Map<string, Point[]>;
  /** Where a cable's label or "+" sits, by cable id. */
  cableLabels: Map<string, Point>;
  width: number;
  height: number;
}

/** Positions for every box and the path of every cable.
 *
 *  Tracks run down in track order and signal flows to the right. The faders
 *  line up in one column. To the right of the faders lies a space where
 *  cables turn up or down, then the bus column, then a second space with the
 *  trunk into the master, then the master.
 *
 *  A bus sits on the row of one of its own inputs, nearest the tracks that
 *  feed it. No cable to the master passes that row, and the input's cable
 *  runs straight into its bus. A bus with no free input row goes below the
 *  tracks. So the cables from the faders to the master never pass a bus. */
export function layoutPatchGraph(graph: PatchGraph): PatchLayout {
  const boxes = new Map<string, Rect>();
  const rows = new Map<string, Rect>();
  const soundOutlines = new Map<string, Rect>();
  const sizeOf = (id: string) => PATCH_SIZES[graph.boxes.get(id)!.kind];
  const place = (id: string, x: number, rowY: number) => {
    const size = sizeOf(id);
    boxes.set(id, { x, y: rowY + (ROW_PITCH - size.height) / 2, ...size });
    return x + size.width;
  };

  const trackRows = graph.rows.filter((row) => row.kind === "track");
  const busRows = graph.rows.filter((row) => row.kind === "bus");
  const masterRow = graph.rows.find((row) => row.kind === "master")!;

  // Every fader in one column, after the longest chain. The sound's outline
  // takes its pad on both sides of the boxes inside it.
  let faderX = OUTLINE_PAD;
  trackRows.forEach((row, index) => {
    const y = index * ROW_PITCH;
    let x = OUTLINE_PAD;
    row.boxIds.slice(0, -1).forEach((id, i) => {
      x = place(id, x, y) + BOX_GAP;
      if (i === row.soundBoxIds.length - 1) x += OUTLINE_PAD;
    });
    faderX = Math.max(faderX, x);
    const inner = row.soundBoxIds.map((id) => boxes.get(id)!);
    const left = Math.min(...inner.map((r) => r.x)), right = Math.max(...inner.map((r) => r.x + r.width));
    soundOutlines.set(row.id, { x: left - OUTLINE_PAD, y: y + 8, width: right - left + OUTLINE_PAD * 2, height: ROW_PITCH - 16 });
  });
  trackRows.forEach((row, index) => {
    const y = index * ROW_PITCH;
    const fader = row.boxIds[row.boxIds.length - 1];
    if (fader !== undefined) place(fader, faderX, y);
    rows.set(row.id, { x: 0, y, width: faderX + PATCH_SIZES.fader.width, height: ROW_PITCH });
  });
  const faderRight = faderX + PATCH_SIZES.fader.width;
  const tracksBottom = trackRows.length * ROW_PITCH;
  const busX = faderRight + ROUTE_GAP;

  const taken = new Set<number>();
  const below = busRows.map((_, i) => tracksBottom + i * ROW_PITCH);
  const feeders = (busRowId: string) => graph.cables
    .filter((c) => (c.kind === "route" || c.kind === "send") && graph.boxes.get(c.to)?.rowId === busRowId)
    .map((c) => ({ y: rows.get(graph.boxes.get(c.from)!.rowId)!.y, input: c.kind === "route" }));
  const wants = busRows.map((row, order) => {
    const from = feeders(row.id);
    const y = from.length > 0 ? from.reduce((sum, f) => sum + f.y, 0) / from.length : tracksBottom;
    return { row, y, order, inputRows: from.filter((f) => f.input).map((f) => f.y) };
  });
  // A bus with inputs chooses first, among its own inputs' rows.
  wants.sort((a, b) => Number(b.inputRows.length > 0) - Number(a.inputRows.length > 0) || a.y - b.y || a.order - b.order);
  for (const want of wants) {
    const own = want.inputRows.filter((y) => !taken.has(y));
    const pool = own.length > 0 ? own : below.filter((y) => !taken.has(y));
    const y = pool.reduce((best, y) => (Math.abs(y - want.y) < Math.abs(best - want.y) ? y : best));
    taken.add(y);
    let x = busX;
    for (const id of want.row.boxIds) x = place(id, x, y) + BOX_GAP;
    rows.set(want.row.id, { x: busX, y, width: x - BOX_GAP - busX, height: ROW_PITCH });
  }

  const busRight = Math.max(faderRight, ...busRows.map((row) => { const r = rows.get(row.id)!; return r.x + r.width; }));
  const bottom = Math.max(tracksBottom, ...busRows.map((row) => rows.get(row.id)!.y + ROW_PITCH));
  const masterX = busRight + ROUTE_GAP;
  const masterY = Math.max(0, bottom / 2 - ROW_PITCH / 2);
  let x = masterX;
  for (const id of masterRow.boxIds) x = place(id, x, masterY) + BOX_GAP;
  const masterWidth = x - BOX_GAP - masterX;
  rows.set(masterRow.id, { x: masterX, y: masterY, width: masterWidth, height: ROW_PITCH });
  const masterOutline = { x: masterX - OUTLINE_PAD, y: masterY + 4, width: masterWidth + OUTLINE_PAD * 2, height: ROW_PITCH - 8 };

  // Cables. The buses take lanes in the order they stand, top to bottom.
  const busOrder = [...busRows].sort((a, b) => rows.get(a.id)!.y - rows.get(b.id)!.y);
  const laneStep = Math.min(16, (ROUTE_GAP - FIRST_BUS_LANE - 20) / Math.max(1, busOrder.length - 1));
  const busLane = new Map(busOrder.map((row, i) => [row.id, faderRight + FIRST_BUS_LANE + i * laneStep]));
  const trunkX = busRight + ROUTE_GAP / 2;
  const cables = new Map<string, Point[]>();
  const cableLabels = new Map<string, Point>();
  const rightMid = (r: Rect): Point => ({ x: r.x + r.width, y: r.y + r.height / 2 });
  const leftMid = (r: Rect): Point => ({ x: r.x, y: r.y + r.height / 2 });
  const middle = (a: Point, b: Point): Point => ({ x: (a.x + b.x) / 2, y: (a.y + b.y) / 2 });
  /** Right from `start` to `turnX`, up or down, then right or left to `end`. */
  const elbow = (start: Point, turnX: number, end: Point): [Point, Point, ...Point[]] => Math.abs(start.y - end.y) < 0.5
    ? [start, end]
    : [start, { x: turnX, y: start.y }, { x: turnX, y: end.y }, end];

  for (const cable of graph.cables) {
    const from = boxes.get(cable.from)!, to = boxes.get(cable.to)!;
    const fromBox = graph.boxes.get(cable.from)!, toBox = graph.boxes.get(cable.to)!;
    let points: Point[];
    let label: Point;
    if (cable.kind === "duck") {
      // A bus has no sidechain port, so its duck leaves near its left end.
      const start = { x: fromBox.kind === "fader" ? from.x + from.width * SIDECHAIN_PORT_X : from.x + 20, y: from.y + from.height };
      const below = start.y + DUCK_DROP;
      const lane = faderRight + DUCK_LANE + (cable.duckIndex % 5) * DUCK_LANE_STEP;
      const end = toBox.kind === "fader" ? { x: to.x + to.width, y: to.y + to.height * 0.75 } : { x: to.x, y: to.y + to.height * 0.75 };
      points = [start, { x: start.x, y: below }, { x: lane, y: below }, { x: lane, y: end.y }, end];
      // The label sits in the gap between two rows, clear of the ports.
      const low = Math.min(below, end.y), high = Math.max(below, end.y);
      const gap = Math.round((low + high) / 2 / ROW_PITCH) * ROW_PITCH;
      label = { x: lane, y: gap > low + 8 && gap < high - 8 ? gap : (low + high) / 2 };
    } else if (cable.to === MIX_BOX_ID && fromBox.rowId !== MASTER_ROW_ID) {
      const path = elbow(rightMid(from), trunkX, leftMid(to));
      points = path;
      label = middle(path[0], path[1]);
    } else if (toBox.kind === "bus") {
      const start = rightMid(from), end = leftMid(to);
      const path = elbow(start, busLane.get(toBox.rowId)!, end);
      points = path;
      if (path.length === 2) label = middle(start, end);
      else {
        const toward = Math.sign(end.y - start.y);
        label = { x: path[1].x, y: start.y + toward * Math.min(28, Math.abs(end.y - start.y) / 2) };
      }
    } else {
      const start = rightMid(from), end = leftMid(to);
      points = [start, end];
      label = middle(start, end);
    }
    cables.set(cable.id, points);
    cableLabels.set(cable.id, label);
  }

  return {
    boxes, rows, soundOutlines, masterOutline, cables, cableLabels,
    width: masterOutline.x + masterOutline.width + OUTLINE_PAD,
    height: Math.max(bottom, masterY + ROW_PITCH),
  };
}

// ── Cable shapes ────────────────────────────────────────────────────────

/** Where a fader's sidechain port sits, as a share of its width from the
 *  left. */
export const SIDECHAIN_PORT_X = 0.82;

/** An SVG path through a cable's corners, with each corner rounded. */
export function cablePath(points: readonly Point[], radius = 10): string {
  const first = points[0], last = points[points.length - 1];
  if (first === undefined || last === undefined) return "";
  const parts = [`M${first.x},${first.y}`];
  for (let i = 1; i < points.length - 1; i++) {
    const a = points[i - 1]!, p = points[i]!, b = points[i + 1]!;
    const inLength = Math.hypot(p.x - a.x, p.y - a.y), outLength = Math.hypot(b.x - p.x, b.y - p.y);
    const r = Math.min(radius, inLength / 2, outLength / 2);
    if (r <= 0) { parts.push(`L${p.x},${p.y}`); continue; }
    const before = { x: p.x - ((p.x - a.x) / inLength) * r, y: p.y - ((p.y - a.y) / inLength) * r };
    const after = { x: p.x + ((b.x - p.x) / outLength) * r, y: p.y + ((b.y - p.y) / outLength) * r };
    parts.push(`L${before.x},${before.y}`, `Q${p.x},${p.y} ${after.x},${after.y}`);
  }
  parts.push(`L${last.x},${last.y}`);
  return parts.join(" ");
}

// ── Words for a box ─────────────────────────────────────────────────────

/** Which settings say the most about each kind of effect, by position. */
const TELLING_PARAMS: Record<string, number[]> = {
  lpf: [0, 1], hpf: [0, 1], bpf: [0, 1], ladder: [0, 1],
  compress: [0, 1], limit: [0], gate: [0], transient: [0, 1],
  eq: [1, 3], eq_peak: [0, 1], tilt: [0, 1],
  drive: [0], saturate: [0], exciter: [0], wavefold: [0], bitcrush: [0],
  chorus: [0, 2], doubler: [0, 3], tremolo: [0, 1], vibrato: [0], flanger: [0, 1], phaser: [0, 1],
  delay: [0, 1], reverb: [0, 2],
};

/** One setting in words, short enough for a box: "2.4 kHz", "−16 dB",
 *  "363 ms", "3:1", "mix 0.22". */
export function formatEffectParam(kind: string, index: number, value: number): string {
  const param = effectDef(kind)?.params[index];
  if (kind === "compress" && param?.name === "ratio") return `${formatDecimal(value, 1)}:1`;
  if (!param) return formatDecimal(value, 2);
  switch (param.unit) {
    case "Hz": return value >= 1000 ? `${formatDecimal(value / 1000, 1)} kHz` : `${formatDecimal(value, value < 10 ? 2 : 0)} Hz`;
    case "dB": return `${value < 0 ? "−" : ""}${formatDecimal(Math.abs(value), 1)} dB`;
    case "s": return value < 1 ? `${formatDecimal(value * 1000, value < 0.01 ? 1 : 0)} ms` : `${formatDecimal(value, 2)} s`;
    case "ms": return `${formatDecimal(value, 1)} ms`;
    default: return `${param.name} ${formatDecimal(value, 2)}`;
  }
}

/** The one or two settings that say most about an effect, one per entry. */
export function effectSummaryParts(effect: EffectSpec): string[] {
  // An EQ tells the first two bands that change the sound, and how many more
  // do, not its first two numbers.
  if (effect.kind === EQUALIZER_KIND) {
    const bands = equalizerSummary(effect).split(" · ");
    return bands.length > 2 ? [...bands.slice(0, 2), `+${bands.length - 2} more`] : bands;
  }
  const picks = TELLING_PARAMS[effect.kind] ?? [0, 1];
  // A delay that follows the tempo tells its note length in place of a time.
  const beats = effect.kind === "delay" ? delayBeats(effect.params) : null;
  return picks.flatMap((index) => {
    const value = effect.params[index];
    if (value === undefined) return [];
    return [index === 0 && beats != null
      ? noteLengthOfBeats(beats)?.label ?? `${formatDecimal(beats, 3)} beats`
      : (effect.param_automation?.[index]?.length ?? 0) >= 2
      ? `${effectDef(effect.kind)?.params[index]?.name ?? "value"} auto`
      : formatEffectParam(effect.kind, index, value)];
  });
}

/** The one or two settings that say most about an effect, on one line. */
export function effectSummary(effect: EffectSpec): string {
  return effectSummaryParts(effect).join(" · ");
}

/** Plain words for the stages of a synth expression that are not effects
 *  the catalog knows. */
const STAGE_WORDS: Record<string, string> = {
  saw: "saw", sine: "sine", square: "square", triangle: "triangle", tri: "triangle", supersaw: "supersaw",
  noise: "noise", pluck: "pluck", fm: "FM", morph: "wavetable", wavetable: "wavetable", file: "sample", sample: "sample",
  kick: "kick drum", snare: "snare drum", hat: "hi-hat", clap: "clap", tom: "tom", glottal: "voice",
  adsr: "envelope", env: "envelope", stretch: "time stretch", pitch: "pitch shift", lfo: "LFO",
};

/** The source and the main stages of a sound in plain words, such as
 *  "supersaw → low-pass → envelope". Undefined when the expression cannot
 *  be read. The sound's own effects after its envelope are left out, since
 *  they have boxes of their own. */
export function soundStages(expression: string | undefined, max = 4): string | undefined {
  if (!expression) return undefined;
  const { sourceExpression } = readSoundExpressionEffects(expression);
  const calls = parseChain(sourceExpression);
  if (calls.length === 0) return undefined;
  const words = calls.map((call) => {
    const known = STAGE_WORDS[call.fn];
    if (known) return known;
    const label = effectDef(call.fn)?.label;
    return label ? label.replace(/ filter$/, "").toLowerCase() : call.fn;
  }).filter((word, i, all) => i === 0 || word !== all[i - 1]);
  return words.length > max ? `${words.slice(0, max).join(" → ")} …` : words.join(" → ");
}

/** A short name for an effect box: the catalog label without "filter". */
export function effectShortLabel(kind: string): string {
  const label = effectDef(kind)?.label ?? kind;
  return label.replace(/ filter$/, "");
}
