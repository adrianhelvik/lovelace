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
  /** When the toast was last shown (ms since page load). */
  bornAt: number;
  /** How many times this message was shown while it stayed visible. */
  count: number;
}

const [toasts, setToasts] = createSignal<Toast[]>([]);
export const toastList = toasts;

let nextId = 1;
/** Errors stay longest, because the reader has to understand and act on them. */
const TTL_MS: Record<Toast["kind"], number> = { info: 3000, success: 3000, warn: 4500, error: 8000 };
const timers = new Map<number, ReturnType<typeof setTimeout>>();

function expireLater(id: number, ttlMs: number) {
  clearTimeout(timers.get(id));
  timers.set(id, setTimeout(() => dismissToast(id), ttlMs));
}

/** Push a toast onto the queue. A message identical to a visible toast
 *  refreshes that toast and raises its count instead of stacking a copy.
 *  Returns the id so the caller can dismiss early if it wants (rare). */
export function showToast(
  message: string,
  kind: Toast["kind"] = "info",
  ttlMs: number = TTL_MS[kind],
): number {
  const visible = toasts().find((t) => t.message === message && t.kind === kind);
  if (visible) {
    setToasts((cur) => cur.map((t) => t.id === visible.id
      ? { ...t, count: t.count + 1, bornAt: performance.now() }
      : t));
    expireLater(visible.id, ttlMs);
    return visible.id;
  }
  const id = nextId++;
  const t: Toast = { id, message, kind, bornAt: performance.now(), count: 1 };
  setToasts((cur) => [...cur, t]);
  expireLater(id, ttlMs);
  return id;
}

export function dismissToast(id: number): void {
  clearTimeout(timers.get(id));
  timers.delete(id);
  setToasts((cur) => cur.filter((t) => t.id !== id));
}
