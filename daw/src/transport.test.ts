import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { createRoot } from "solid-js";
import { beforeEach, describe, expect, it, vi } from "vitest";

import { createTransport, type TransportApi } from "./transport";
import type { Session, TransportStateEvent } from "./types";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn(), isTauri: () => true }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn() }));

const SAMPLE_RATE = 48000;
const session = (bpm: number, beatsPerBar = 4): Session => ({ bpm, time_signature: [beatsPerBar, 4], tracks: [] });

let stateHandler: (event: { payload: TransportStateEvent }) => void = () => {};

beforeEach(() => {
  vi.mocked(invoke).mockReset().mockResolvedValue(undefined);
  vi.mocked(listen).mockReset().mockImplementation(async (name, handler) => {
    if (name === "transport://state") stateHandler = handler as typeof stateHandler;
    return () => {};
  });
});

async function playingAt(played: Session, beat: number): Promise<TransportApi> {
  const transport = createRoot(() => createTransport());
  await vi.waitFor(() => expect(listen).toHaveBeenCalledTimes(4));
  await transport.play(played);
  const framesPerBeat = SAMPLE_RATE * 60 / played.bpm;
  stateHandler({ payload: { state: "playing", position_samples: beat * framesPerBeat * 2, total_samples: 1e9, sample_rate: SAMPLE_RATE, channels: 2 } });
  vi.mocked(invoke).mockClear();
  return transport;
}

const calls = () => vi.mocked(invoke).mock.calls.map(([name, args]) => [name, args]);

describe("retime keeps playing from the same bar and beat", () => {
  it("re-renders at the new tempo and seeks to the same beat", async () => {
    const transport = await playingAt(session(120), 6);
    const faster = session(150);

    expect(await transport.retime(faster)).toBe(true);

    expect(calls().map(([name]) => name)).not.toContain("transport_stop");
    expect(calls()).toContainEqual(["transport_play", { session: faster, metronome: false }]);
    expect(calls()).toContainEqual(["transport_seek", { beat: 6, bpm: 150 }]);
  });

  it("keeps the bar and the beat in the bar when the time signature changes", async () => {
    // Bar 3, beat 3 in 4/4 (beat 10 from the start).
    const transport = await playingAt(session(120, 4), 10);

    await transport.retime(session(120, 3));

    // Bar 3, beat 3 in 3/4.
    expect(calls()).toContainEqual(["transport_seek", { beat: 8, bpm: 120 }]);
  });

  it("measures the position at the tempo the engine is playing, across several changes", async () => {
    const transport = await playingAt(session(120), 6);
    await transport.retime(session(150));
    const framesPerBeat = SAMPLE_RATE * 60 / 150;
    stateHandler({ payload: { state: "playing", position_samples: 8 * framesPerBeat * 2, total_samples: 1e9, sample_rate: SAMPLE_RATE, channels: 2 } });
    vi.mocked(invoke).mockClear();

    await transport.retime(session(90));

    expect(calls()).toContainEqual(["transport_seek", { beat: 8, bpm: 90 }]);
  });

  it("does nothing when the engine is not playing the song", async () => {
    const transport = await playingAt(session(120), 6);
    transport.invalidateRender();

    expect(await transport.retime(session(150))).toBe(false);
    expect(calls()).toEqual([]);
  });
});

describe("needsRetime tells which edits must re-render at the playhead", () => {
  it("is true for a swing change while playing", async () => {
    const transport = await playingAt(session(120), 6);

    expect(transport.needsRetime({ ...session(120), swing: 0.5 })).toBe(true);
  });

  it("is true when undo brings back the tempo the song had before", async () => {
    const transport = await playingAt(session(120), 6);
    await transport.retime(session(150));

    // Undo hands back the 120 BPM session while the engine plays at 150.
    expect(transport.needsRetime(session(120))).toBe(true);
  });

  it("is true for a time-signature change while playing", async () => {
    const transport = await playingAt(session(120, 4), 6);

    expect(transport.needsRetime(session(120, 3))).toBe(true);
  });

  it("is false for an edit that keeps tempo, bar length and swing", async () => {
    const transport = await playingAt(session(120), 6);

    expect(transport.needsRetime({ ...session(120), master_volume: 0.5 })).toBe(false);
  });

  it("is false while stopped", async () => {
    const transport = createRoot(() => createTransport());
    await vi.waitFor(() => expect(listen).toHaveBeenCalledTimes(4));

    expect(transport.needsRetime(session(150))).toBe(false);
  });
});

describe("mixer changes while playing", () => {
  it("send only the mixer fields to the engine, with no re-render", async () => {
    const transport = await playingAt(session(120), 2);
    const louder: Session = { ...session(120), master_volume: 1.5 };

    await transport.setMix(louder);

    expect(calls().map(([name]) => name)).toEqual(["transport_set_mix"]);
    expect(calls()[0]![1]).toMatchObject({ mix: { master_volume: 1.5, tracks: [] } });
  });

  it("do nothing while stopped: the next Play brings them", async () => {
    const transport = createRoot(() => createTransport());
    await vi.waitFor(() => expect(listen).toHaveBeenCalledTimes(4));

    await transport.setMix(session(120));

    expect(calls()).toEqual([]);
  });
});
