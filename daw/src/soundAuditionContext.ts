import { phraseEditorClip } from "./editorTarget";
import { getPhraseInstrument } from "./phraseWorkspace";
import { effectiveClipNotes, type Clip, type Session, type Track } from "./types";

export type SoundAuditionTarget =
  | {
      kind: "shared";
      instrumentId: number;
      phraseId?: number;
      songId?: number;
      trackId?: number;
    }
  | { kind: "lane"; songId: number; trackId: number };

export interface SoundAuditionContext {
  session: Session;
  trackId: number;
  lengthBeats: number;
  label: string;
  /** Whether the preview uses real phrase material rather than the C4 reference. */
  hasMaterial: boolean;
  materialLabel: string;
}

const REFERENCE_LENGTH_BEATS = 4;

function playableNotes(clip: Clip, beatsPerBar: number) {
  return effectiveClipNotes(clip, beatsPerBar).some((note) =>
    Number.isInteger(note.pitch) && note.pitch >= 0 && note.pitch <= 127 &&
    Number.isFinite(note.start_beats) && Number.isFinite(note.length_beats) &&
    note.length_beats > 0,
  );
}

function canonicalClip(session: Session, phraseId: number): Clip | undefined {
  const clip = phraseEditorClip(session, phraseId);
  if (!clip) return undefined;
  return { ...clip, id: 1, pattern_id: undefined, start_bars: 0, muted: false };
}

function referenceClip(): Clip {
  return {
    id: 1,
    name: "Reference · C4",
    start_bars: 0,
    length_bars: 1,
    notes: [{ pitch: 60, start_beats: 0, length_beats: 2, velocity: 0.8 }],
  };
}

function previewSession(session: Session, track: Track): Session {
  const retained = new Map<number, Track>([[track.id, { ...track, muted: false, solo: false }]]);
  let groupId = track.group_id;
  while (groupId != null && !retained.has(groupId)) {
    const group = session.tracks.find((candidate) => candidate.id === groupId && candidate.is_group);
    if (!group) break;
    retained.set(group.id, { ...group, clips: [], muted: false, solo: false });
    groupId = group.group_id;
  }
  const tracks = session.tracks
    .filter((candidate) => retained.has(candidate.id))
    .map((candidate) => retained.get(candidate.id)!);
  if (!retained.has(track.id) || !tracks.some((candidate) => candidate.id === track.id)) tracks.push(retained.get(track.id)!);
  const retainedIds = new Set(tracks.map(({ id }) => id));
  const sentBuses = new Set(tracks.flatMap((candidate) => candidate.sends?.map(({ bus }) => bus) ?? []));
  const buses = session.buses?.filter(
    (bus) => sentBuses.has(bus.name) || bus.inputs?.some((id) => retainedIds.has(id)),
  ).map((bus) => ({ ...bus, inputs: bus.inputs?.filter((id) => retainedIds.has(id)) }));
  const busNames = new Set(buses?.map(({ name }) => name));
  return {
    ...session,
    tracks,
    buses,
    master_mix: session.master_mix?.filter(({ bus }) => busNames.has(bus)),
    ducks: session.ducks?.filter(({ trigger, target }) => busNames.has(trigger) && busNames.has(target)),
  };
}

function syntheticTrack(session: Session, instrument: string, name: string): Track {
  return {
    id: session.tracks.reduce((largest, track) => Math.max(largest, track.id), 0) + 1,
    name,
    instrument,
    clips: [],
  };
}

/** Resolve the musical material and signal path used by the docked sound editor.
 * The returned session is an isolated snapshot and never contains unrelated lanes. */
export function resolveSoundAuditionContext(
  session: Session,
  target: SoundAuditionTarget,
  activeSongId: number | null | undefined,
): SoundAuditionContext | null {
  const beatsPerBar = Math.max(1, session.time_signature[0]);

  if (target.kind === "shared") {
    const instrument = session.instruments?.find(({ id }) => id === target.instrumentId);
    if (!instrument) return null;

    const explicit = target.phraseId == null
      ? undefined
      : session.patterns?.find(
          (phrase) => phrase.id === target.phraseId && phrase.instrument_id === instrument.id,
        );
    const phrase = explicit ?? session.patterns?.find((candidate) => {
      if (candidate.instrument_id !== instrument.id) return false;
      const clip = canonicalClip(session, candidate.id);
      return !!clip && clip.audio == null && playableNotes(clip, beatsPerBar);
    });

    let clip = phrase ? canonicalClip(session, phrase.id) : undefined;
    const hasMaterial = !!clip && Number.isFinite(phrase?.length_beats) && phrase!.length_beats > 0
      && clip.audio == null && playableNotes(clip, beatsPerBar);
    const lengthBeats = hasMaterial
      ? Math.max(0.25, phrase!.length_beats)
      : REFERENCE_LENGTH_BEATS;
    if (!hasMaterial) clip = referenceClip();

    const placementTrack =
      target.songId === activeSongId && target.trackId != null && phrase
        ? session.tracks.find(
            (track) =>
              track.id === target.trackId &&
              track.clips.some((candidate) => candidate.pattern_id === phrase.id),
          )
        : undefined;
    const materialLabel = hasMaterial ? phrase?.name ?? `Phrase ${phrase!.id}` : "Reference · C4";
    const label = `${materialLabel} · ${placementTrack ? `${placementTrack.name} mix` : "Isolated sound"}`;
    const base = placementTrack ?? syntheticTrack(session, instrument.expression, instrument.name);
    const track: Track = {
      ...base,
      instrument: instrument.expression,
      source_synth: undefined,
      drum_view: instrument.kind === "drums",
      clips: [{ ...clip!, length_bars: lengthBeats / beatsPerBar, loop_unit_beats: lengthBeats }],
    };
    return { session: previewSession(session, track), trackId: track.id, lengthBeats, label,
      hasMaterial, materialLabel };
  }

  if (target.songId !== activeSongId) return null;
  const original = session.tracks.find(({ id }) => id === target.trackId);
  if (!original) return null;

  const ordered = [...original.clips].sort(
    (left, right) => left.start_bars - right.start_bars || left.id - right.id,
  );
  const legacy = ordered.find(
    (clip) => !clip.muted && clip.audio == null && clip.pattern_id == null && playableNotes(clip, beatsPerBar),
  );
  const matchingShared = ordered.find((clip) => {
    if (clip.muted || clip.audio != null || clip.pattern_id == null) return false;
    const sound = getPhraseInstrument(session, clip.pattern_id);
    const canonical = canonicalClip(session, clip.pattern_id);
    return sound?.expression === original.instrument && !!canonical && playableNotes(canonical, beatsPerBar);
  });
  const source = legacy ?? matchingShared;
  let clip = source?.pattern_id == null
    ? source && { ...source, id: 1, start_bars: 0, muted: false }
    : canonicalClip(session, source.pattern_id);
  const lengthBeats = clip
    ? Math.max(0.25, clip.length_bars * beatsPerBar)
    : REFERENCE_LENGTH_BEATS;
  const label = clip?.name ?? (clip ? original.name : "Reference · C4");
  if (!clip) clip = referenceClip();
  const track = { ...original, clips: [{
    ...clip,
    length_bars: lengthBeats / beatsPerBar,
    loop_unit_beats: clip.loop_unit_beats == null
      ? undefined
      : Math.min(clip.loop_unit_beats, lengthBeats),
  }] };
  return { session: previewSession(session, track), trackId: track.id, lengthBeats, label,
    hasMaterial: !!source, materialLabel: label };
}
