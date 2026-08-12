import { describe, expect, it, vi } from "vitest";

import {
  createRecoveryStore,
  createRecoveryWriter,
  recoveryDraft,
  type RecoveryDraft,
  type RecoveryStore,
} from "./recovery";
import type { Session } from "./types";

const session: Session = {
  bpm: 120,
  time_signature: [4, 4],
  tracks: [],
};

function memoryStorage(): Storage {
  const values = new Map<string, string>();
  return {
    get length() {
      return values.size;
    },
    clear: () => values.clear(),
    getItem: (key) => values.get(key) ?? null,
    key: (index) => [...values.keys()][index] ?? null,
    removeItem: (key) => void values.delete(key),
    setItem: (key, value) => void values.set(key, value),
  };
}

describe("crash recovery", () => {
  it("round-trips the browser-shell recovery contract and clears explicitly", async () => {
    const store = createRecoveryStore(false, vi.fn(), memoryStorage());
    const draft = recoveryDraft(
      session,
      null,
      { text: "song draft {}", baseline: "song baseline {}" },
      42,
    );

    await store.put(draft);
    await expect(store.get()).resolves.toEqual(draft);
    await store.clear();
    await expect(store.get()).resolves.toBeNull();
  });

  it("ignores a malformed browser recovery instead of blocking startup", async () => {
    const storage = memoryStorage();
    storage.setItem(
      "lovelace-daw:recovery:v1",
      JSON.stringify({
        version: 1,
        updated_at_ms: 42,
        project_path: null,
        source_draft: {},
        session,
      }),
    );
    const store = createRecoveryStore(false, vi.fn(), storage);
    await expect(store.get()).resolves.toBeNull();
  });

  it("round-trips a cumulative interrupted-recording prefix", async () => {
    const store = createRecoveryStore(false, vi.fn(), memoryStorage());
    const recording = {
      segment_paths: ["/private/recovery/segment-1.wav", "/private/recovery/segment-2.wav"],
      target_track_id: 7,
      sample_rate: 48_000,
      channels: 2,
      duration_secs: 4,
      start_beat: 8,
      latency_hint_ms: 0,
    };
    const draft = recoveryDraft(session, null, null, 42, recording);

    await store.put(draft);
    await expect(store.get()).resolves.toEqual(draft);
  });

  it("collapses an edit burst to the newest snapshot", async () => {
    vi.useFakeTimers();
    const writes: RecoveryDraft[] = [];
    const store: RecoveryStore = {
      get: async () => null,
      put: async (draft) => void writes.push(draft),
      clear: async () => {},
    };
    const writer = createRecoveryWriter(store, 750);
    writer.schedule(recoveryDraft(session, null, null, 1));
    writer.schedule(recoveryDraft(session, null, null, 2));

    vi.advanceTimersByTime(749);
    expect(writes).toEqual([]);
    vi.advanceTimersByTime(1);
    await vi.runAllTimersAsync();
    expect(writes.map((draft) => draft.updated_at_ms)).toEqual([2]);
    writer.dispose();
    vi.useRealTimers();
  });

  it("serializes clear after an already-started snapshot", async () => {
    let finishPut!: () => void;
    const events: string[] = [];
    const store: RecoveryStore = {
      get: async () => null,
      put: async () => {
        events.push("put:start");
        await new Promise<void>((resolve) => {
          finishPut = resolve;
        });
        events.push("put:end");
      },
      clear: async () => void events.push("clear"),
    };
    const writer = createRecoveryWriter(store, 0);
    writer.schedule(recoveryDraft(session, null, null, 1));
    await new Promise((resolve) => setTimeout(resolve, 0));
    const clearing = writer.clear();
    expect(events).toEqual(["put:start"]);

    finishPut();
    await clearing;
    expect(events).toEqual(["put:start", "put:end", "clear"]);
    writer.dispose();
  });
});
