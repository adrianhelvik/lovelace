import { describe, it, expect, vi, beforeEach, afterEach } from "vitest";
import { createDebouncer, createSwapScheduler, sameSongRender } from "./liveEdit";
import type { Session } from "./types";

describe("createDebouncer", () => {
  beforeEach(() => vi.useFakeTimers());
  afterEach(() => vi.useRealTimers());

  it("fires once on the trailing edge after the delay", () => {
    const fn = vi.fn();
    const d = createDebouncer(200, fn);
    d.trigger();
    expect(fn).not.toHaveBeenCalled();
    vi.advanceTimersByTime(199);
    expect(fn).not.toHaveBeenCalled();
    vi.advanceTimersByTime(1);
    expect(fn).toHaveBeenCalledTimes(1);
  });

  it("coalesces a burst of triggers into a single trailing fire", () => {
    const fn = vi.fn();
    const d = createDebouncer(200, fn);
    for (let i = 0; i < 10; i++) {
      d.trigger();
      vi.advanceTimersByTime(50); // each within the window — keeps resetting
    }
    expect(fn).not.toHaveBeenCalled();
    vi.advanceTimersByTime(200);
    expect(fn).toHaveBeenCalledTimes(1);
  });

  it("reports pending state and can be cancelled", () => {
    const fn = vi.fn();
    const d = createDebouncer(100, fn);
    expect(d.pending()).toBe(false);
    d.trigger();
    expect(d.pending()).toBe(true);
    d.cancel();
    expect(d.pending()).toBe(false);
    vi.advanceTimersByTime(500);
    expect(fn).not.toHaveBeenCalled();
  });

  it("fires again for a separate later trigger", () => {
    const fn = vi.fn();
    const d = createDebouncer(100, fn);
    d.trigger();
    vi.advanceTimersByTime(100);
    expect(fn).toHaveBeenCalledTimes(1);
    d.trigger();
    vi.advanceTimersByTime(100);
    expect(fn).toHaveBeenCalledTimes(2);
  });
});

describe("createSwapScheduler", () => {
  it("runs a single scheduled render", async () => {
    const runs: number[] = [];
    const s = createSwapScheduler((gen) => {
      runs.push(gen);
      return Promise.resolve();
    });
    s.schedule();
    await vi.waitFor(() => expect(s.isRunning()).toBe(false));
    expect(runs).toEqual([1]);
  });

  it("drops stale generations while a render is in flight", async () => {
    let release!: () => void;
    const gate = new Promise<void>((r) => (release = r));
    const served: number[] = [];
    let firstRun = true;

    const s = createSwapScheduler(async (gen) => {
      served.push(gen);
      if (firstRun) {
        firstRun = false;
        await gate; // hold the first render open
      }
    });

    s.schedule(); // gen 1 starts, blocks on the gate
    expect(s.isRunning()).toBe(true);
    // Three more edits arrive while gen 1 is stuck — only the newest should run.
    s.schedule(); // 2
    s.schedule(); // 3
    s.schedule(); // 4
    expect(s.latestGen()).toBe(4);

    release();
    await vi.waitFor(() => expect(s.isRunning()).toBe(false));

    // gen 1 ran, then a single catch-up run served the newest (4). 2 and 3 were
    // dropped — never rendered.
    expect(served).toEqual([1, 4]);
  });

  it("never overlaps runs", async () => {
    let active = 0;
    let maxActive = 0;
    const s = createSwapScheduler(async () => {
      active++;
      maxActive = Math.max(maxActive, active);
      await Promise.resolve();
      active--;
    });
    s.schedule();
    s.schedule();
    s.schedule();
    await vi.waitFor(() => expect(s.isRunning()).toBe(false));
    expect(maxActive).toBe(1);
  });
});

describe("sameSongRender", () => {
  const phrase = (id: number, notes: number) => ({ id, length_beats: 4, notes: Array.from({ length: notes }, (_, i) => ({ pitch: 60 + i, start_beats: i, length_beats: 1, velocity: 100 })) });
  const song = (patterns: ReturnType<typeof phrase>[], tracks = [{ id: 1, name: "Keys", clips: [{ id: 1, start_bars: 0, length_bars: 1, notes: [], pattern_id: 1 }] }]) =>
    ({ bpm: 120, time_signature: [4, 4], instruments: [], tracks, patterns }) as unknown as Session;

  it("ignores an edit to an idea that no clip of the song uses", () => {
    const used = phrase(1, 1);
    const before = song([used, phrase(2, 1)]);
    expect(sameSongRender(before, { ...before, patterns: [used, phrase(2, 3)] })).toBe(true);
  });

  it("counts an edit to a phrase that a clip of the song uses", () => {
    const loose = phrase(2, 1);
    const before = song([phrase(1, 1), loose]);
    expect(sameSongRender(before, { ...before, patterns: [phrase(1, 2), loose] })).toBe(false);
  });

  it("counts every other change to the song", () => {
    const before = song([phrase(1, 1)]);
    expect(sameSongRender(before, { ...before, bpm: 100 })).toBe(false);
    expect(sameSongRender(before, { ...before, tracks: [...before.tracks] })).toBe(false);
  });
});
