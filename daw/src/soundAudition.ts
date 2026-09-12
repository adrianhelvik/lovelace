import { createSignal } from "solid-js";

import type { TrackPreview } from "./preview";
import type { Session } from "./types";

export interface SoundAuditionRequest {
  session: Session;
  trackId: number;
  lengthBeats: number;
  startBeat?: number;
}

const REFRESH_DEBOUNCE_MS = 50;

/** Loops the current sound editor phrase through the native scheduled-preview
 * path. Opening the editor is deliberately inert; callers explicitly start or
 * toggle playback and call refresh when the sound expression changes. */
export function createSoundAudition(
  createPreview: () => TrackPreview | null,
  getRequest: () => SoundAuditionRequest | null,
) {
  const [playing, setPlaying] = createSignal(false);
  const [busy, setBusy] = createSignal(false);
  let generation = 0;
  let wantsPlayback = false;
  let disposed = false;
  let loopTimer: ReturnType<typeof setTimeout> | undefined;
  let refreshTimer: ReturnType<typeof setTimeout> | undefined;
  let preview: TrackPreview | null = null;
  let loopStartedAt = 0;
  let loopStartBeat = 0;
  let loopBpm = 0;

  function clearTimers() {
    clearTimeout(loopTimer);
    clearTimeout(refreshTimer);
    loopTimer = refreshTimer = undefined;
  }

  function normalizedRequest(): SoundAuditionRequest | null {
    const request = getRequest();
    if (
      !request ||
      !Number.isInteger(request.trackId) ||
      request.trackId < 0 ||
      !Number.isFinite(request.lengthBeats) ||
      request.lengthBeats <= 0 ||
      !Number.isFinite(request.session.bpm) ||
      request.session.bpm <= 0
    ) return null;
    const startBeat = request.startBeat ?? 0;
    if (!Number.isFinite(startBeat) || startBeat < 0 || startBeat >= request.lengthBeats) return null;
    return { ...request, startBeat };
  }

  function retirePreview() {
    preview?.stopAll();
    preview?.dispose();
    preview = null;
  }

  async function prepare(token: number, resumeBeat?: number): Promise<boolean> {
    if (disposed || !wantsPlayback || token !== generation) return false;
    const request = normalizedRequest();
    if (!request) {
      if (token === generation) {
        wantsPlayback = false;
        setPlaying(false);
        setBusy(false);
        retirePreview();
      }
      return false;
    }
    preview ??= createPreview();
    if (!preview) {
      wantsPlayback = false;
      setPlaying(false);
      setBusy(false);
      return false;
    }

    const targetPreview = preview;
    const startBeat = resumeBeat === undefined
      ? request.startBeat ?? 0
      : ((resumeBeat % request.lengthBeats) + request.lengthBeats) % request.lengthBeats;
    setBusy(true);
    let ready = false;
    try {
      ready = await targetPreview.setTrack(
        request.session,
        request.trackId,
        "phrase",
        startBeat,
      );
    } catch (error: unknown) {
      console.error("sound audition preparation failed", error);
    }
    if (disposed || !wantsPlayback || token !== generation) {
      return false;
    }
    setBusy(false);
    if (!ready) {
      wantsPlayback = false;
      setPlaying(false);
      retirePreview();
      return false;
    }

    loopStartedAt = performance.now();
    loopStartBeat = startBeat;
    loopBpm = request.session.bpm;
    const beatsPerMs = request.session.bpm / 60_000;
    loopTimer = setTimeout(() => {
      loopTimer = undefined;
      void prepare(token).catch((error: unknown) => {
        console.error("sound audition loop failed", error);
      });
    }, (request.lengthBeats - startBeat) / beatsPerMs);
    return true;
  }

  function stop() {
    generation += 1;
    wantsPlayback = false;
    clearTimers();
    setPlaying(false);
    setBusy(false);
    retirePreview();
  }

  function start(): Promise<boolean> {
    if (disposed || wantsPlayback) return Promise.resolve(false);
    clearTimers();
    wantsPlayback = true;
    setPlaying(true);
    const token = ++generation;
    return prepare(token);
  }

  function toggle(): Promise<boolean> {
    if (wantsPlayback) {
      stop();
      return Promise.resolve(false);
    }
    return start();
  }

  function refresh() {
    if (disposed || !wantsPlayback) return;
    const token = ++generation;
    const latest = normalizedRequest();
    const absoluteBeat = loopBpm > 0
      ? loopStartBeat + (performance.now() - loopStartedAt) * loopBpm / 60_000
      : undefined;
    const resumeBeat = absoluteBeat === undefined || !latest
      ? undefined
      : ((absoluteBeat % latest.lengthBeats) + latest.lengthBeats) % latest.lengthBeats;
    clearTimers();
    setBusy(true);
    refreshTimer = setTimeout(() => {
      refreshTimer = undefined;
      retirePreview();
      void prepare(token, resumeBeat).catch((error: unknown) => {
        console.error("sound audition refresh failed", error);
      });
    }, REFRESH_DEBOUNCE_MS);
  }

  function dispose() {
    if (disposed) return;
    stop();
    disposed = true;
  }

  return { playing, busy, toggle, start, stop, refresh, dispose };
}
