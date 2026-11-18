import { createSignal, onCleanup } from "solid-js";
import { listen } from "@tauri-apps/api/event";

interface TrackLevelPayload {
  track_id: number;
  l: number;
  r: number;
}

export interface TrackMeters {
  /** Linear peak (0..1+) of `trackId` after its fader, or 0 when not playing. */
  level: (trackId: number) => number;
  /** Whether the engine has reported any track level yet. */
  ready: () => boolean;
}

/**
 * Per-track meters for the mixer and the track headers. The audio engine
 * measures every mixer strip after its fader while the song plays and sends
 * the levels with the playhead position, so a fader move shows at once.
 *
 * In a plain browser no levels arrive and `level()` stays at 0.
 */
export function createTrackMeters(opts: { playing: () => boolean }): TrackMeters {
  const [levels, setLevels] = createSignal<Map<number, number>>(new Map());

  let unlisten: (() => void) | undefined;
  let disposed = false;
  void listen<TrackLevelPayload[]>("transport://track-levels", (e) => {
    const next = new Map<number, number>();
    for (const t of e.payload) next.set(t.track_id, Math.max(t.l, t.r));
    setLevels(next);
  })
    .then((stop) => {
      if (disposed) stop();
      else unlisten = stop;
    })
    .catch(() => {
      // No Tauri bridge (plain browser): the meters stay flat.
    });
  onCleanup(() => {
    disposed = true;
    unlisten?.();
  });

  const level = (trackId: number): number => (opts.playing() ? levels().get(trackId) ?? 0 : 0);

  return { level, ready: () => levels().size > 0 };
}
