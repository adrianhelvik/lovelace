import { instrumentInput } from "./instrumentInput";
import { NEW_DRUM_PHRASE_BARS, NEW_PHRASE_BARS } from "./sessionCreate";
import { newTrackName, soundName } from "./trackNames";
import type {
  Clip,
  InstrumentDefinition,
  Note,
  Pattern,
  Session,
  Track,
} from "./types";

export interface CanvasPosition { x: number; y: number }

export type InstrumentCompatibility = "compatible" | "soft" | "unavailable";

export interface PlacementRef {
  trackId: number;
  clip: Clip;
}

const nextId = (ids: readonly number[]): number =>
  ids.length === 0 ? 1 : Math.max(...ids) + 1;

const beatsPerBar = (session: Session): number =>
  Math.max(1, session.time_signature[0]);

/** The repeat period legacy playback inferred before phrases carried one. */
function legacyLoopUnit(clip: Clip, barBeats: number): number {
  if (clip.loop_unit_beats != null && clip.loop_unit_beats > 1e-9) {
    return clip.loop_unit_beats;
  }
  const contentEnd = clip.notes.reduce(
    (max, note) => note.muted
      ? max
      : Math.max(max, Math.max(0, note.start_beats) + Math.max(0, note.length_beats)),
    0,
  );
  return Math.max(barBeats, Math.ceil(contentEnd / barBeats) * barBeats);
}

const inferredKind = (track: Track): InstrumentDefinition["kind"] =>
  track.drum_view || /\b(drum|kit|perc)/i.test(track.instrument) ? "drums" : "melodic";

/** Upgrade a legacy arrangement to the phrase workspace without losing sounds.
 * Every standalone clip becomes its own phrase, even when two clips happen to
 * contain identical notes. Existing pattern links remain links. */
