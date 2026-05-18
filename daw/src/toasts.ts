import { createSignal } from "solid-js";

/** A transient notification surfaced in the top-right corner. Used for
 *  feedback that doesn't need to interrupt the user (e.g. "Removed 3 empty
 *  clips") — picks up where `alert()` left off, but without modality. */
export interface Toast {
  id: number;
  message: string;
  /** `info` → muted accent, `warn` → amber, `success` → accent-bright,
   *  `error` → red. Same palette the rest of the app uses. */
  kind: "info" | "success" | "warn" | "error";
  /** When the toast was opened (ms since epoch). The host removes it after
   *  ~3s. */
  bornAt: number;
}

const [toasts, setToasts] = createSignal<Toast[]>([]);
export const toastList = toasts;

let nextId = 1;
const DEFAULT_TTL_MS = 3000;

/** Push a toast onto the queue. Returns the id so the caller can dismiss
 *  early if it wants (rare). */
export function showToast(
  message: string,
  kind: Toast["kind"] = "info",
  ttlMs: number = DEFAULT_TTL_MS,
): number {
  const id = nextId++;
  const t: Toast = { id, message, kind, bornAt: performance.now() };
  setToasts((cur) => [...cur, t]);
  if (typeof window !== "undefined") {
    window.setTimeout(() => dismissToast(id), ttlMs);
  }
  return id;
}

export function dismissToast(id: number): void {
  setToasts((cur) => cur.filter((t) => t.id !== id));
}
