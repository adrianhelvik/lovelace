import { createSignal } from "solid-js";
import type { TrackPreview } from "./preview";
import type { Session } from "./types";

export interface PhrasePlaybackRequest {
  phraseId: number;
  session: Session;
  trackId: number;
  lengthBeats: number;
}

/** Owns one native scheduled-preview client. Library previews and live MIDI
 * have separate clients, so their preparation cannot steal phrase playback.
 * Stop invalidates both pending preparation and the visual playback clock. */
export function createPhrasePlayback(preview: TrackPreview | null) {
  const [playingId, setPlayingId] = createSignal<number | null>(null);
  const [positionBeats, setPositionBeats] = createSignal(0);
  let generation = 0;
  let disposed = false;
  let positionTimer: ReturnType<typeof setInterval> | undefined;
  let endTimer: ReturnType<typeof setTimeout> | undefined;

  function stop() {
    generation++;
    clearInterval(positionTimer);
    clearTimeout(endTimer);
    positionTimer = endTimer = undefined;
    setPlayingId(null);
    setPositionBeats(0);
    preview?.stopAll();
  }

  async function play(request: PhrasePlaybackRequest) {
    if (disposed) return false;
    stop();
    if (!preview || !Number.isFinite(request.lengthBeats) || request.lengthBeats <= 0 || !Number.isFinite(request.session.bpm) || request.session.bpm <= 0) return false;
    const token = generation;
    const ready = await preview.setTrack(request.session, request.trackId, "phrase");
    if (!ready || token !== generation || disposed) return false;
    const started = performance.now();
    const beatsPerMs = request.session.bpm / 60000;
    setPlayingId(request.phraseId);
    positionTimer = setInterval(() => setPositionBeats(Math.min(request.lengthBeats, (performance.now() - started) * beatsPerMs)), 30);
    endTimer = setTimeout(stop, request.lengthBeats / beatsPerMs);
    return true;
  }

  function dispose() {
    if (disposed) return;
    stop();
    disposed = true;
    preview?.dispose();
  }

  return { playingId, positionBeats, play, stop, dispose };
}
