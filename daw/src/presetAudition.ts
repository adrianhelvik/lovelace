import type { EffectSpec, Note, Session, Track } from "./types";
import { applyTrackEffects } from "./sessionEdit";

export interface PresetAudition {
  kind: "notes";
  session: Session;
  notes: Note[];
  maxBeats: number;
  fallbackPitch: number;
}

export interface AudioEffectAudition {
  kind: "audio";
  session: Session;
  maxBeats: number;
}

export type EffectAudition = PresetAudition | AudioEffectAudition;

/** A scratch voice, independent of song routing, mute/solo and shared sounds. */
export function prepareStandalonePresetAudition(instrument: string): PresetAudition {
  return {
    kind: "notes",
    session: { bpm: 120, time_signature: [4, 4], master_volume: 1,
      tracks: [{ id: 1, name: "Sound preview", instrument, clips: [] }] },
    notes: [{ pitch: 60, start_beats: 0, length_beats: 1.5, velocity: 0.75 }],
    maxBeats: 4,
    fallbackPitch: 60,
  };
}

function trackPhrase(track: Track, beatsPerBar: number) {
  const clip = [...track.clips]
    .filter((candidate) => candidate.audio == null)
    .sort(
      (left, right) =>
        left.start_bars - right.start_bars || left.id - right.id,
    )
    .find((candidate) => candidate.notes.length > 0);
  const notes = clip?.notes ?? [];
  return {
    notes,
    maxBeats: Math.min(
      8,
      Math.max(beatsPerBar, (clip?.length_bars ?? 1) * beatsPerBar),
    ),
    fallbackPitch:
      notes.find((note) => Number.isFinite(note.pitch))?.pitch ?? 60,
  };
}

/** Build an isolated sound-preview session without touching project state. */
export function preparePresetAudition(
  session: Session,
  trackId: number,
  instrument: string,
): PresetAudition | null {
  const track = session.tracks.find((candidate) => candidate.id === trackId);
  if (!track) return null;
  const phrase = trackPhrase(track, Math.max(1, session.time_signature[0]));

  return {
    kind: "notes",
    session: {
      ...session,
      tracks: session.tracks.map((candidate) =>
        candidate.id === trackId ? { ...candidate, instrument } : candidate,
      ),
    },
    ...phrase,
  };
}

/** Append effects inside an isolated preview Session. The canonical project
 * and its chain references remain untouched until the Browser commit action. */
export function prepareEffectAudition(
  session: Session,
  trackId: number,
  additions: readonly EffectSpec[],
): EffectAudition | null {
  const track = session.tracks.find((candidate) => candidate.id === trackId);
  if (!track) return null;
  const beatsPerBar = Math.max(1, session.time_signature[0]);
  const phrase = trackPhrase(track, beatsPerBar);

  const effects = [
    ...(track.effects ?? []),
    ...structuredClone(additions),
  ];

  const previewSession = applyTrackEffects(session, trackId, effects);
  const audioClips = track.clips
    .filter((clip) => !clip.muted && clip.audio != null)
    .sort(
      (left, right) =>
        left.start_bars - right.start_bars || left.id - right.id,
    );
  const onlyAudio =
    track.clips.length > 0 &&
    track.clips.every((clip) => clip.audio != null);
  if (onlyAudio && audioClips[0]) {
    return {
      kind: "audio",
      session: previewSession,
      maxBeats: Math.min(
        8,
        Math.max(beatsPerBar, audioClips[0].length_bars * beatsPerBar),
      ),
    };
  }

  return { kind: "notes", session: previewSession, ...phrase };
}
