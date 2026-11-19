// Live-edit-while-looping plumbing (DAW sprint 581).
//
// Small, framework-free helpers so the tricky bits — trailing-edge debounce
// and drop-stale render scheduling — are unit-testable in isolation from Solid
// and Tauri.

import type { Session } from "./types";

/** A trailing-edge debouncer: `trigger()` (re)starts the timer; `fn` fires once
 *  `delayMs` has elapsed with no further trigger. `cancel()` disarms it. */
export interface Debouncer {
  trigger: () => void;
  cancel: () => void;
  /** True while a fire is pending (armed but not yet fired). */
  pending: () => boolean;
}

export function createDebouncer(delayMs: number, fn: () => void): Debouncer {
  let timer: ReturnType<typeof setTimeout> | undefined;
  return {
    trigger() {
      if (timer !== undefined) clearTimeout(timer);
      timer = setTimeout(() => {
        timer = undefined;
        fn();
      }, delayMs);
    },
    cancel() {
      if (timer !== undefined) {
        clearTimeout(timer);
        timer = undefined;
      }
    },
    pending: () => timer !== undefined,
  };
}

/** Serialises background renders and drops stale ones.
 *
 *  `schedule()` bumps a generation counter and, if no render is in flight, starts
 *  one. `run(gen)` is invoked with the generation it is serving. If more edits
 *  arrive while a render runs, the counter keeps climbing; when the current
 *  render finishes, the scheduler re-runs exactly once more with the newest
 *  generation — so intermediate generations are dropped, never rendered, and the
 *  buffer that lands is always built from the latest session. At most one render
 *  runs at a time (no overlap, no wasted swaps). */
export interface SwapScheduler {
  schedule: () => void;
  isRunning: () => boolean;
  /** The latest generation requested (monotonic). */
  latestGen: () => number;
}

export function createSwapScheduler(
  run: (gen: number) => Promise<void>,
): SwapScheduler {
  let latest = 0;
  let running = false;

  async function pump() {
    running = true;
    try {
      let served = -1;
      // Keep serving until the generation we just ran is the newest one — i.e.
      // no edit arrived during that run. Otherwise loop once more with `latest`.
      while (served !== latest) {
        served = latest;
        await run(served);
      }
    } finally {
      running = false;
    }
  }

  return {
    schedule() {
      latest += 1;
      if (!running) void pump();
    },
    isRunning: () => running,
    latestGen: () => latest,
  };
}

/** True when the song in `b` renders the same as in `a`. Only the phrases
 *  that a clip of the song uses count, so an edit to a loose idea does not
 *  re-render the song. Edits replace the objects they change, so the check
 *  compares by identity. */
export function sameSongRender(a: Session | null, b: Session | null): boolean {
  if (a === b) return true;
  if (!a || !b) return false;
  const keys = new Set([...Object.keys(a), ...Object.keys(b)] as (keyof Session)[]);
  for (const key of keys) if (key !== "patterns" && a[key] !== b[key]) return false;
  const used = new Set(b.tracks.flatMap((track) => track.clips.map((clip) => clip.pattern_id)));
  const before = new Map((a.patterns ?? []).map((phrase) => [phrase.id, phrase]));
  return (b.patterns ?? []).every((phrase) => !used.has(phrase.id) || before.get(phrase.id) === phrase)
    && [...used].every((id) => id == null || (b.patterns ?? []).some((phrase) => phrase.id === id));
}
