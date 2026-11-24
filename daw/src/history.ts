import { createSignal } from "solid-js";

import type { Session } from "./types";

const MAX_HISTORY = 100;
/**
 * Two changes within this many milliseconds collapse into one history entry.
 * Drag interactions emit many setSession() calls in a tight loop — without
 * coalescing the user would have to undo 50 times to revert one drag.
 */
const COALESCE_MS = 400;

export interface DocumentHistory<T> {
  /** The current canonical session (Solid signal). */
  session: () => T | null;
  /** Replace the entire session. Pushes a history entry unless coalesced. */
  setSession: (
    next: T | null | ((prev: T | null) => T | null),
  ) => void;
  /** Replace without touching history (used when loading a project). */
  resetSession: (next: T | null) => void;
  /** Replace history with a recovered draft that must remain visibly dirty. */
  restoreSession: (next: T) => void;
  undo: () => void;
  redo: () => void;
  canUndo: () => boolean;
  canRedo: () => boolean;
  /** Force the next setSession to push a fresh history entry, regardless of
   *  timing. Inside an open step it does nothing, so the step stays one. */
  beginTransaction: () => void;
  /**
   * Start one undo step that stays open until {@link closeStep}. Every change
   * in between joins it, however long the user pauses. A pointer gesture
   * (press to release) uses this so it undoes as one step.
   */
  openStep: () => void;
  /** End the step from {@link openStep}. The next change starts a new step. */
  closeStep: () => void;
  /** True between {@link openStep} and {@link closeStep}. */
  stepOpen: () => boolean;
  /**
   * Change only how the document is shown, such as a folded group. It is no
   * undo step, and undo and redo keep it.
   */
  setView: (next: (prev: T) => T) => void;
  /**
   * True when the current session differs from the last saved/loaded state.
   * Because every edit produces a fresh session object, this is just a
   * reference comparison — and undoing back to the saved state clears it.
   */
  isDirty: () => boolean;
  /** Mark `session` as the current saved state (call after a successful save). */
  markSaved: (session: T | null) => void;
  /** The document and its undo and redo lists as they are now. */
  mark: () => HistoryMark;
  /** Put the document and its lists back to `mark`, as if nothing happened
   *  since. A drag cancelled with Escape uses it. */
  revert: (mark: HistoryMark) => void;
  /**
   * Calls `listener` just before the document changes: an edit that changes
   * it, an undo or redo that has a step to take, or a reset. The listener may
   * close an open step or revert to a mark, and the change then applies on
   * top of that. Returns the function that stops listening.
   */
  onWillChange: (listener: (cause: HistoryChange) => void) => () => void;
}

/** What is about to change the document, for {@link DocumentHistory.onWillChange}. */
export type HistoryChange = "edit" | "undo" | "redo" | "reset";

/** A moment in a history, from {@link DocumentHistory.mark}. */
export interface HistoryMark { readonly kind: "history-mark" }

export type SessionHistory = DocumentHistory<Session>;

