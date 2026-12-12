import { describe, expect, it, vi } from "vitest";

import {
  createRecoveryStore,
  createRecoveryWriter,
  recoveryDraft,
  recoverySession,
  type RecoveryDraft,
  type RecoveryStore,
} from "./recovery";
import type { Session } from "./types";
import { createSong, migrateSessionToProject } from "./projectDocument";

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
    expect(JSON.stringify(draft)).not.toContain('"session"');
    await store.clear();
    await expect(store.get()).resolves.toBeNull();
  });

  it("round-trips two songs and their picture references while deriving the active song session", async () => {
    const first = migrateSessionToProject({ ...session, title: "Album", tracks: [{ id: 1, name: "One", instrument: "sine(1)", clips: [] }] });
    const second = createSong(first, { name: "Second" }).project;
    second.songs[0]!.video = { source: "documentsize 1280x720\ntimeline duration=4s fps=24\n", path: "/art/Opening.strok" };
    second.songs[1]!.video = { source: "documentsize 640x480\n" };
    second.songs[1]!.tracks = [{ id: 2, name: "Two", instrument: "saw(1)", clips: [] }];
    const draft = recoveryDraft(second, "/music/set.lovelace", null, 42, null, second.songs[1]!.id);
    const store = createRecoveryStore(false, vi.fn(), memoryStorage());
    await store.put(draft);
    const restored = await store.get();
    expect(restored?.project.songs.map(({ name }) => name)).toEqual(["Album", "Second"]);
    expect(restored?.project.songs.map(({ video }) => video)).toEqual(second.songs.map(({ video }) => video));
    expect(restored?.active_song_id).toBe(2);
    expect(recoverySession(restored!).tracks[0]!.name).toBe("Two");
    expect(recoverySession(restored!)).not.toHaveProperty("video");
  });

  it("migrates a strict legacy browser draft to canonical project recovery", async () => {
    const storage = memoryStorage();
    storage.setItem("lovelace-daw:recovery:v1", JSON.stringify({
      version: 1, session, project_path: null, source_draft: null,
      recording_draft: null, updated_at_ms: 42,
    }));
    const restored = await createRecoveryStore(false, vi.fn(), storage).get();
    expect(restored?.version).toBe(2);
    expect(restored?.active_song_id).toBe(1);
    expect(restored?.project.songs).toHaveLength(1);
    expect("session" in restored!).toBe(false);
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
      get: () => Promise.resolve(null),
      put: (draft) => Promise.resolve(void writes.push(draft)),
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
      get: () => Promise.resolve(null),
      put: async () => {
        events.push("put:start");
        await new Promise<void>((resolve) => {
          finishPut = resolve;
        });
        events.push("put:end");
      },
      clear: () => Promise.resolve(void events.push("clear")),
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
