import type { Clip, Session } from "./types";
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
    const isStructural = (clip: Clip) => {
      const before = oldClips.get(clip.id);
      return !before || before.length_bars !== clip.length_bars
        || (before.audio ?? null) !== (clip.audio ?? null);
    };
    const fork = (clip: Clip, structural: boolean) => {
      const variation = createPhraseVariation(result, pattern.id);
      if (variation.phraseId == null) return;
      const reassigned = { ...variation.session,
        tracks: variation.session.tracks.map((track) => ({ ...track,
          clips: track.clips.map((item) => item.id === clip.id
            ? { ...item, pattern_id: variation.phraseId }
            : item) })) };
      result = updatePhraseContent(reassigned, variation.phraseId, {
        notes: clip.notes,
        audio: structural ? clip.audio : pattern.audio,
        lengthBeats: structural ? clip.length_bars * updated.time_signature[0] : pattern.length_beats,
      });
    };
    // Detach trimmed/split placements before a shared content edit propagates;
    // mixed batches must not overwrite the independently trimmed result.
    for (const clip of changed.filter(isStructural)) fork(clip, true);
    const contentEdits = changed.filter((clip) => !isStructural(clip));
    if (!contentEdits.length) continue;
    if (contentEdits.every((clip) => !notesDiffer(clip.notes, contentEdits[0]!.notes))) {
      result = updatePhraseNotes(result, pattern.id, contentEdits[0]!.notes);
    } else {
      // There is no single shared authority for divergent edits. Preserve every
      // result as an independent variation rather than choosing the first one.
      for (const clip of contentEdits) fork(clip, false);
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
