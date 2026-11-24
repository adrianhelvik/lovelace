import { createSignal, type Accessor } from "solid-js";

import type { DocumentHistory } from "./history";

/** A sound a try can put on a track. */
export interface TrySound {
  expression: string;
  /** A sound picked from the library brings its name. */
  name?: string;
}

/** How a try ended. "interrupted" is a keep forced by a change made
 *  elsewhere, such as an edit in the arrangement or an undo. */
export type SoundTryEnd = "kept" | "reverted" | "interrupted";

export interface SoundTry {
  /** True between {@link begin} and the end of the try. */
  active: Accessor<boolean>;
  /** The sound the try started from. */
  original: Accessor<TrySound | null>;
  /** The sound the track has now, the last one stepped to. */
  tried: Accessor<TrySound | null>;
  /** Starts a try from `original`, the sound the track has now. A try
   *  already open is kept first. */
  begin: (original: TrySound) => void;
  /** Puts `sound` on the track, where the playing song plays it. */
  step: (sound: TrySound) => void;
  /** Ends the try with the tried sound: one undo step, or none when the
   *  track ends on the sound it started with. */
  keep: () => void;
  /** Ends the try with the track as it was, and the undo lists as they were. */
  revert: () => void;
}

type TryHistory = Pick<DocumentHistory<unknown>, "mark" | "revert" | "openStep" | "closeStep" | "onWillChange">;

/**
 * Trying sounds on a track while the song plays. Each step changes the
 * document, so the playing song swaps the track's sound. Every step joins one
 * open undo step, which a keep closes and a revert takes back.
 *
 * A change made elsewhere during the try (an edit, an undo or redo, opening
 * another project) would otherwise land in the open step, and a revert would
 * throw it away. Such a change keeps the try first, so it stays its own undo
 * step and nothing anyone did is lost.
 */
export function createSoundTry(options: {
  history: TryHistory;
  /** Sets the track's sound. It must change the document through `history`. */
  apply: (sound: TrySound) => void;
  onEnd?: (how: SoundTryEnd) => void;
}): SoundTry {
  const { history } = options;
  const [original, setOriginal] = createSignal<TrySound | null>(null);
  const [tried, setTried] = createSignal<TrySound | null>(null);
  let mark: ReturnType<TryHistory["mark"]> | null = null;
  let stopListening: (() => void) | null = null;
  /** True while the try's own step changes the document. */
  let stepping = false;
  /** The sounds of the open try, as the history listener reads them. */
  let from: TrySound | null = null;
  let to: TrySound | null = null;

  const same = (a: TrySound, b: TrySound) => a.expression === b.expression && (a.name ?? "") === (b.name ?? "");

  function finish(): ReturnType<TryHistory["mark"]> | null {
    const at = mark;
    mark = null;
    stopListening?.();
    stopListening = null;
    return at;
  }

  /** Closes the step, or reverts when the track is back where it started,
   *  so a try that changed nothing leaves no undo step. */
  function settle(at: ReturnType<TryHistory["mark"]>) {
    if (from && to && same(from, to)) history.revert(at);
    else history.closeStep();
  }

  function end(how: SoundTryEnd) {
    from = to = null;
    setOriginal(null);
    setTried(null);
    options.onEnd?.(how);
  }

  function keep() {
    const at = finish();
    if (!at) return;
    settle(at);
    end("kept");
  }

  return {
    active: () => original() != null,
    original,
    tried,
    begin(sound) {
      if (mark) keep();
      mark = history.mark();
      history.openStep();
      from = to = sound;
      setOriginal(sound);
      setTried(sound);
      stopListening = history.onWillChange((cause) => {
        if (stepping || !mark) return;
        const at = finish()!;
        // A reset replaces the whole history. There is no step to settle.
        if (cause !== "reset") settle(at);
        end("interrupted");
      });
    },
    step(sound) {
      if (!mark || !to || same(to, sound)) return;
      stepping = true;
      try {
        options.apply(sound);
      } finally {
        stepping = false;
      }
      to = sound;
      setTried(sound);
    },
    keep,
    revert() {
      const at = finish();
      if (!at) return;
      history.revert(at);
      end("reverted");
    },
  };
}
