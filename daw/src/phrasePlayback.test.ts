import { afterEach, describe, expect, it, vi } from "vitest";
import { createPhrasePlayback } from "./phrasePlayback";
import type { Session } from "./types";
import type { TrackPreview } from "./preview";

function setup() {
  const requests: Array<(ready: boolean) => void> = [];
  const preview: TrackPreview = {
    setTrack: vi.fn(() => new Promise<boolean>((resolve) => requests.push(resolve))),
    setSounding: vi.fn(), setBend: vi.fn(), stopAll: vi.fn(), cancel: vi.fn(), dispose: vi.fn(),
  };
  const playback = createPhrasePlayback(preview);
  const request = { sound: { kind: "phrase" as const, id: 7 }, trackId: 2, lengthBeats: 4, session: { bpm: 120 } as Session };
  return { playback, preview, requests, request };
}

afterEach(() => vi.useRealTimers());

describe("phrase playback lifecycle", () => {
  it("rejects a late prepare after stop without starting a clock", async () => {
    vi.useFakeTimers();
    const { playback, requests, request } = setup();
    const pending = playback.play(request);
    playback.stop(); requests[0]!(true);
    expect(await pending).toBe(false);
    expect(playback.active()).toBeNull();
    expect(vi.getTimerCount()).toBe(0);
  });

  it("counts a phrase as playing while its preview is prepared, so Stop can cancel the preparation", async () => {
    const { playback, preview, requests, request } = setup();
    const pending = playback.play({ ...request, startBeat: 1 });
    expect(playback.active()).toEqual({ kind: "phrase", id: 7 });
    expect(playback.positionBeats()).toBe(1);
    expect(playback.lengthBeats()).toBe(4);
    playback.stop();
    expect(playback.active()).toBeNull();
    expect(preview.cancel).toHaveBeenCalledTimes(2);
    requests[0]!(true);
    expect(await pending).toBe(false);
    expect(playback.active()).toBeNull();
  });

  it("stops counting a phrase as playing when its preview cannot be prepared", async () => {
    const { playback, requests, request } = setup();
    const pending = playback.play(request);
    requests[0]!(false);
    expect(await pending).toBe(false);
    expect(playback.active()).toBeNull();
  });

  it("keeps the newest phrase when preparations finish out of order", async () => {
    vi.useFakeTimers();
    const { playback, requests, request } = setup();
    const first = playback.play(request);
    const second = playback.play({ ...request, sound: { kind: "phrase", id: 8 } });
    requests[1]!(true); expect(await second).toBe(true);
    requests[0]!(true); expect(await first).toBe(false);
    expect(playback.active()).toEqual({ kind: "phrase", id: 8 });
    playback.dispose();
    expect(vi.getTimerCount()).toBe(0);
  });

  it("starts the visual clock only after preparation and clears it on completion", async () => {
    vi.useFakeTimers();
    const { playback, preview, requests, request } = setup();
    const pending = playback.play(request);
    vi.advanceTimersByTime(500);
    expect(playback.positionBeats()).toBe(0);
    requests[0]!(true); await pending;
    vi.advanceTimersByTime(990);
    expect(playback.positionBeats()).toBeCloseTo(1.98);
    vi.advanceTimersByTime(1010);
    expect(playback.active()).toBeNull();
    expect(playback.positionBeats()).toBe(0);
    expect(preview.cancel).toHaveBeenCalledTimes(2);
    expect(vi.getTimerCount()).toBe(0);
  });

  it("seeks the native phrase and starts its clock at the requested beat", async () => {
    vi.useFakeTimers();
    const { playback, preview, requests, request } = setup();
    const pending = playback.play({ ...request, startBeat: 2 });
    expect(preview.setTrack).toHaveBeenCalledWith(request.session, 2, "phrase", 2);
    requests[0]!(true); await pending;
    expect(playback.positionBeats()).toBe(2);
    vi.advanceTimersByTime(990);
    expect(playback.positionBeats()).toBeCloseTo(3.98);
    vi.advanceTimersByTime(10);
    expect(playback.active()).toBeNull();
  });

  it("does not prepare beyond the phrase or at an invalid beat", async () => {
    const { playback, preview, request } = setup();
    expect(await playback.play({ ...request, startBeat: 4 })).toBe(false);
    expect(await playback.play({ ...request, startBeat: NaN })).toBe(false);
    expect(preview.setTrack).not.toHaveBeenCalled();
  });

  it("disposal invalidates pending work and is idempotent", async () => {
    const { playback, preview, requests, request } = setup();
    const pending = playback.play(request);
    playback.dispose(); playback.dispose(); requests[0]!(true);
    expect(await pending).toBe(false);
    expect(preview.dispose).toHaveBeenCalledOnce();
    expect(await playback.play(request)).toBe(false);
    expect(preview.setTrack).toHaveBeenCalledOnce();
  });
});

describe("phrase playback length", () => {
  it("exposes the length of the phrase it plays, and 0 once stopped", async () => {
    vi.useFakeTimers();
    const { playback, requests, request } = setup();
    const pending = playback.play({ ...request, lengthBeats: 12 });
    requests[0]!(true);
    expect(await pending).toBe(true);
    expect(playback.lengthBeats()).toBe(12);
    playback.stop();
    expect(playback.lengthBeats()).toBe(0);
  });
});
