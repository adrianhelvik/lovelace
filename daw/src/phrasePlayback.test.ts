import { afterEach, describe, expect, it, vi } from "vitest";
import { createPhrasePlayback } from "./phrasePlayback";
import type { Session } from "./types";
import type { TrackPreview } from "./preview";

function setup() {
  const requests: Array<(ready: boolean) => void> = [];
  const preview: TrackPreview = {
    setTrack: vi.fn(() => new Promise<boolean>((resolve) => requests.push(resolve))),
    setSounding: vi.fn(), setBend: vi.fn(), stopAll: vi.fn(), dispose: vi.fn(),
  };
  const playback = createPhrasePlayback(preview);
  const request = { phraseId: 7, trackId: 2, lengthBeats: 4, session: { bpm: 120 } as Session };
  return { playback, preview, requests, request };
}

afterEach(() => vi.useRealTimers());

describe("phrase playback lifecycle", () => {
  it("rejects a late prepare after stop without starting a clock", async () => {
    vi.useFakeTimers();
    const { playback, requests, request } = setup();
    const pending = playback.play(request);
    playback.stop(); requests[0](true);
    expect(await pending).toBe(false);
    expect(playback.playingId()).toBeNull();
    expect(vi.getTimerCount()).toBe(0);
  });

  it("keeps the newest phrase when preparations finish out of order", async () => {
    vi.useFakeTimers();
    const { playback, requests, request } = setup();
    const first = playback.play(request);
    const second = playback.play({ ...request, phraseId: 8 });
    requests[1](true); expect(await second).toBe(true);
    requests[0](true); expect(await first).toBe(false);
    expect(playback.playingId()).toBe(8);
    playback.dispose();
    expect(vi.getTimerCount()).toBe(0);
  });

  it("starts the visual clock only after preparation and clears it on completion", async () => {
    vi.useFakeTimers();
    const { playback, preview, requests, request } = setup();
    const pending = playback.play(request);
    vi.advanceTimersByTime(500);
    expect(playback.positionBeats()).toBe(0);
    requests[0](true); await pending;
    vi.advanceTimersByTime(990);
    expect(playback.positionBeats()).toBeCloseTo(1.98);
    vi.advanceTimersByTime(1010);
    expect(playback.playingId()).toBeNull();
    expect(playback.positionBeats()).toBe(0);
    expect(preview.stopAll).toHaveBeenCalledTimes(2);
    expect(vi.getTimerCount()).toBe(0);
  });

  it("disposal invalidates pending work and is idempotent", async () => {
    const { playback, preview, requests, request } = setup();
    const pending = playback.play(request);
    playback.dispose(); playback.dispose(); requests[0](true);
    expect(await pending).toBe(false);
    expect(preview.dispose).toHaveBeenCalledOnce();
    expect(await playback.play(request)).toBe(false);
    expect(preview.setTrack).toHaveBeenCalledOnce();
  });
});
