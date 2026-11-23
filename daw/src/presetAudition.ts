import { soundPhrase } from "./soundPhrases";
import { isKit } from "./kit";
import { effectiveClipNotes, type EffectSpec, type Note, type Session, type Track } from "./types";
import { applyTrackEffects } from "./sessionEdit";
import { resolveSoundAuditionContext, type SoundAuditionContext } from "./soundAuditionContext";

export interface PresetAudition {
  kind: "notes";
  session: Session;
  notes: Note[];
  maxBeats: number;
  fallbackPitch: number;
}

export interface SharedPresetAudition extends PresetAudition {
  trackId: number;
}

export interface AudioEffectAudition {
  kind: "audio";
  session: Session;
  maxBeats: number;
}

export type EffectAudition = PresetAudition | AudioEffectAudition;

/** A scratch voice, independent of song routing, mute/solo and shared sounds.
 *  It plays the phrase that suits the kind of sound: a bassline for a bass,
 *  a held chord for a pad. */
export function prepareStandalonePresetAudition(instrument: string, name = "this sound", category?: string): PresetAudition {
  const phrase = soundPhrase(instrument, category);
  return {
    kind: "notes",
    session: { bpm: 120, time_signature: [4, 4], master_volume: 1,
      tracks: [{ id: 1, name, instrument, clips: [] }] },
    notes: phrase.notes,
    maxBeats: phrase.lengthBeats,
    fallbackPitch: phrase.notes[0]?.pitch ?? 60,
  };
}

/** A selected phrase wins when it belongs to this sound and can be played.
 * Otherwise the first playable phrase for the sound is used. */
export function sharedPresetContext(
  session: Session,
  instrumentId: number,
  preferredPhraseId?: number | null,
): SoundAuditionContext | null {
  const selected = preferredPhraseId == null ? null : resolveSoundAuditionContext(
    session, { kind: "shared", instrumentId, phraseId: preferredPhraseId }, null,
  );
  return selected?.hasMaterial ? selected : resolveSoundAuditionContext(
    session, { kind: "shared", instrumentId }, null,
  );
}

/** Use a shared sound's canonical phrase to compare candidate presets. The
 * returned graph and note schedule are independent of the project session. */
export function prepareSharedPresetAudition(
  session: Session,
  instrumentId: number,
  instrument: string,
  preferredPhraseId?: number | null,
): SharedPresetAudition | null {
  const context = sharedPresetContext(session, instrumentId, preferredPhraseId);
  if (!context) return null;
  const standalone = () => ({ ...prepareStandalonePresetAudition(instrument), trackId: 1 });
  if (!context.hasMaterial) return standalone();

  const track = context.session.tracks.find(({ id }) => id === context.trackId);
  const clip = track?.clips[0];
  if (!clip) return standalone();
  const notes = effectiveClipNotes(clip, Math.max(1, session.time_signature[0]));
  if (!notes.some((note) => !note.muted && Number.isInteger(note.pitch)
    && note.pitch >= 0 && note.pitch <= 127 && Number.isFinite(note.start_beats)
    && Number.isFinite(note.length_beats) && note.length_beats > 0)) {
    return standalone();
  }

  return {
    kind: "notes",
    trackId: context.trackId,
    session: {
      ...context.session,
      tracks: context.session.tracks.map((candidate) => candidate.id === context.trackId
        ? { ...candidate, instrument, drum_view: instrument.trimStart().startsWith("drum_kit(") || isKit(instrument) }
        : candidate),
    },
    notes,
    maxBeats: Math.min(8, Math.max(0.25, context.lengthBeats)),
    fallbackPitch: notes[0]?.pitch ?? 60,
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
