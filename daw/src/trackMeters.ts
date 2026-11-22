import { createSignal, onCleanup } from "solid-js";
import { listen } from "@tauri-apps/api/event";

interface TrackLevelPayload {
  track_id: number;
  l: number;
  r: number;
}

interface BusLevelPayload {
  bus_id: number;
  l: number;
  r: number;
}

export interface TrackMeters {
  /** Linear peak (0..1+) of `trackId` after its fader, or 0 when not playing. */
  level: (trackId: number) => number;
  /** Whether the engine has reported any track level yet. */
  ready: () => boolean;
}

export interface BusMeters {
  /** Linear peak (0..1+) of `busId` after its effects and its level in the
   *  master mix, or 0 when not playing. */
  level: (busId: number) => number;
}

/** Keep the louder channel of each level in `event`, by the id `idOf` reads.
 *  In a plain browser no event arrives and the map stays empty. */
function listenLevels<T extends { l: number; r: number }>(event: string, idOf: (level: T) => number) {
  const [levels, setLevels] = createSignal<Map<number, number>>(new Map());
  let unlisten: (() => void) | undefined;
  let disposed = false;
  void listen<T[]>(event, (e) => {
    const next = new Map<number, number>();
    for (const level of e.payload) next.set(idOf(level), Math.max(level.l, level.r));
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
  return levels;
}

/**
 * Per-track meters for the mixer and the track headers. The audio engine
 * measures every mixer strip after its fader while the song plays and sends
 * the levels with the playhead position, so a fader move shows at once.
 *
 * In a plain browser no levels arrive and `level()` stays at 0.
 */
export function createTrackMeters(opts: { playing: () => boolean }): TrackMeters {
  const levels = listenLevels<TrackLevelPayload>("transport://track-levels", (t) => t.track_id);
  const level = (trackId: number): number => (opts.playing() ? levels().get(trackId) ?? 0 : 0);
  return { level, ready: () => levels().size > 0 };
}

/**
 * Per-bus meters for the bus strips and the bus nodes of the patch canvas.
 * The engine sends them with the track levels while the song plays.
 *
 * In a plain browser no levels arrive and `level()` stays at 0.
 */
export function createBusMeters(opts: { playing: () => boolean }): BusMeters {
  const levels = listenLevels<BusLevelPayload>("transport://bus-levels", (b) => b.bus_id);
  return { level: (busId) => (opts.playing() ? levels().get(busId) ?? 0 : 0) };
}