export function normalizePhraseWorkspace(session: Session): Session {
  const currentPatterns = session.patterns ?? [];
  const currentInstruments = session.instruments ?? [];
  const alreadyNormalized = session.instruments != null && session.patterns != null
    && session.tracks.every((track) => track.clips.every((clip) => {
      const phrase = currentPatterns.find(({ id }) => id === clip.pattern_id);
      return phrase != null && (phrase.audio != null
        || currentInstruments.some(({ id }) => id === phrase.instrument_id))
        && clip.loop_unit_beats === phrase.length_beats;
    }))
    && currentPatterns.every((phrase) =>
      phrase.name != null && phrase.canvas_position != null
      && (phrase.audio != null || phrase.instrument_id == null
        || currentInstruments.some((instrument) => instrument.id === phrase.instrument_id)));
  if (alreadyNormalized) return session;

  let instruments = [...(session.instruments ?? [])];
  const instrumentForTrack = new Map<number, number>();
  const needsLegacySound = (track: Track): boolean => (session.instruments == null && !track.is_group && track.clips.length === 0) || track.clips.some((clip) => {
    const phrase = currentPatterns.find(({ id }) => id === clip.pattern_id);
    return phrase == null || (phrase.audio == null
      && !currentInstruments.some(({ id }) => id === phrase.instrument_id));
  });
  for (const track of session.tracks.filter(needsLegacySound)) {
    let instrument = instruments.find((candidate) => candidate.expression === track.instrument);
    if (!instrument) {
      instrument = {
        id: nextId(instruments.map((candidate) => candidate.id)),
        name: track.name || `Sound ${instruments.length + 1}`,
        expression: track.instrument,
        kind: inferredKind(track),
      };
      instruments.push(instrument);
    }
    instrumentForTrack.set(track.id, instrument.id);
  }

  let patterns = [...(session.patterns ?? [])];
  const existingIds = new Set(patterns.map((pattern) => pattern.id));
  let phraseId = nextId([...existingIds]);
  let canvasIndex = patterns.length;
  const legacyVariant = new Map<string, number>();
  const tracks = session.tracks.map((track) => ({
    ...track,
    clips: track.clips.map((clip) => {
      if (clip.pattern_id != null && existingIds.has(clip.pattern_id)) {
        const source = currentPatterns.find(({ id }) => id === clip.pattern_id)
          ?? patterns.find(({ id }) => id === clip.pattern_id)!;
        const soundIsAuthoritative = source.audio != null
          || currentInstruments.some(({ id }) => id === source.instrument_id);
        if (soundIsAuthoritative) return clip.loop_unit_beats === source.length_beats
          ? clip
          : { ...clip, loop_unit_beats: source.length_beats };

        // A legacy Pattern could be placed on tracks with different sounds.
        // Phrase sound is authoritative, so preserve that result by splitting
        // one phrase variant per distinct legacy track expression.
        const instrumentId = instrumentForTrack.get(track.id);
        const key = `${source.id}:${instrumentId ?? "none"}`;
        const priorVariant = legacyVariant.get(key);
        if (priorVariant != null) return priorVariant === source.id
          ? { ...clip, loop_unit_beats: source.length_beats }
          : { ...clip, pattern_id: priorVariant, loop_unit_beats: source.length_beats };
        const sourceClaimed = [...legacyVariant.keys()].some((candidate) => candidate.startsWith(`${source.id}:`));
        if (!sourceClaimed) {
          legacyVariant.set(key, source.id);
          patterns = patterns.map((pattern) => pattern.id === source.id
            ? { ...pattern, instrument_id: instrumentId }
            : pattern);
          return { ...clip, loop_unit_beats: source.length_beats };
        }
        while (existingIds.has(phraseId)) phraseId++;
        const id = phraseId++;
        existingIds.add(id);
        legacyVariant.set(key, id);
        patterns.push({
          ...source,
          id,
          source_name: undefined,
          name: `${source.name ?? source.source_name ?? `Phrase ${source.id}`} (${track.name})`,
          instrument_id: instrumentId,
          canvas_position: { x: (canvasIndex % 4) * 240, y: Math.floor(canvasIndex / 4) * 160 },
        });
        canvasIndex++;
        return { ...clip, pattern_id: id, loop_unit_beats: source.length_beats };
      }
      while (existingIds.has(phraseId)) phraseId++;
      const id = phraseId++;
      existingIds.add(id);
      const phraseLength = clip.loop
        ? legacyLoopUnit(clip, beatsPerBar(session))
        : Math.max(0.25, clip.length_bars * beatsPerBar(session));
      patterns.push({
        id,
        name: clip.name ?? `Phrase ${id}`,
        notes: clip.notes,
        length_beats: phraseLength,
        instrument_id: instrumentForTrack.get(track.id),
        canvas_position: { x: (canvasIndex % 4) * 240, y: Math.floor(canvasIndex / 4) * 160 },
        ...(clip.audio == null ? {} : { audio: clip.audio }),
      });
      canvasIndex++;
      return { ...clip, pattern_id: id, loop_unit_beats: phraseLength };
    }),
  }));

  // Fill phrase-only fields on old shared patterns from their first placement.
  patterns = patterns.map((pattern, index) => {
    const owner = tracks.find((track) => track.clips.some((clip) => clip.pattern_id === pattern.id));
    const placement = owner?.clips.find((clip) => clip.pattern_id === pattern.id);
    return {
      ...pattern,
      name: pattern.name ?? pattern.source_name ?? `Phrase ${pattern.id}`,
      instrument_id: pattern.instrument_id ?? (owner ? instrumentForTrack.get(owner.id) : undefined),
      canvas_position: pattern.canvas_position ?? { x: (index % 4) * 240, y: Math.floor(index / 4) * 160 },
      audio: pattern.audio ?? placement?.audio,
    };
  });
  return { ...session, instruments, patterns, tracks };
}

