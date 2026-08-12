import { createSignal } from "solid-js";

import type { Session } from "./types";

const MAX_HISTORY = 100;
/**
 * Two changes within this many milliseconds collapse into one history entry.
 * Drag interactions emit many setSession() calls in a tight loop — without
 * coalescing the user would have to undo 50 times to revert one drag.
 */
const COALESCE_MS = 400;

export interface SessionHistory {
  /** The current canonical session (Solid signal). */
  session: () => Session | null;
  /** Replace the entire session. Pushes a history entry unless coalesced. */
  setSession: (
    next: Session | null | ((prev: Session | null) => Session | null),
  ) => void;
  /** Replace without touching history (used when loading a project). */
  resetSession: (next: Session | null) => void;
  /** Replace history with a recovered draft that must remain visibly dirty. */
  restoreSession: (next: Session) => void;
  undo: () => void;
  redo: () => void;
  canUndo: () => boolean;
  canRedo: () => boolean;
  /** Force the next setSession to push a fresh history entry, regardless of timing. */
  beginTransaction: () => void;
  /**
   * True when the current session differs from the last saved/loaded state.
   * Because every edit produces a fresh session object, this is just a
   * reference comparison — and undoing back to the saved state clears it.
   */
  isDirty: () => boolean;
  /** Mark `session` as the current saved state (call after a successful save). */
  markSaved: (session: Session | null) => void;
}

export function createSessionHistory(initial: Session | null = null): SessionHistory {
  const [past, setPast] = createSignal<Session[]>([]);
  const [present, setPresent] = createSignal<Session | null>(initial);
  const [future, setFuture] = createSignal<Session[]>([]);
  const [saved, setSaved] = createSignal<Session | null>(initial);

  let lastPushAt = Number.NEGATIVE_INFINITY;
  let forceNextPush = false;

  function setSession(
    next: Session | null | ((prev: Session | null) => Session | null),
  ) {
    const cur = present();
    const computed = typeof next === "function" ? next(cur) : next;
    if (computed === cur) return;

    const now = performance.now();
    const shouldPush =
      forceNextPush || now - lastPushAt > COALESCE_MS;

    if (shouldPush && cur !== null) {
      setPast((p) => {
        const np = [...p, cur];
        return np.length > MAX_HISTORY ? np.slice(np.length - MAX_HISTORY) : np;
      });
      setFuture([]);
    }
    forceNextPush = false;
    lastPushAt = now;
    setPresent(computed);
  }

  function resetSession(next: Session | null) {
    setPast([]);
    setFuture([]);
    setPresent(next);
    setSaved(next);
    lastPushAt = performance.now();
  }

  function restoreSession(next: Session) {
    setPast([]);
    setFuture([]);
    setPresent(next);
    setSaved(null);
    lastPushAt = performance.now();
  }

  function undo() {
    const p = past();
    if (p.length === 0) return;
    const cur = present();
    if (cur !== null) setFuture((f) => [cur, ...f]);
    setPresent(p[p.length - 1]);
    setPast(p.slice(0, -1));
    lastPushAt = performance.now();
  }

  function redo() {
    const f = future();
    if (f.length === 0) return;
    const cur = present();
    if (cur !== null) {
      setPast((p) => {
        const np = [...p, cur];
        return np.length > MAX_HISTORY ? np.slice(np.length - MAX_HISTORY) : np;
      });
    }
    setPresent(f[0]);
    setFuture(f.slice(1));
    lastPushAt = performance.now();
  }

  return {
    session: present,
    setSession,
    resetSession,
    restoreSession,
    undo,
    redo,
    canUndo: () => past().length > 0,
    canRedo: () => future().length > 0,
    beginTransaction: () => {
      forceNextPush = true;
    },
    isDirty: () => present() !== saved(),
    markSaved: (session) => setSaved(session),
  };
}
