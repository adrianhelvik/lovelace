// The lines the piano roll draws where a sound glides from one note to the
// next. They follow the rule the engine plays (`src/audio/synth_voice.rs`):
// each note slides from the note started before it, over the glide time,
// and with "only on overlapping notes" only when a note is still held as it
// starts.

import type { Voicing } from "./synthShape";
import type { Note } from "./types";

/** One glide: the pitch moves from `fromPitch` to `toPitch` between
 *  `startBeat` and `endBeat`. */
export interface GlideLine {
  fromPitch: number;
  toPitch: number;
  startBeat: number;
  endBeat: number;
}

/** The glides `notes` play on a sound with `voicing`, at `bpm`. */
export function glideLines(notes: readonly Note[], voicing: Voicing, bpm: number): GlideLine[] {
  if (voicing.glide <= 0) return [];
  const beats = (voicing.glide * Math.max(1, bpm)) / 60;
  const played = notes.filter((n) => !n.muted).slice().sort((a, b) => a.start_beats - b.start_beats);
  const lines: GlideLine[] = [];
  for (const [i, note] of played.entries()) {
    const last = played[i - 1];
    if (last === undefined) continue;
    const overlapping = played.slice(0, i).some((n) => n.start_beats + n.length_beats > note.start_beats);
    if (voicing.legatoGlide && !overlapping) continue;
    if (last.pitch === note.pitch) continue;
    lines.push({ fromPitch: last.pitch, toPitch: note.pitch, startBeat: note.start_beats, endBeat: note.start_beats + beats });
  }
  return lines;
}