export function createDocumentHistory<T>(
  initial: T | null = null,
  /** `restored` with the view of `shown`, so undo and redo keep the view. */
  keepView?: (shown: T, restored: T) => T,
): DocumentHistory<T> {
  const [past, setPast] = createSignal<T[]>([]);
  const [present, setPresent] = createSignal<T | null>(initial);
  const [future, setFuture] = createSignal<T[]>([]);
  const [saved, setSaved] = createSignal<T | null>(initial);

  let lastPushAt = Number.NEGATIVE_INFINITY;
  let forceNextPush = false;
  let stepOpen = false;
  const listeners = new Set<(cause: HistoryChange) => void>();
  function willChange(cause: HistoryChange) {
    for (const listener of [...listeners]) listener(cause);
  }

  function setSession(
    next: T | null | ((prev: T | null) => T | null),
  ) {
    const apply = (prev: T | null) => typeof next === "function"
      ? (next as (prev: T | null) => T | null)(prev)
      : next;
    let cur = present();
    let computed = apply(cur);
    if (computed === cur) return;
    if (listeners.size > 0) {
      willChange("edit");
      // A listener that put the document back gets the edit on top of that.
      if (present() !== cur) {
        cur = present();
        computed = apply(cur);
        if (computed === cur) return;
      }
    }

    const now = performance.now();
    const shouldPush =
      forceNextPush || (!stepOpen && now - lastPushAt > COALESCE_MS);

    if (shouldPush && cur !== null) {
      setPast((p) => {
        const np = [...p, cur];
        return np.length > MAX_HISTORY ? np.slice(np.length - MAX_HISTORY) : np;
      });
    }
    // Any edit after undo starts a new branch, even when rapid edits are being
    // coalesced. Keeping redo entries here could later restore abandoned work.
    setFuture([]);
    forceNextPush = false;
    lastPushAt = now;
    setPresent(() => computed);
  }

  function resetSession(next: T | null) {
    willChange("reset");
    setPast([]);
    setFuture([]);
    setPresent(() => next);
    setSaved(() => next);
    lastPushAt = performance.now();
    forceNextPush = true;
    stepOpen = false;
  }

  function restoreSession(next: T) {
    willChange("reset");
    setPast([]);
    setFuture([]);
    setPresent(() => next);
    setSaved(null);
    lastPushAt = performance.now();
    forceNextPush = true;
    stepOpen = false;
  }

  const withView = (cur: T | null, restored: T | null | undefined): T | null =>
    cur != null && restored != null && keepView ? keepView(cur, restored) : restored ?? null;

  function undo() {
    if (past().length === 0) return;
    willChange("undo");
    const p = past();
    if (p.length === 0) return;
    const cur = present();
    if (cur !== null) setFuture((f) => [cur, ...f]);
    setPresent(() => withView(cur, p[p.length - 1]));
    setPast(p.slice(0, -1));
    lastPushAt = performance.now();
    forceNextPush = true;
  }

  function redo() {
    if (future().length === 0) return;
    willChange("redo");
    const f = future();
    if (f.length === 0) return;
    const cur = present();
    if (cur !== null) {
      setPast((p) => {
        const np = [...p, cur];
        return np.length > MAX_HISTORY ? np.slice(np.length - MAX_HISTORY) : np;
      });
    }
    setPresent(() => withView(cur, f[0]));
    setFuture(f.slice(1));
    lastPushAt = performance.now();
    forceNextPush = true;
  }

  type Snapshot = HistoryMark & { present: T | null; past: T[]; future: T[] };
  function mark(): HistoryMark {
    const snapshot: Snapshot = { kind: "history-mark", present: present(), past: past(), future: future() };
    return snapshot;
  }
  function revert(at: HistoryMark) {
    const snapshot = at as Snapshot;
    stepOpen = false;
    forceNextPush = true;
    if (present() === snapshot.present && past() === snapshot.past) return;
    setPast(snapshot.past);
    setFuture(snapshot.future);
    setPresent(() => snapshot.present);
  }

  return {
    mark,
    revert,
    onWillChange: (listener) => {
      listeners.add(listener);
      return () => { listeners.delete(listener); };
    },
    session: present,
    setSession,
    resetSession,
    restoreSession,
    undo,
    redo,
    canUndo: () => past().length > 0,
    canRedo: () => future().length > 0,
    beginTransaction: () => {
      // An open step holds every change until it closes.
      if (!stepOpen) forceNextPush = true;
    },
    openStep: () => {
      forceNextPush = true;
      stepOpen = true;
    },
    closeStep: () => {
      if (!stepOpen) return;
      stepOpen = false;
      forceNextPush = true;
    },
    stepOpen: () => stepOpen,
    setView: (next) => {
      const cur = present();
      if (cur === null) return;
      const computed = next(cur);
      if (computed !== cur) setPresent(() => computed);
    },
    isDirty: () => present() !== saved(),
    markSaved: (session) => setSaved(() => session),
  };
}

export function createSessionHistory(initial: Session | null = null): SessionHistory {
  return createDocumentHistory(initial);
}