export function getPhraseInstrument(
  session: Session,
  phraseId: number,
): InstrumentDefinition | undefined {
  const instrumentId = session.patterns?.find(({ id }) => id === phraseId)?.instrument_id;
  return session.instruments?.find(({ id }) => id === instrumentId);
}

export function updateInstrumentDefinition(
  session: Session,
  instrumentId: number,
  changes: Partial<Pick<InstrumentDefinition, "name" | "expression" | "kind">>,
): Session {
  let changed = false;
  const instruments = (session.instruments ?? []).map((instrument) => {
    if (instrument.id !== instrumentId) return instrument;
    changed = true;
    return { ...instrument, ...changes };
  });
  return changed ? { ...session, instruments } : session;
}

export function movePhrase(
  session: Session,
  phraseId: number,
  canvasPosition: CanvasPosition,
): Session {
  let changed = false;
  const patterns = (session.patterns ?? []).map((phrase) => {
    if (phrase.id !== phraseId) return phrase;
    changed = true;
    return { ...phrase, canvas_position: canvasPosition };
  });
  return changed ? { ...session, patterns } : session;
}

/** A new sound, or with `reuseIdenticalExpression` an existing one with the
 *  same text. Two places never share a sound for long either way: see
 *  `ownership.ts`. A library sound is never reused. */
export function createOrReuseInstrument(
  session: Session,
  input: Omit<InstrumentDefinition, "id">,
  options: { reuseIdenticalExpression?: boolean } = {},
): { session: Session; instrumentId: number; reused: boolean } {
  const instruments = session.instruments ?? [];
  const found = options.reuseIdenticalExpression === true
    ? instruments.find((instrument) => !instrument.library && instrument.expression === input.expression)
    : undefined;
  if (found) return { session, instrumentId: found.id, reused: true };
  const instrument = { ...input, id: nextId(instruments.map(({ id }) => id)) };
  return {
    session: { ...session, instruments: [...instruments, instrument] },
    instrumentId: instrument.id,
    reused: false,
  };
}

export function createPhrase(
  session: Session,
  input: {
    name?: string;
    instrumentId?: number;
    canvasPosition: CanvasPosition;
    notes?: Note[];
    lengthBeats?: number;
    audio?: string;
  },
): { session: Session; phraseId: number } {
  const patterns = session.patterns ?? [];
  const phraseId = nextId(patterns.map(({ id }) => id));
  const drums = session.instruments?.find(({ id }) => id === input.instrumentId)?.kind === "drums";
  const newPhraseBeats = (drums ? NEW_DRUM_PHRASE_BARS : NEW_PHRASE_BARS) * beatsPerBar(session);
  const phrase: Pattern = {
    id: phraseId,
    name: input.name ?? `Phrase ${phraseId}`,
    notes: input.notes ?? [],
    length_beats: Math.max(0.25, input.lengthBeats ?? newPhraseBeats),
    instrument_id: input.instrumentId,
    canvas_position: input.canvasPosition,
    audio: input.audio,
  };
  return { session: { ...session, patterns: [...patterns, phrase] }, phraseId };
}

export interface PhraseContentPatch {
  notes?: Note[];
  audio?: string;
  lengthBeats?: number;
  name?: string;
}

/** True when a note edit would put notes into something that holds audio: the
 *  clip or its phrase before the edit, or the clip after it. Audio plays a
 *  file, so a note there cannot sound and the edit is refused. */
export function refusesNoteEdit(next: Pick<Clip, "notes" | "audio">, previous?: Pick<Clip, "audio"> | null, phrase?: Pick<Pattern, "audio"> | null): boolean {
  return next.notes.length > 0 && (next.audio != null || previous?.audio != null || phrase?.audio != null);
}

/** Update phrase authority and every denormalised placement cache atomically.
 *  A patch that gives notes to a phrase that holds audio is refused, and the
 *  session comes back unchanged.
 *
 *  When the patch changes the phrase's length, a clip that played the phrase
 *  exactly once follows the new length. A clip that grows stops where the
 *  next clip on its track starts. Looped and trimmed clips keep their length. */
