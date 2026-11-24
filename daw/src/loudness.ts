import { createEffect, createSignal, onCleanup } from "solid-js";
import { listen } from "@tauri-apps/api/event";

/** The master's loudness as the engine last measured it. Null means silence,
 *  or no reading because the transport does not play. */
export interface LoudnessReading {
  /** Loudness of the last 400 ms, in LUFS. */
  momentary: number | null;
  /** Loudness of the last 3 s, in LUFS. */
  shortTerm: number | null;
}

/** The payload of `transport://loudness`, which the engine sends ten times a
 *  second while the transport plays. */
interface LoudnessPayload {
  momentary_lufs: number | null;
  short_term_lufs: number | null;
}

/** The quiet end of the loudness bar, in LUFS. */
export const LOUDNESS_BAR_MIN = -40;
/** The loud end of the loudness bar, in LUFS. */
export const LOUDNESS_BAR_MAX = 0;

/** Common loudness targets, marked on the bar: broadcast (−23), streaming
 *  (−14) and loud masters (−9). */
export const LOUDNESS_MARKS: readonly number[] = [-23, -14, -9];

/** Where `lufs` sits on the loudness bar, from 0 at the quiet end to 1 at the
 *  loud end. Silence and values outside the range stay inside 0..1. */
export function loudnessBarFraction(lufs: number | null): number {
  if (lufs == null || !Number.isFinite(lufs)) return 0;
  const fraction = (lufs - LOUDNESS_BAR_MIN) / (LOUDNESS_BAR_MAX - LOUDNESS_BAR_MIN);
  return Math.min(1, Math.max(0, fraction));
}

const finiteOrNull = (value: number | null | undefined): number | null =>
  value != null && Number.isFinite(value) ? value : null;

const NO_READING: LoudnessReading = { momentary: null, shortTerm: null };

const [reading, setReading] = createSignal<LoudnessReading>(NO_READING);

/** How many mounted components read the loudness. */
let readers = 0;
/** Removes the event listener. Set while at least one component reads. */
let unsubscribe: (() => void) | undefined;

/** Listens to the engine's loudness events. Returns a function that removes
 *  the listener and clears the reading. */
function subscribe(): () => void {
  let removed = false;
  let remove: (() => void) | undefined;
  listen<LoudnessPayload>("transport://loudness", (event) => {
    setReading({
      momentary: finiteOrNull(event.payload.momentary_lufs),
      shortTerm: finiteOrNull(event.payload.short_term_lufs),
    });
  }).then(
    (unlisten) => {
      if (removed) unlisten();
      else remove = unlisten;
    },
    () => {
      // In a plain browser there is no Tauri bridge, and the reading stays empty.
    },
  );
  return () => {
    removed = true;
    remove?.();
    remove = undefined;
    setReading(NO_READING);
  };
}

/** The master's live loudness. Call it inside a component. The first caller
 *  starts the listener, and it stays until the last caller unmounts, so every
 *  readout shares one subscription. While `playing` is false the reading is
 *  empty, and a stop clears the stored value so the next start does not show
 *  an old number. */
export function useMasterLoudness(playing: () => boolean): () => LoudnessReading {
  readers += 1;
  if (readers === 1) unsubscribe = subscribe();
  onCleanup(() => {
    readers -= 1;
    if (readers === 0) {
      unsubscribe?.();
      unsubscribe = undefined;
    }
  });
  createEffect(() => {
    if (!playing()) setReading(NO_READING);
  });
  const current = () => (playing() ? reading() : NO_READING);
  return current;
}
