import type { Clip } from "./types";

const EPSILON = 1e-9;

/** Remove notes outside the clip and shorten notes that cross its end. */
export function cropClipNotesToSpan(clip: Clip, beatsPerBar: number): Clip {
  const span = clip.length_bars * beatsPerBar;
  const notes = clip.notes
    .map((note) => {
      const start = Math.max(0, note.start_beats);
      if (start >= span - EPSILON) return null;
      const end = Math.min(start + note.length_beats, span);
      if (end <= start + EPSILON) return null;
      return { ...note, start_beats: start, length_beats: end - start };
    })
    .filter((note): note is NonNullable<typeof note> => note !== null);
  return { ...clip, notes };
}

/** Size a clip to the smallest whole-bar span containing its audible notes. */
export function fitClipLengthToNotes(clip: Clip, beatsPerBar: number): Clip {
  if (clip.notes.length === 0) return clip;
  const contentEnd = clip.notes.reduce(
    (end, note) => note.muted ? end : Math.max(end, Math.max(0, note.start_beats) + Math.max(0, note.length_beats)),
    0,
  );
  if (contentEnd <= EPSILON) return clip;
  const bars = Math.max(1, Math.ceil(contentEnd / beatsPerBar - EPSILON));
  return Math.abs(bars - clip.length_bars) < EPSILON ? clip : { ...clip, length_bars: bars };
}

/** Move a non-looping clip to its first audible note without changing playback. */
export function trimClipLeadingSilence(clip: Clip, beatsPerBar: number): Clip {
  if (clip.loop || clip.notes.length === 0) return clip;
  const earliest = Math.min(...clip.notes.filter((note) => !note.muted).map((note) => note.start_beats));
  if (!Number.isFinite(earliest) || earliest < 1e-6) return clip;
  const shiftBars = earliest / beatsPerBar;
  const lengthBars = clip.length_bars - shiftBars;
  if (lengthBars < 1 / 64) return clip;
  return {
    ...clip,
    start_bars: clip.start_bars + shiftBars,
    length_bars: lengthBars,
    notes: clip.notes.map((note) => ({ ...note, start_beats: Math.max(0, note.start_beats - earliest) })),
  };
}
