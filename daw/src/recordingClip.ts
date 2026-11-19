//! Pure geometry for turning a finished microphone capture into an audio clip
//! (sprint 567). Kept free of Tauri/Solid so the placement math is unit-tested
//! in isolation — the same reason `audioTrim.ts` exists.

import type { RecordResult } from "./project";
import { tempoMapOf, type SongTiming } from "./tempoMap";
import type { Clip, Session } from "./types";

/** Escape a filesystem path for embedding inside a `file("…")` Lovelace
 *  expression: backslashes first, then double-quotes. Mirrors the escaping
 *  `App.handleAddAudioClip` does for an imported WAV. */
export function escapeAudioPath(path: string): string {
  return path.replace(/\\/g, "\\\\").replace(/"/g, '\\"');
}

/** The `file("…")` audio expression for a recorded WAV. */
export function recordedAudioExpr(path: string): string {
  return `file("${escapeAudioPath(path)}")`;
}

/** Filename (no directory, no extension) of a path, for the clip's name. */
export function baseName(path: string): string {
  const slash = Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\"));
  return (slash >= 0 ? path.slice(slash + 1) : path).replace(/\.[^.]+$/, "");
}

/** Build the audio clip for a finished capture: it starts at the transport
 *  beat where recording began (converted to bars) and ends at the beat where
 *  the recorded audio ends, so its waveform fills the clip. Both go through
 *  the song's tempo map, so a take across a tempo change still fits.
 *
 *  Latency: `start_beat` is taken verbatim from the transport clock at the
 *  moment recording started; `latency_hint_ms` (currently 0) is subtracted
 *  from the start when non-zero, the single documented hook for a future
 *  round-trip-latency calibration pass (see the sprint doc).
 */
export function recordedClip(
  id: number,
  result: RecordResult,
  timing: SongTiming,
): Clip {
  const map = tempoMapOf(timing);
  const beatsPerBar = timing.time_signature[0];
  const startSeconds = Math.max(0, map.secondsAt(result.start_beat) - result.latency_hint_ms / 1000);
  const startBeat = map.beatAt(startSeconds);
  const lengthBeats = map.beatAt(startSeconds + result.duration_secs) - startBeat;
  const startBars = beatsPerBar > 0 ? startBeat / beatsPerBar : 0;
  const lengthBars =
    beatsPerBar > 0 ? Math.max(0.25, lengthBeats / beatsPerBar) : 1;
  return {
    id,
    start_bars: startBars,
    length_bars: lengthBars,
    notes: [],
    audio: recordedAudioExpr(result.path),
    name: baseName(result.path),
  };
}

/** Attach a recovered microphone prefix to the exact lane it was armed for.
 * Recovery never guesses another destination: the Session snapshot and target
 * id were published together, so a missing target indicates inconsistent data
 * that should remain recoverable instead of being silently misplaced. */
export function attachRecoveredRecording(
  session: Session,
  targetTrackId: number,
  result: RecordResult,
): { session: Session; clip: Clip } | null {
  const target = session.tracks.find(
    (track) => track.id === targetTrackId && !track.is_group,
  );
  if (!target) return null;
  const id =
    session.tracks.reduce(
      (max, track) =>
        track.clips.reduce((clipMax, clip) => Math.max(clipMax, clip.id), max),
      0,
    ) + 1;
  const clip = recordedClip(id, result, session);
  return {
    session: {
      ...session,
      tracks: session.tracks.map((track) =>
        track.id === targetTrackId
          ? { ...track, clips: [...track.clips, clip] }
          : track,
      ),
    },
    clip,
  };
}
