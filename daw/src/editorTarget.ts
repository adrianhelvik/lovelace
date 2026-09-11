import type { Clip, Session } from "./types";

export type EditorTarget =
  | { kind: "phrase"; phraseId: number }
  | { kind: "clip"; clipId: number };

export const phraseEditorTarget = (phraseId: number): EditorTarget => ({ kind: "phrase", phraseId });
export const clipEditorTarget = (clipId: number): EditorTarget => ({ kind: "clip", clipId });

export function phraseIdForEditor(target: EditorTarget | null): number | null {
  return target?.kind === "phrase" ? target.phraseId : null;
}

export function clipIdForEditor(target: EditorTarget | null): number | null {
  return target?.kind === "clip" ? target.clipId : null;
}

/** Project canonical phrase content into the Clip-shaped piano-roll contract.
 * The id is payload-only; editor identity remains the discriminated target. */
export function phraseEditorClip(session: Session, phraseId: number): Clip | undefined {
  const phrase = session.patterns?.find(({ id }) => id === phraseId);
  if (!phrase) return undefined;
  return {
    id: phraseId,
    pattern_id: phraseId,
    name: phrase.name,
    start_bars: 0,
    length_bars: phrase.length_beats / Math.max(1, session.time_signature[0]),
    loop_unit_beats: phrase.length_beats,
    notes: phrase.notes,
    audio: phrase.audio,
  };
}