export function updatePhraseContent(
  session: Session,
  phraseId: number,
  patch: PhraseContentPatch,
): Session {
  const original = session.patterns?.find(({ id }) => id === phraseId);
  if (!original) return session;
  const hasAudio = Object.prototype.hasOwnProperty.call(patch, "audio");
  if (patch.notes && refusesNoteEdit({ notes: patch.notes, audio: hasAudio ? patch.audio : original.audio }, original)) return session;
  const hasName = Object.prototype.hasOwnProperty.call(patch, "name");
  const barBeats = beatsPerBar(session);
  const lengthBeats = patch.lengthBeats === undefined ? undefined : Math.max(0.25, patch.lengthBeats);
  const patterns = session.patterns!.map((phrase) => phrase.id === phraseId ? {
    ...phrase,
    ...(patch.notes === undefined ? {} : { notes: patch.notes }),
    ...(hasAudio ? { audio: patch.audio } : {}),
    ...(lengthBeats === undefined ? {} : { length_beats: lengthBeats }),
    ...(hasName ? { name: patch.name } : {}),
  } : phrase);
  const followedLength = (track: Track, clip: Clip): { length_bars?: number } => {
    if (lengthBeats === undefined || lengthBeats === original.length_beats) return {};
    if (Math.abs(clip.length_bars * barBeats - original.length_beats) > 1e-6) return {};
    const nextStart = Math.min(...track.clips.map((other) => other.start_bars).filter((start) => start > clip.start_bars + 1e-9));
    const room = Math.max(clip.length_bars, nextStart - clip.start_bars);
    return { length_bars: Math.min(lengthBeats / barBeats, room) };
  };
  const tracks = session.tracks.map((track) => ({
    ...track,
    clips: track.clips.map((clip) =>
      clip.pattern_id === phraseId ? {
        ...clip,
        ...(hasName && (clip.name == null || clip.name === original.name) ? { name: patch.name } : {}),
        ...(patch.notes === undefined ? {} : { notes: patch.notes }),
        ...(hasAudio ? { audio: patch.audio } : {}),
        ...(lengthBeats === undefined ? {} : { loop_unit_beats: lengthBeats }),
        ...followedLength(track, clip),
      } : clip,
    ),
  }));
  return { ...session, patterns, tracks };
}

export function updatePhraseNotes(session: Session, phraseId: number, notes: Note[]): Session {
  return updatePhraseContent(session, phraseId, { notes });
}

export function assignPhraseInstrument(
  session: Session,
  phraseId: number,
  instrumentId: number,
): { session: Session; compatibility: InstrumentCompatibility } {
  const phrase = session.patterns?.find(({ id }) => id === phraseId);
  const instrument = session.instruments?.find(({ id }) => id === instrumentId);
  if (!phrase || !instrument || phrase.audio != null) return { session, compatibility: "unavailable" };
  const compatibility: InstrumentCompatibility = instrument.kind === "drums" ? "soft" : "compatible";
  return {
    session: {
      ...session,
      patterns: session.patterns!.map((candidate) =>
        candidate.id === phraseId ? { ...candidate, instrument_id: instrumentId } : candidate,
      ),
    },
    compatibility,
  };
}

export function createPrivateInstrumentVariation(
  session: Session,
  phraseId: number,
  changes: Partial<Pick<InstrumentDefinition, "name" | "expression" | "kind">> = {},
): { session: Session; instrumentId?: number } {
  const phrase = session.patterns?.find(({ id }) => id === phraseId);
  const source = session.instruments?.find(({ id }) => id === phrase?.instrument_id);
  if (!phrase || !source || phrase.audio != null) return { session };
  const instrumentId = nextId((session.instruments ?? []).map(({ id }) => id));
  const instrument = { ...source, ...changes, id: instrumentId, name: changes.name ?? `${source.name} variation` };
  return {
    session: {
      ...session,
      instruments: [...(session.instruments ?? []), instrument],
      patterns: session.patterns!.map((candidate) =>
        candidate.id === phraseId ? { ...candidate, instrument_id: instrumentId } : candidate,
      ),
    },
    instrumentId,
  };
}

