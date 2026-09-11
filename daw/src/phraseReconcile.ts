import type { Session } from "./types";
import { notesDiffer } from "./sessionEdit";
import { updatePhraseNotes, updatePhraseContent, createPhraseVariation, createOrReuseInstrument, assignPhraseInstrument } from "./phraseWorkspace";

// Legacy arrangement commands still write clip caches. Admit those edits
// into the shared model at this single boundary so playback and UI agree.
export function reconcilePhraseEdits(previous: Session, updated: Session, selectedPhraseId: number | null = null): Session {
  if (previous === updated) return updated;
  let result = updated;
  const oldClips = new Map(previous.tracks.flatMap((track) => track.clips.map((clip) => [clip.id, clip] as const)));
  for (const pattern of previous.patterns ?? []) {
    const nextPattern = result.patterns?.find((item) => item.id === pattern.id);
    // A phrase-aware command already chose the new authority.
    if (!nextPattern || notesDiffer(pattern.notes, nextPattern.notes)
      || (pattern.audio ?? null) !== (nextPattern.audio ?? null)) continue;
    const clips = result.tracks.flatMap((track) => track.clips).filter((clip) => clip.pattern_id === pattern.id);
    const changed = clips.filter((clip) => {
      const before = oldClips.get(clip.id);
      return before?.pattern_id === pattern.id
        ? notesDiffer(before.notes, clip.notes) || (before.audio ?? null) !== (clip.audio ?? null)
        : !before && (notesDiffer(pattern.notes, clip.notes) || (pattern.audio ?? null) !== (clip.audio ?? null));
    });
    if (!changed.length) continue;
    const structural = changed.some((clip) => {
      const before = oldClips.get(clip.id);
      // Timeline trims and audio windows belong to the placement being edited.
      // A plain move/resize with no content change never enters `changed`.
      return !before || before.start_bars !== clip.start_bars
        || before.length_bars !== clip.length_bars
        || (before.audio ?? null) !== (clip.audio ?? null);
    });
    if (!structural) {
      result = updatePhraseNotes(result, pattern.id, changed[0]!.notes);
      continue;
    }
    // Split/crop pieces are independent phrases; untouched siblings keep
    // referencing the complete source phrase.
    for (const clip of changed) {
      const variation = createPhraseVariation(result, pattern.id);
      if (variation.phraseId == null) continue;
      const reassigned = { ...variation.session,
        tracks: variation.session.tracks.map((track) => ({ ...track,
          clips: track.clips.map((item) => item.id === clip.id
            ? { ...item, pattern_id: variation.phraseId }
            : item) })) };
      result = updatePhraseContent(reassigned, variation.phraseId, {
        notes: clip.notes,
        audio: clip.audio,
        lengthBeats: clip.length_bars * updated.time_signature[0],
      });
    }
  }
  for (const track of updated.tracks) {
    const before = previous.tracks.find((item) => item.id === track.id);
    if (!before || before.instrument === track.instrument) continue;
    const sound = previous.instruments?.find((item) => item.expression === before.instrument);
    if (!sound) continue;
    const candidates = previous.patterns?.filter((phrase) => phrase.instrument_id === sound.id
      && track.clips.some((clip) => clip.pattern_id === phrase.id)) ?? [];
    const target = candidates.find((phrase) => phrase.id === selectedPhraseId);
    const affected = target ? [target] : candidates;
    // A legacy lane instrument picker assigns a sound to its phrases; editing
    // the shared shelf itself is the explicit global definition-edit action.
    const created = createOrReuseInstrument(result, {
      name: track.name, expression: track.instrument,
      kind: track.instrument.trimStart().startsWith("drum_kit(") ? "drums" : "melodic",
    });
    result = created.session;
    for (const phrase of affected) {
      const currentPhrase = result.patterns?.find((item) => item.id === phrase.id);
      if (currentPhrase?.instrument_id === phrase.instrument_id) {
        result = assignPhraseInstrument(result, phrase.id, created.instrumentId).session;
      }
    }
  }
  return result;
}
