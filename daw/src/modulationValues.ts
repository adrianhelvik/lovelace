import { createEffect, createSignal, on, onCleanup } from "solid-js";
import { listen } from "@tauri-apps/api/event";
import type { ReductionPlace } from "./gainReduction";

/** One reading of the event `transport://modulation`. */
export interface ModulationReading {
  place: ReductionPlace;
  /** The track id for a track, the bus id for a bus, null for the master. */
  id: number | null;
  /** The effect's index in its owner's `effects`, counting switched-off ones. */
  effect: number;
  /** The index of the value in the effect's `params`. */
  param: number;
  /** The value the effect plays at, in the value's own unit. */
  value: number;
}

export interface ModulationValues {
  /** The newest value of one modulated value, or null when the song is not
   *  playing or no reading arrived. */
  value: (place: ReductionPlace, id: number | null, effect: number, param: number) => number | null;
}

const keyOf = (place: ReductionPlace, id: number | null, effect: number, param: number) => `${place}:${id ?? ""}:${effect}:${param}`;

/**
 * The values that modulators move on the effects of the tracks, the buses
 * and the master. While a song plays, the engine sends the value each one
 * plays at.
 *
 * In a plain browser no reading arrives, and every value reads null.
 */
export function createModulationValues(opts: { playing: () => boolean }): ModulationValues {
  const [latest, setLatest] = createSignal<ReadonlyMap<string, number>>(new Map());

  createEffect(on(opts.playing, (playing, before) => {
    if (playing && !before) setLatest(new Map());
  }));

  let unlisten: (() => void) | undefined;
  let disposed = false;
  void listen<ModulationReading[]>("transport://modulation", (event) => {
    const next = new Map<string, number>();
    for (const reading of event.payload) {
      if (Number.isFinite(reading.value)) next.set(keyOf(reading.place, reading.id, reading.effect, reading.param), reading.value);
    }
    setLatest(next);
  })
    .then((stop) => { if (disposed) stop(); else unlisten = stop; })
    .catch(() => {
      // No Tauri bridge (plain browser): nothing moves.
    });
  onCleanup(() => { disposed = true; unlisten?.(); });

  return {
    value: (place, id, effect, param) => (opts.playing() ? latest().get(keyOf(place, id, effect, param)) ?? null : null),
  };
}

/** The owner of an effect chain, as the Track panel and the patch canvas
 *  name it. */
type ChainOwner = { kind: "track"; trackId: number } | { kind: "bus"; busId: number } | { kind: "master" } | { kind: "sound"; trackId?: number } | { kind: string };

/** The live values of effect `effect` of `owner`, by value. Undefined for an
 *  effect inside a sound, which takes no modulator. */
export function modulationOf(values: ModulationValues | undefined, owner: ChainOwner, effect: number): ((param: number) => number | null) | undefined {
  if (!values) return undefined;
  const at: [ReductionPlace, number | null] | null =
    owner.kind === "track" && "trackId" in owner ? ["track", owner.trackId]
      : owner.kind === "bus" && "busId" in owner ? ["bus", owner.busId]
        : owner.kind === "master" ? ["master", null] : null;
  if (!at) return undefined;
  const [place, id] = at;
  return (param) => values.value(place, id, effect, param);
}