export interface CanvasCardBounds extends CanvasPosition { width: number; height: number }

/** Place a phrase beside the nearest free card edge, with a small reading gap.
 * Additional obstacles belong to the caller (e.g. project-level song cards). */
function variationPosition(session: Session, sourceId: number, additional: readonly CanvasCardBounds[]): CanvasPosition {
  const cards = (session.patterns ?? []).map((phrase, index) => ({
    ...(phrase.canvas_position ?? { x: index % 4 * 240, y: Math.floor(index / 4) * 160 }), width: 204, height: 126,
  }));
  const sourceIndex = session.patterns!.findIndex((phrase) => phrase.id === sourceId);
  const origin = cards[sourceIndex];
  const occupied = [...cards, ...additional];
  const gap = 12;
  const candidates = occupied.flatMap((card) => [
    { x: card.x + card.width + gap, y: origin.y },
    { x: card.x - 204 - gap, y: origin.y },
    { x: origin.x, y: card.y + card.height + gap },
    { x: origin.x, y: card.y - 126 - gap },
    { x: card.x + card.width + gap, y: card.y },
    { x: card.x, y: card.y + card.height + gap },
  ]).filter(({ x, y }) => x >= 0 && y >= 0);
  candidates.sort((a, b) => (a.x - origin.x) ** 2 + (a.y - origin.y) ** 2
    - ((b.x - origin.x) ** 2 + (b.y - origin.y) ** 2) || a.y - b.y || a.x - b.x);
  return candidates.find((candidate) => occupied.every((card) =>
    candidate.x + 204 + gap <= card.x || card.x + card.width + gap <= candidate.x
    || candidate.y + 126 + gap <= card.y || card.y + card.height + gap <= candidate.y))!;
}

export function createPhraseVariation(
  session: Session,
  phraseId: number,
  changes: { name?: string; canvasPosition?: CanvasPosition; occupiedCards?: readonly CanvasCardBounds[] } = {},
): { session: Session; phraseId?: number } {
  const source = session.patterns?.find(({ id }) => id === phraseId);
  if (!source) return { session };
  const id = nextId(session.patterns!.map((phrase) => phrase.id));
  const position = changes.canvasPosition ?? variationPosition(session, phraseId, changes.occupiedCards ?? []);
  const phrase = { ...structuredClone(source), id, name: changes.name ?? `${source.name ?? `Phrase ${source.id}`} variation`, canvas_position: { ...position } };
  return { session: { ...session, patterns: [...session.patterns!, phrase] }, phraseId: id };
}

export function placePhrase(
  session: Session,
  phraseId: number,
  options: { trackId?: number; startBars?: number; lengthBars?: number } = {},
): { session: Session; trackId?: number; clipId?: number } {
  const phrase = session.patterns?.find(({ id }) => id === phraseId);
  if (!phrase) return { session };
  if (options.trackId != null) {
    const target = session.tracks.find(({ id }) => id === options.trackId);
    if (!target || target.locked || target.is_group) return { session };
  }
  const instrument = session.instruments?.find(({ id }) => id === phrase.instrument_id);
  let trackId = options.trackId;
  let tracks = session.tracks;
  if (trackId == null) {
    trackId = nextId(tracks.map(({ id }) => id));
    tracks = [...tracks, {
      id: trackId,
      name: newTrackName(tracks, instrument?.name ?? soundName(instrument?.expression ?? "sine(@pitch)")),
      instrument: instrument?.expression ?? "sine(@pitch)",
      drum_view: instrument?.kind === "drums" || undefined,
      clips: [],
    }];
  }
  if (!tracks.some(({ id }) => id === trackId)) return { session };
  const clipId = nextId(tracks.flatMap((track) => track.clips.map(({ id }) => id)));
  const clip: Clip = {
    id: clipId,
    pattern_id: phraseId,
    loop_unit_beats: phrase.length_beats,
    name: phrase.name,
    start_bars: Math.max(0, options.startBars ?? 0),
    length_bars: Math.max(0.25 / beatsPerBar(session), options.lengthBars ?? phrase.length_beats / beatsPerBar(session)),
    notes: phrase.notes,
    audio: phrase.audio,
  };
  tracks = tracks.map((track) => track.id === trackId ? { ...track, clips: [...track.clips, clip] } : track);
  return { session: { ...session, tracks }, trackId, clipId };
}

