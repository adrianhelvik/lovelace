import { describe, expect, it, vi } from "vitest";

import { createNotePreview } from "./preview";
import type { Session } from "./types";

const session = {
  bpm: 120,
  time_signature: [4, 4],
  tracks: [],
} as unknown as Session;

type Call = { command: string; args?: Record<string, unknown> };

function deferredInvoker() {
  const calls: Call[] = [];
  const prepareResolvers: Array<() => void> = [];
  const invoke = <T>(command: string, args?: Record<string, unknown>): Promise<T> => {
    calls.push({ command, args });
    if (command === "preview_prepare") {
      return new Promise<void>((resolve) => prepareResolvers.push(resolve)) as Promise<T>;
    }
    return Promise.resolve(undefined as T);
  };
  return { calls, prepareResolvers, invoke };
}

async function flushPromises() {
  await Promise.resolve();
  await Promise.resolve();
}

describe("native note preview command client", () => {
  it("queues voice state until the exact native graph is ready", async () => {
    const fake = deferredInvoker();
    const preview = createNotePreview(fake.invoke);

    preview.setTrack(session, 7);
    preview.setBend(2);
    preview.setSounding(new Map([[60, { velocity: 0.8, pan: -0.25 }]]));
    expect(fake.calls.map((call) => call.command)).toEqual(["preview_prepare"]);

    fake.prepareResolvers[0]!();
    await flushPromises();
    expect(fake.calls.map((call) => call.command)).toEqual([
      "preview_prepare",
      "preview_set_bend",
      "preview_set_sounding",
    ]);
    expect(fake.calls[2]!.args!.notes).toEqual([
      { pitch: 60, velocity: 0.8, pan: -0.25 },
    ]);
  });

  it("never lets a late preparation publish stale voice state", async () => {
    vi.useFakeTimers();
    const fake = deferredInvoker();
    const preview = createNotePreview(fake.invoke);
    preview.setTrack(session, 1);
    preview.setTrack({ ...session, bpm: 121 }, 2);
    preview.setSounding(new Map([[64, 1]]));

    fake.prepareResolvers[0]!();
    await flushPromises();
    expect(fake.calls.map((call) => call.command)).toEqual([
      "preview_prepare",
    ]);

    vi.advanceTimersByTime(50);
    expect(fake.calls.map((call) => call.command)).toEqual([
      "preview_prepare",
      "preview_prepare",
    ]);
    fake.prepareResolvers[1]!();
    await flushPromises();
    expect(fake.calls[fake.calls.length - 1]).toMatchObject({
      command: "preview_set_sounding",
      args: { notes: [{ pitch: 64, velocity: 1, pan: 0 }] },
    });
    vi.useRealTimers();
  });

  it("forwards live diffs, bend, stop, and disposal with one client generation", async () => {
    const fake = deferredInvoker();
    const preview = createNotePreview(fake.invoke);
    preview.setTrack(session, 3);
    fake.prepareResolvers[0]!();
    await flushPromises();
    fake.calls.length = 0;

    preview.setSounding(new Map([[67, 0.6]]));
    preview.setBend(-1.5);
    preview.stopAll();
    preview.dispose();

    expect(fake.calls.map((call) => call.command)).toEqual([
      "preview_set_sounding",
      "preview_set_bend",
      "preview_stop_all",
      "preview_dispose",
    ]);
    const identities = fake.calls.map((call) => [
      call.args!.clientId,
      call.args!.generation,
    ]);
    expect(new Set(identities.map((identity) => JSON.stringify(identity))).size).toBe(1);
  });

  it("does not recompile an identical track snapshot", () => {
    const fake = deferredInvoker();
    const preview = createNotePreview(fake.invoke);
    preview.setTrack(session, 9);
    preview.setTrack(session, 9);
    expect(fake.calls.map((call) => call.command)).toEqual(["preview_prepare"]);
  });
});
