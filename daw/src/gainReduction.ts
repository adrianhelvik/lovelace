import { createEffect, createSignal, on, onCleanup } from "solid-js";
import { listen } from "@tauri-apps/api/event";

/** Where an effect sits: on a track, on a bus or on the master. */
export type ReductionPlace = "track" | "bus" | "master";

/** One reading of the event `transport://gain-reduction`. */
export interface GainReductionReading {
  place: ReductionPlace;
  /** The track id for a track, the bus id for a bus, null for the master. */
  id: number | null;
  /** The effect's index in its owner's `effects`, counting switched-off ones. */
  effect: number;
  /** The band of a multiband compressor, null for any other effect. */
  band: number | null;
  /** The largest reduction since the previous reading, in dB, 0 or more. */
  db: number;
}

export interface GainReduction {
  /** The newest reduction in dB of one effect, or 0 when the song is not
   *  playing or no reading arrived. */
  reduction: (place: ReductionPlace, id: number | null, effect: number, band?: number | null) => number;
  /** The largest reduction since playback started, in dB. It stays after
   *  playback stops, and the next start clears it. */
  peak: (place: ReductionPlace, id: number | null, effect: number, band?: number | null) => number;
}

const keyOf = (place: ReductionPlace, id: number | null, effect: number, band: number | null | undefined) =>
  `${place}:${id ?? ""}:${effect}:${band ?? ""}`;

/**
 * The gain reduction of the compressors, limiters, clippers and gates on the
 * tracks, the buses and the master. While a song plays, the engine sends one
 * reading per effect with the track levels.
 *
 * In a plain browser no reading arrives, and every effect reads 0.
 */
export function createGainReduction(opts: { playing: () => boolean }): GainReduction {
  const [latest, setLatest] = createSignal<ReadonlyMap<string, number>>(new Map());
  const [peaks, setPeaks] = createSignal<ReadonlyMap<string, number>>(new Map());

  createEffect(on(opts.playing, (playing, before) => {
    if (playing && !before) { setLatest(new Map()); setPeaks(new Map()); }
  }));

  let unlisten: (() => void) | undefined;
  let disposed = false;
  void listen<GainReductionReading[]>("transport://gain-reduction", (event) => {
    const next = new Map<string, number>();
    const held = new Map(peaks());
    for (const reading of event.payload) {
      const key = keyOf(reading.place, reading.id, reading.effect, reading.band);
      const db = Math.max(0, reading.db);
      next.set(key, db);
      if (db > (held.get(key) ?? 0)) held.set(key, db);
    }
    setLatest(next);
    setPeaks(held);
  })
    .then((stop) => { if (disposed) stop(); else unlisten = stop; })
    .catch(() => {
      // No Tauri bridge (plain browser): the meters stay at 0.
    });
  onCleanup(() => { disposed = true; unlisten?.(); });

  return {
    reduction: (place, id, effect, band) => (opts.playing() ? latest().get(keyOf(place, id, effect, band)) ?? 0 : 0),
    peak: (place, id, effect, band) => peaks().get(keyOf(place, id, effect, band)) ?? 0,
  };
}

/** The owner of an effect chain, as the Track panel and the patch canvas
 *  name it. */
type ChainOwner = { kind: "track"; trackId: number } | { kind: "bus"; busId: number } | { kind: "master" } | { kind: "sound" | string };

/** The live reduction of effect `effect` of `owner`, by band. Undefined for
 *  an effect inside a sound, which the engine does not meter. */
export function meterOf(meters: GainReduction | undefined, owner: ChainOwner, effect: number):
  { reduction: (band?: number) => number; peak: (band?: number) => number } | undefined {
  if (!meters) return undefined;
  const at: [ReductionPlace, number | null] | null =
    owner.kind === "track" && "trackId" in owner ? ["track", owner.trackId]
      : owner.kind === "bus" && "busId" in owner ? ["bus", owner.busId]
        : owner.kind === "master" ? ["master", null] : null;
  if (!at) return undefined;
  const [place, id] = at;
  return {
    reduction: (band) => meters.reduction(place, id, effect, band),
    peak: (band) => meters.peak(place, id, effect, band),
  };
}