/** Alt-drag semantics: duplicate only the placement; retain its phrase link. */
export function duplicatePlacement(
  session: Session,
  clipId: number,
  options: { trackId?: number; startBars?: number } = {},
): { session: Session; clipId?: number } {
  const sourceTrack = session.tracks.find((track) => track.clips.some((clip) => clip.id === clipId));
  const source = sourceTrack?.clips.find((clip) => clip.id === clipId);
  const targetId = options.trackId ?? sourceTrack?.id;
  if (!source || targetId == null || !session.tracks.some(({ id }) => id === targetId)) return { session };
  const id = nextId(session.tracks.flatMap((track) => track.clips.map((clip) => clip.id)));
  const copy = { ...source, id, start_bars: Math.max(0, options.startBars ?? source.start_bars) };
  const tracks = session.tracks.map((track) => track.id === targetId ? { ...track, clips: [...track.clips, copy] } : track);
  return { session: { ...session, tracks }, clipId: id };
}

export function placementsForPhrase(session: Session, phraseId: number): PlacementRef[] {
  return session.tracks.flatMap((track) =>
    track.clips.filter((clip) => clip.pattern_id === phraseId).map((clip) => ({ trackId: track.id, clip })),
  );
}

/** The workspace with one more sound, as the sidebar's add button makes it.
 *  It is always a new sound, also when the song has one with the same text.
 *  A name the song already uses gets a number: "Saw Bass 2". */
/** The session with a new library sound on the canvas shelf: a sound to
 *  start new sounds from, named so no other library sound has its name. */
export function addSoundToWorkspace(session: Session, expression: string, name?: string): Session {
  const input = instrumentInput(expression, name);
  const taken = new Set((session.instruments ?? []).filter((sound) => sound.library).map((sound) => sound.name.trim().toLowerCase()));
  let unique = input.name;
  for (let n = 2; taken.has(unique.trim().toLowerCase()); n++) unique = `${input.name} ${n}`;
  return createOrReuseInstrument(session, { ...input, name: unique, library: true }, { reuseIdenticalExpression: false }).session;
}

/** The session with clip `clipId` playing a new variation of its phrase:
 *  a copy named "<name> variation". A clip that showed its phrase's name
 *  shows the new name. A name the person gave the clip stays. */
export function makeClipVariation(session: Session, clipId: number): Session {
  const clip = session.tracks.flatMap((track) => track.clips).find((item) => item.id === clipId);
  if (clip?.pattern_id == null) return session;
  const source = session.patterns?.find(({ id }) => id === clip.pattern_id);
  const result = createPhraseVariation(session, clip.pattern_id);
  if (result.phraseId == null) return session;
  const made = result.session.patterns!.find(({ id }) => id === result.phraseId)!;
  const inherited = clip.name == null || clip.name === (source?.name ?? `Phrase ${source?.id}`);
  return { ...result.session, tracks: result.session.tracks.map((track) => ({ ...track,
    clips: track.clips.map((item) => item.id === clipId
      ? { ...item, pattern_id: result.phraseId, ...(inherited && clip.name != null ? { name: made.name } : {}) }
      : item) })) };
}
