import { createEffect, createSignal, onCleanup } from "solid-js";
import { invoke } from "@tauri-apps/api/core";

import type { Session } from "./types";

/** Buckets per second carried by each track envelope — matches the backend's
 *  `METER_HZ` and the `transport://position` event rate, so bucket `i` lines up
 *  with the playhead at `i / METER_HZ` seconds. */
const METER_HZ = 30;

/** Debounce before re-analysing after the session changes — keeps editing
 *  responsive (the meters just run a touch stale until the dust settles). */
const REANALYSE_DEBOUNCE_MS = 450;

interface TrackLevelsPayload {
  track_id: number;
  peaks: number[];
}

export interface TrackMeters {
  /** Linear peak (0..1+) for `trackId` at the current playhead, or 0 when not
   *  playing / no analysis available yet. */
  level: (trackId: number) => number;
  /** Whether a per-track envelope is currently loaded. */
  ready: () => boolean;
}

/**
 * Per-track playback meters for the mixer. The backend renders each track's
 * isolated stem and returns a peak envelope; we read the bucket under the
 * playhead. Analysis only runs while `active()` (the mixer is open) and is
 * re-run — immediately on open, debounced on later edits — so the meters track
 * what plays without paying the N-stem render cost when the mixer is shut.
 *
 * Note: this only works inside the Tauri shell (it `invoke`s a command); in a
 * plain browser `level()` just stays at 0, which degrades gracefully.
 */
export function createTrackMeters(opts: {
  session: () => Session | null;
  active: () => boolean;
  /** Playback position in seconds. */
  positionSeconds: () => number;
  playing: () => boolean;
}): TrackMeters {
  const [envelopes, setEnvelopes] = createSignal<Map<number, Float32Array>>(new Map());
  let lastAnalysedSig: string | null = null;
  let pending: ReturnType<typeof setTimeout> | undefined;
  // Bumped on each analyse() so a slow render that resolves after a newer one
  // started can't clobber the fresher result.
  let generation = 0;

  async function analyse() {
    const s = opts.session();
    if (!s) return;
    const sig = JSON.stringify(s);
    if (sig === lastAnalysedSig) return;
    lastAnalysedSig = sig; // optimistic — a concurrent edit changes the sig again
    const gen = ++generation;
    try {
      const res = await invoke<TrackLevelsPayload[]>("analyze_levels", { session: s });
      if (gen !== generation) return; // superseded by a newer analyse()
      const m = new Map<number, Float32Array>();
      for (const r of res) m.set(r.track_id, Float32Array.from(r.peaks));
      setEnvelopes(m);
    } catch {
      // No Tauri bridge (plain browser) or a render error — leave the meters
      // flat and let a later edit retry.
      if (gen === generation) lastAnalysedSig = null;
    }
  }

  let wasActive = false;
  createEffect(() => {
    const isActive = opts.active();
    opts.session(); // track edits so we re-schedule a re-analyse
    if (!isActive) {
      wasActive = false;
      clearTimeout(pending);
      return;
    }
    const justOpened = !wasActive;
    wasActive = true;
    clearTimeout(pending);
    pending = setTimeout(() => void analyse(), justOpened ? 0 : REANALYSE_DEBOUNCE_MS);
  });

  onCleanup(() => clearTimeout(pending));

  const level = (trackId: number): number => {
    if (!opts.playing()) return 0;
    const env = envelopes().get(trackId);
    if (!env || env.length === 0) return 0;
    const i = Math.floor(opts.positionSeconds() * METER_HZ);
    return env[Math.min(env.length - 1, Math.max(0, i))] ?? 0;
  };

  return { level, ready: () => envelopes().size > 0 };
}
