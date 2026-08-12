import { invoke as tauriInvoke, isTauri } from "@tauri-apps/api/core";

import type { Session } from "./types";

const RECOVERY_VERSION = 1;
const BROWSER_RECOVERY_KEY = "lovelace-daw:recovery:v1";

type Invoke = <T>(command: string, args?: Record<string, unknown>) => Promise<T>;

export interface RecoverableSourceDraft {
  text: string;
  baseline: string;
}

export interface RecoveryDraft {
  version: number;
  /** Native storage stamps a monotonic sequence; browser fallback relies on
   * insertion order and does not need to provide one. */
  sequence?: number;
  session: Session;
  project_path: string | null;
  source_draft: RecoverableSourceDraft | null;
  updated_at_ms: number;
}

export interface RecoveryStore {
  get(): Promise<RecoveryDraft | null>;
  put(draft: RecoveryDraft): Promise<void>;
  clear(): Promise<void>;
}

function browserStorage(): Storage | null {
  try {
    return typeof window === "undefined" ? null : window.localStorage;
  } catch {
    return null;
  }
}

function validBrowserDraft(value: unknown): value is RecoveryDraft {
  if (value == null || typeof value !== "object") return false;
  const candidate = value as Partial<RecoveryDraft>;
  const sourceDraft = candidate.source_draft;
  const validSourceDraft =
    sourceDraft == null ||
    (typeof sourceDraft === "object" &&
      typeof sourceDraft.text === "string" &&
      typeof sourceDraft.baseline === "string");
  return (
    candidate.version === RECOVERY_VERSION &&
    typeof candidate.updated_at_ms === "number" &&
    (candidate.project_path == null ||
      typeof candidate.project_path === "string") &&
    validSourceDraft &&
    candidate.session != null &&
    typeof candidate.session === "object" &&
    Array.isArray(candidate.session.tracks)
  );
}

/** Native builds use the alternating, synced recovery files. The browser shell
 * keeps the same UX contract in localStorage so restart workflows remain
 * exercisable without pretending localStorage is the desktop durability path. */
export function createRecoveryStore(
  native = isTauri(),
  invokeImpl: Invoke = tauriInvoke,
  storage: Storage | null = browserStorage(),
): RecoveryStore {
  if (native) {
    return {
      get: () => invokeImpl<RecoveryDraft | null>("recovery_get"),
      put: (draft) => invokeImpl<void>("recovery_put", { draft }),
      clear: () => invokeImpl<void>("recovery_clear"),
    };
  }

  return {
    async get() {
      try {
        const raw = storage?.getItem(BROWSER_RECOVERY_KEY);
        if (!raw) return null;
        const parsed: unknown = JSON.parse(raw);
        return validBrowserDraft(parsed) ? parsed : null;
      } catch {
        return null;
      }
    },
    async put(draft) {
      storage?.setItem(BROWSER_RECOVERY_KEY, JSON.stringify(draft));
    },
    async clear() {
      storage?.removeItem(BROWSER_RECOVERY_KEY);
    },
  };
}

export interface RecoveryWriter {
  /** Replace the desired recovery state after a quiet editing window. `null`
   * means the project is safely saved and any prior draft should be removed. */
  schedule(draft: RecoveryDraft | null): void;
  /** Persist the latest desired state immediately, after any in-flight write. */
  flush(): Promise<void>;
  /** Cancel a pending snapshot and remove both recovery slots in write order. */
  clear(): Promise<void>;
  dispose(): void;
}

/** Debounced and serialized so an older slow snapshot can never finish after a
 * newer clear. This ordering is as important as the backend's atomic slots. */
export function createRecoveryWriter(
  store: RecoveryStore,
  delayMs = 750,
  reportError: (error: unknown) => void = (error) =>
    console.error("recovery snapshot failed", error),
): RecoveryWriter {
  let desired: RecoveryDraft | null | undefined;
  let timer: ReturnType<typeof setTimeout> | undefined;
  let tail: Promise<void> = Promise.resolve();

  function cancelTimer() {
    if (timer !== undefined) clearTimeout(timer);
    timer = undefined;
  }

  function enqueue(next: RecoveryDraft | null): Promise<void> {
    const write = () => (next == null ? store.clear() : store.put(next));
    const result = tail.then(write, write);
    tail = result.catch(() => {});
    return result;
  }

  function schedule(next: RecoveryDraft | null) {
    desired = next;
    cancelTimer();
    timer = setTimeout(() => {
      timer = undefined;
      void enqueue(next).catch(reportError);
    }, delayMs);
  }

  return {
    schedule,
    flush() {
      cancelTimer();
      return desired === undefined ? tail : enqueue(desired);
    },
    clear() {
      desired = null;
      cancelTimer();
      return enqueue(null);
    },
    dispose() {
      cancelTimer();
    },
  };
}

export function recoveryDraft(
  session: Session,
  projectPath: string | null,
  sourceDraft: RecoverableSourceDraft | null,
  now = Date.now(),
): RecoveryDraft {
  return {
    version: RECOVERY_VERSION,
    session,
    project_path: projectPath,
    source_draft: sourceDraft,
    updated_at_ms: now,
  };
}
