import { describe, expect, it, vi } from "vitest";

import { createRecordingJournal } from "./recordingJournal";

function checkpoint(path: string) {
  return {
    segment_paths: [path],
    sample_rate: 48_000,
    channels: 1,
    duration_secs: 2,
    start_beat: 4,
    latency_hint_ms: 0,
  };
}

describe("recording checkpoint journal", () => {
  it("serializes slow checkpoints and keeps the start-time track target", async () => {
    vi.useFakeTimers();
    const releases: Array<() => void> = [];
    let active = 0;
    let maxActive = 0;
    let calls = 0;
    const persistedTargets: number[] = [];
    const persist = vi.fn((draft: { target_track_id: number }) => {
      persistedTargets.push(draft.target_track_id);
      return Promise.resolve();
    });
    const journal = createRecordingJournal({
      intervalMs: 20,
      checkpoint: async () => {
        calls += 1;
        active += 1;
        maxActive = Math.max(maxActive, active);
        await new Promise<void>((resolve) => releases.push(resolve));
        active -= 1;
        return checkpoint(`/recovery/${calls}.wav`);
      },
      persist,
      reportError: vi.fn(),
    });

    journal.start(7);
    await vi.advanceTimersByTimeAsync(60);
    expect(calls).toBe(1);
    releases.shift()?.();
    await Promise.resolve();
    await vi.advanceTimersByTimeAsync(0);
    expect(calls).toBe(2);
    releases.shift()?.();
    await Promise.resolve();
    await vi.advanceTimersByTimeAsync(0);
    releases.shift()?.();
    await journal.stop();

    expect(maxActive).toBe(1);
    expect(persist).toHaveBeenCalled();
    expect(persistedTargets[0]).toBe(7);
    journal.finish();
    expect(journal.target()).toBeNull();
    vi.useRealTimers();
  });

  it("reports a repeating disk failure once per take and retries", async () => {
    vi.useFakeTimers();
    const reportError = vi.fn();
    const capture = vi.fn(() => Promise.reject(new Error("disk full")));
    const journal = createRecordingJournal({
      intervalMs: 10,
      checkpoint: capture,
      persist: async () => {},
      reportError,
    });

    journal.start(2);
    await vi.advanceTimersByTimeAsync(35);
    await journal.stop();
    expect(capture.mock.calls.length).toBeGreaterThan(1);
    expect(reportError).toHaveBeenCalledOnce();
    journal.finish();
    vi.useRealTimers();
  });

  it("coalesces missed intervals while a checkpoint is slow and drains before Stop", async () => {
    vi.useFakeTimers();
    const releases: Array<() => void> = [];
    const capture = vi.fn(async () => {
      await new Promise<void>((resolve) => releases.push(resolve));
      return checkpoint("/recovery/take.wav");
    });
    const persist = vi.fn(async () => {});
    const journal = createRecordingJournal({
      intervalMs: 10,
      checkpoint: capture,
      persist,
      reportError: vi.fn(),
    });

    journal.start(7);
    await vi.advanceTimersByTimeAsync(1_000);
    expect(capture).toHaveBeenCalledOnce();

    const stopped = journal.stop();
    releases.shift()?.();
    await vi.waitFor(() => expect(capture).toHaveBeenCalledTimes(2));
    releases.shift()?.();
    await stopped;

    expect(capture).toHaveBeenCalledTimes(2);
    expect(persist).toHaveBeenCalledTimes(2);
    journal.finish();
    vi.useRealTimers();
  });
});
