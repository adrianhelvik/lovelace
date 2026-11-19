import { createSignal } from "solid-js";
import type { PlacementSource } from "./canvasPlacements";
import type { TrackPreview } from "./preview";
import type { Session } from "./types";

/** What the phrase player plays: a phrase, or one clip of a card heard by
 *  itself with the sound of its lane. A clip is the one the user pressed, and
 *  `name` is what the user calls it. */
export type PhraseSound =
  | { kind: "phrase"; id: number }
  | { kind: "region"; source: PlacementSource; phraseId: number | null; name: string };

export interface PhrasePlaybackRequest {
  sound: PhraseSound;
  session: Session;
  trackId: number;
  lengthBeats: number;
  startBeat?: number;
}

/** Owns one native scheduled-preview client. Library previews and live MIDI
 * have separate clients, so their preparation cannot steal phrase playback.
 * Stop invalidates both pending preparation and the visual playback clock. */
export function createPhrasePlayback(preview: TrackPreview | null) {
  /** The sound that is being prepared or plays. */
  const [active, setActive] = createSignal<PhraseSound | null>(null);
  const [positionBeats, setPositionBeats] = createSignal(0);
  const [lengthBeats, setLengthBeats] = createSignal(0);
  let generation = 0;
  let disposed = false;
  let positionTimer: ReturnType<typeof setInterval> | undefined;
  let endTimer: ReturnType<typeof setTimeout> | undefined;

  function stop() {
    generation++;
    clearInterval(positionTimer);
    clearTimeout(endTimer);
    positionTimer = endTimer = undefined;
    setActive(null);
    setPositionBeats(0);
    setLengthBeats(0);
    preview?.cancel();
  }

  async function play(request: PhrasePlaybackRequest) {
    if (disposed) return false;
    stop();
    if (!preview || !Number.isFinite(request.lengthBeats) || request.lengthBeats <= 0 || !Number.isFinite(request.session.bpm) || request.session.bpm <= 0) return false;
    const startBeat = Math.max(0, request.startBeat ?? 0);
    if (!Number.isFinite(startBeat) || startBeat >= request.lengthBeats) return false;
    const token = generation;
    setActive(request.sound);
    setPositionBeats(startBeat);
    setLengthBeats(request.lengthBeats);
    const ready = await preview.setTrack(request.session, request.trackId, "phrase", startBeat);
    if (token !== generation || disposed) return false;
    if (!ready) {
      stop();
      return false;
    }
    const started = performance.now();
    const beatsPerMs = request.session.bpm / 60000;
    positionTimer = setInterval(() => setPositionBeats(Math.min(request.lengthBeats, startBeat + (performance.now() - started) * beatsPerMs)), 30);
    endTimer = setTimeout(stop, (request.lengthBeats - startBeat) / beatsPerMs);
    return true;
  }

  function dispose() {
    if (disposed) return;
    stop();
    disposed = true;
    preview?.dispose();
  }

  return { active, positionBeats, lengthBeats, play, stop, dispose };
}

export type PhrasePlayback = ReturnType<typeof createPhrasePlayback>;
