import { describe, it, expect, vi, beforeEach, afterEach } from "vitest";
import { createDebouncer, createSwapScheduler } from "./liveEdit";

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
    const s = createSwapScheduler(async (gen) => {
      runs.push(gen);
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
