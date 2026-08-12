import { invoke } from "@tauri-apps/api/core";
import { createEffect, createSignal, type Accessor, type Setter } from "solid-js";

import type { Session } from "./types";

/** Emit the canonical Lovelace program represented by the current GUI model. */
export async function emitLaceSource(session: Session): Promise<string> {
  return await invoke<string>("emit_lace", { session });
}

/** Parse, import, and compile a draft before it can replace project state. */
export async function evaluateLaceSource(
  source: string,
  baseDir: string | null,
): Promise<Session> {
  return await invoke<Session>("evaluate_lace_source", { source, baseDir });
}

export interface LaceSourceDocument {
  source: Accessor<string>;
  setSource: Setter<string>;
  loading: Accessor<boolean>;
  error: Accessor<string | null>;
}

/** Keep the source pane synchronized with canonical GUI state while it is
 * open, ignoring stale IPC responses from earlier session revisions. */
export function createLaceSourceDocument(
  session: Accessor<Session | null>,
  active: Accessor<boolean>,
): LaceSourceDocument {
  const [source, setSource] = createSignal("");
  const [loading, setLoading] = createSignal(true);
  const [error, setError] = createSignal<string | null>(null);
  let generation = 0;

  createEffect(() => {
    const currentGeneration = ++generation;
    const current = session();
    if (!active() || !current) return;
    setLoading(true);
    setError(null);
    void emitLaceSource(current)
      .then((next) => {
        if (currentGeneration === generation) setSource(next);
      })
      .catch((cause) => {
        if (currentGeneration !== generation) return;
        const message = String(cause).replace(/^Error:\s*/, "");
        setError(
          message.includes("invoke") && message.includes("undefined")
            ? "The desktop source bridge is unavailable in this web preview."
            : message,
        );
      })
      .finally(() => {
        if (currentGeneration === generation) setLoading(false);
      });
  });

  return { source, setSource, loading, error };
}
