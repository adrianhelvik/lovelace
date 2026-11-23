import { afterEach, describe, expect, it, vi } from "vitest";

import type { TrackPreview } from "./preview";
import { createSoundAudition, type SoundAuditionRequest } from "./soundAudition";
import type { Session } from "./types";

function setup() {
  const preparations: Array<(ready: boolean) => void> = [];
  const preview: TrackPreview = {
    setTrack: vi.fn(() => new Promise<boolean>((resolve) => preparations.push(resolve))),
    setSounding: vi.fn(),
    setBend: vi.fn(),
    stopAll: vi.fn(),
    cancel: vi.fn(),
    dispose: vi.fn(),
  };
  let request: SoundAuditionRequest | null = {
    session: { bpm: 120 } as Session,
    trackId: 3,
    lengthBeats: 4,
  };
  const createPreview = vi.fn(() => preview);
  const audition = createSoundAudition(createPreview, () => request);
  return { audition, preview, createPreview, preparations, get request() { return request; }, set request(value) { request = value; } };
}

afterEach(() => vi.useRealTimers());

describe("sound audition lifecycle", () => {
  it("starts explicitly and loops through scheduled phrase preparation", async () => {
    vi.useFakeTimers();
    const state = setup();
    expect(state.preview.setTrack).not.toHaveBeenCalled();
    const started = state.audition.start();
    expect(state.audition.busy()).toBe(true);
    expect(state.audition.playing()).toBe(true);
    expect(state.preview.setTrack).toHaveBeenCalledWith(state.request!.session, 3, "phrase", 0);
    state.preparations[0]!(true);
    expect(await started).toBe(true);
    expect(state.audition.playing()).toBe(true);
    await vi.advanceTimersByTimeAsync(2_000);
    expect(state.preview.setTrack).toHaveBeenCalledTimes(2);
    expect(state.audition.busy()).toBe(true);
  });

  it("ignores late preparation after stop", async () => {
    const state = setup();
    const started = state.audition.start();
    state.audition.stop();
    state.preparations[0]!(true);
    expect(await started).toBe(false);
    expect(state.audition.playing()).toBe(false);
    expect(state.audition.busy()).toBe(false);
  });

  it("debounces refreshes and prepares the latest snapshot", async () => {
    vi.useFakeTimers();
    const state = setup();
    const started = state.audition.start();
    state.preparations[0]!(true);
    await started;
    await vi.advanceTimersByTimeAsync(500);
    state.request = { ...state.request!, trackId: 4 };
    state.audition.refresh();
    expect(state.audition.playing()).toBe(true);
    state.request = { ...state.request, trackId: 5 };
    state.audition.refresh();
    expect(state.preview.dispose).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(49);
    expect(state.preview.setTrack).toHaveBeenCalledTimes(1);
    await vi.advanceTimersByTimeAsync(1);
    expect(state.preview.dispose).toHaveBeenCalledOnce();
    expect(state.preview.setTrack).toHaveBeenLastCalledWith(state.request.session, 5, "phrase", 1);
    expect(state.createPreview).toHaveBeenCalledTimes(2);
  });

  it("wraps a refresh seek into a phrase shortened during playback", async () => {
    vi.useFakeTimers();
    const state = setup();
    state.request = { ...state.request!, lengthBeats: 8 };
    const started = state.audition.start();
    state.preparations[0]!(true);
    await started;
    await vi.advanceTimersByTimeAsync(5_000);
    state.request = { ...state.request, lengthBeats: 4 };
    state.audition.refresh();
    await vi.advanceTimersByTimeAsync(50);
    expect(state.preview.setTrack).toHaveBeenLastCalledWith(
      state.request.session,
      3,
      "phrase",
      2,
    );
  });

  it("cannot resume when refresh preparation finishes after stop", async () => {
    vi.useFakeTimers();
    const state = setup();
    const started = state.audition.start();
    state.preparations[0]!(true);
    await started;
    state.audition.refresh();
    await vi.advanceTimersByTimeAsync(50);
    state.audition.stop();
    state.preparations[1]!(true);
    await Promise.resolve();
    expect(state.audition.playing()).toBe(false);
    expect(vi.getTimerCount()).toBe(0);
  });

  it("disposes pending work once and rejects further starts", async () => {
    const state = setup();
    const started = state.audition.start();
    state.audition.dispose();
    state.audition.dispose();
    state.preparations[0]!(true);
    expect(await started).toBe(false);
    expect(state.preview.dispose).toHaveBeenCalledOnce();
    expect(await state.audition.start()).toBe(false);
  });

  it("rejects missing and invalid requests without preparing", async () => {
    const state = setup();
    state.request = null;
    expect(await state.audition.start()).toBe(false);
    state.request = { session: { bpm: 0 } as Session, trackId: 1, lengthBeats: 4 };
    expect(await state.audition.start()).toBe(false);
    state.request = { session: { bpm: 120 } as Session, trackId: 1, lengthBeats: 4, startBeat: 4 };
    expect(await state.audition.start()).toBe(false);
    expect(state.preview.setTrack).not.toHaveBeenCalled();
  });

  it("turns a rejected native preparation into a stopped result", async () => {
    const state = setup();
    vi.mocked(state.preview.setTrack).mockRejectedValueOnce(new Error("offline"));
    const report = vi.spyOn(console, "error").mockImplementation(() => undefined);
    await expect(state.audition.start()).resolves.toBe(false);
    expect(state.audition.playing()).toBe(false);
    expect(state.audition.busy()).toBe(false);
    expect(report).toHaveBeenCalledWith(
      "sound audition preparation failed",
      expect.any(Error),
    );
    report.mockRestore();
  });
});
