import { vi } from "vitest";

/** A function that returns a promise rejected with `reason` as it is, which
 *  need not be an `Error`: Tauri rejects `invoke` with the backend's message
 *  string. */
export function rejectedWith(reason: unknown): () => Promise<never> {
  return vi.fn<() => Promise<never>>().mockRejectedValue(reason);
}
