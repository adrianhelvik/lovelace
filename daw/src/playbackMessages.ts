/** Sentences for playback failures that `previewErrorMessage` in `preview.ts`
 *  does not cover: the transport's errors and a cancelled take. The engine's
 *  own words stay out of them, and the caller keeps those words in a title
 *  attribute. */

/** Whether the engine reports an audio file it cannot find. */
export function isMissingAudioError(raw: string): boolean {
  return raw.includes("failed to load the audio file") && /no such file|os error 2|not found|cannot find/i.test(raw);
}

/** The sentence for an error that the transport reports. */
export function transportErrorSentence(raw: string): string {
  if (raw.includes("session has no tracks")) return "This song has no tracks yet. Drop an audio file or a phrase on it, then press Play.";
  if (raw.includes("musical fraction")) return "A clip in this song has a length that cannot be played. Snap the clip to the grid, then press Play.";
  if (isMissingAudioError(raw)) return "An audio file of this song is missing, so its track is silent.";
  // A track whose sound fails to build plays as silence, and the rest plays on.
  if (raw.startsWith("render:")) return "One sound in this song could not be built, so its track is silent. Undo the last sound change, or open the sound to fix it.";
  return "The audio engine reported a problem, so playback may have stopped. Press Play to try again.";
}

/** The message for a take that a press of Play or Stop cancelled before it
 *  began to record. */
export const TAKE_CANCELLED = "Since Play or Stop was pressed during the count-in, the take was cancelled.";
