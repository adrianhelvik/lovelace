import type { AudioEffectAudition } from "./presetAudition";
import { recordedAudioExpr, baseName } from "./recordingClip";

/** The most beats an audio preview plays (`for_audio_preview` in
 *  daw/src-tauri/src/session.rs). */
const PREVIEW_BEATS = 8;
const BEATS_PER_BAR = 4;

/** A preview that plays the audio file at `path` once, from its start, at its
 *  own speed, on a track of its own at `levelDb`. The song does not change.
 *
 *  The backend stops an audio preview after 8 beats. The tempo of this
 *  scratch session is slow enough that 8 beats hold the whole file, and a
 *  tempo does not change how fast an audio file plays. */
export function prepareFileAudition(path: string, seconds: number, levelDb: number): AudioEffectAudition {
  const length = Number.isFinite(seconds) && seconds > 0 ? seconds : 1;
  const bpm = Math.max(1, Math.min(120, Math.floor((PREVIEW_BEATS * 60 / length) * 1000) / 1000));
  const beats = length * bpm / 60;
  return {
    kind: "audio",
    session: {
      bpm, time_signature: [BEATS_PER_BAR, 4], master_volume: 1,
      tracks: [{
        id: 1, name: baseName(path) || "File", instrument: "sine(440)", volume: 10 ** (levelDb / 20),
        clips: [{ id: 1, start_bars: 0, length_bars: beats / BEATS_PER_BAR, notes: [], audio: recordedAudioExpr(path) }],
      }],
    },
    maxBeats: Math.min(PREVIEW_BEATS, Math.max(BEATS_PER_BAR, beats)),
  };
}
