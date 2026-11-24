import { describe, expect, it, vi } from "vitest";

import { createSongNavigation } from "./createSongNavigation";
import type { Session } from "./types";

const song = (bpm: number, loopStart: number): Session => ({
  bpm,
  time_signature: [4, 4],
  tracks: [],
  loop_region: { start_beats: loopStart, end_beats: loopStart + 4, enabled: true },
});

function harness() {
  const songs = new Map([[1, song(100, 0)], [2, song(110, 8)], [3, song(120, 16)]]);
  let active = 1;
  const restored: number[] = [];
  const clear = vi.fn();
  const invalidate = vi.fn();
  const stopPreview = vi.fn();
  const stopTransport = vi.fn(async () => {});
  const navigation = createSongNavigation({
    activeSongId: () => active,
    session: () => songs.get(active) ?? null,
    selectSong: (id) => songs.has(id) ? (active = id, true) : false,
    canLeave: () => true,
    stopPreview,
    stopTransport,
    invalidateRender: invalidate,
    clearScopedUi: clear,
    restoreLoop: (session) => { restored.push(session.loop_region!.start_beats); return Promise.resolve(); },
  });
  return { navigation, songs, active: () => active, setActive: (id: number) => { active = id; }, restored, clear, invalidate, stopPreview, stopTransport };
}

describe("createSongNavigation", () => {
  it("serializes rapid switches and leaves transport on the latest song loop", async () => {
    const h = harness();
    let release!: () => void;
    const firstRestore = new Promise<void>((resolve) => { release = resolve; });
    let restores = 0;
    const restored: number[] = [];
    const navigation = createSongNavigation({
      activeSongId: h.active,
      session: () => h.songs.get(h.active()) ?? null,
      selectSong: (id) => h.songs.has(id) ? (h.setActive(id), true) : false,
      canLeave: () => true,
      stopPreview: vi.fn(), stopTransport: vi.fn(async () => {}),
      invalidateRender: vi.fn(), clearScopedUi: h.clear,
      restoreLoop: async (session) => {
        restored.push(session.loop_region!.start_beats);
        if (++restores === 1) await firstRestore;
      },
    });
    const first = navigation.openSong(2);
    await Promise.resolve(); await Promise.resolve();
    expect(navigation.isTransitioning()).toBe(true);
    const second = navigation.openSong(3);
    release();
    expect(await first).toBe(false);
    expect(await second).toBe(true);
    expect(h.active()).toBe(3);
    expect(restored[restored.length - 1]).toBe(16);
    expect(navigation.isTransitioning()).toBe(false);
  });

  it("tells whoever waited that the change ended, once no request is left", async () => {
    const h = harness();
    const ended = vi.fn(() => expect(h.navigation.isTransitioning()).toBe(false));
    const navigation = createSongNavigation({
      activeSongId: h.active, session: () => h.songs.get(h.active()) ?? null,
      selectSong: () => true, canLeave: () => true, stopPreview: vi.fn(), stopTransport: vi.fn(async () => {}),
      invalidateRender: vi.fn(), clearScopedUi: h.clear, restoreLoop: () => {}, transitionEnded: ended,
    });
    const first = navigation.historyStep(() => {});
    const second = navigation.historyStep(() => {});
    await first;
    expect(ended).not.toHaveBeenCalled();
    await second;
    expect(ended).toHaveBeenCalledOnce();
  });

  it("clears song-scoped ids and restores the fallback after history removes the active song", async () => {
    const h = harness();
    h.setActive(2);
    const result = await h.navigation.historyStep(() => {
      h.songs.delete(2);
      h.setActive(1);
    });
    expect(result).toBe(true);
    expect(h.clear).toHaveBeenCalledOnce();
    expect(h.invalidate).toHaveBeenCalledOnce();
    expect(h.restored).toEqual([0]);
  });

  it("keeps open views during same-song undo but clears scope across songs", async () => {
    const h = harness();
    expect(await h.navigation.historyStep(() => {})).toBe(true);
    expect(h.clear).not.toHaveBeenCalled();
    expect(h.invalidate).toHaveBeenCalledOnce();
    expect(await h.navigation.historyStep(() => h.setActive(2))).toBe(true);
    expect(h.clear).toHaveBeenCalledOnce();
  });

  it("keeps playing through an undo or redo in the same song", async () => {
    const h = harness();
    expect(await h.navigation.historyStep(() => {})).toBe(true);
    expect(h.stopTransport).not.toHaveBeenCalled();
    expect(h.invalidate).toHaveBeenCalledOnce();
  });

  it("stops playing when an undo changes the open song", async () => {
    const h = harness();
    expect(await h.navigation.historyStep(() => h.setActive(2))).toBe(true);
    expect(h.stopTransport).toHaveBeenCalledOnce();
  });

  it("queues every rapid history step instead of coalescing undo requests", async () => {
    const h = harness();
    const steps: number[] = [];
    const first = h.navigation.historyStep(() => steps.push(1));
    const second = h.navigation.historyStep(() => steps.push(2));
    expect(await first).toBe(true);
    expect(await second).toBe(true);
    expect(steps).toEqual([1, 2]);
    expect(h.restored).toEqual([0, 0]);
  });

  it("can return to the current song while another switch is pending", async () => {
    const h = harness();
    let release!: () => void;
    h.stopTransport.mockImplementationOnce(() => new Promise<void>((resolve) => { release = resolve; }));
    const away = h.navigation.openSong(2);
    await Promise.resolve(); await Promise.resolve();
    const back = h.navigation.openSong(1);
    release();
    expect(await away).toBe(false);
    expect(await back).toBe(true);
    expect(h.active()).toBe(1);
    expect(h.restored[h.restored.length - 1]).toBe(0);
  });

  it("blocks transitions before performing any destructive UI or transport work", async () => {
    const h = harness();
    const navigation = createSongNavigation({
      activeSongId: h.active, session: () => h.songs.get(h.active()) ?? null,
      selectSong: vi.fn(() => true), canLeave: () => false,
      stopPreview: h.stopPreview, stopTransport: h.stopTransport,
      invalidateRender: h.invalidate, clearScopedUi: h.clear,
      restoreLoop: vi.fn(async () => {}),
    });
    expect(await navigation.openSong(2)).toBe(false);
    expect(navigation.isTransitioning()).toBe(false);
    expect(h.stopPreview).not.toHaveBeenCalled();
    expect(h.stopTransport).not.toHaveBeenCalled();
    expect(h.clear).not.toHaveBeenCalled();
  });
});
