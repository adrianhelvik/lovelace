import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { createRoot } from "solid-js";
import { beforeEach, describe, expect, it, vi } from "vitest";

import { createTransport, sameLoop, type TransportApi } from "./transport";
import type { PlayState, Session, TransportStateEvent } from "./types";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn(), isTauri: () => true }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn() }));

const SAMPLE_RATE = 48000;
const session = (bpm: number, beatsPerBar = 4): Session => ({ bpm, time_signature: [beatsPerBar, 4], tracks: [] });

let stateHandler: (event: { payload: TransportStateEvent }) => void = () => {};

// The engine numbers each transport command when it receives it, and a Play
// with the number its reserve took. Here it runs the command at once, and its
// state event arrives before the reply.
const NUMBERED = ["transport_resume", "transport_pause", "transport_stop", "transport_seek"];
let issued = 0;
let engineState: PlayState = "stopped";
/** The engine emits its state, with the newest number it ran. */
function report(state: PlayState, positionSamples = 0) {
  engineState = state;
  stateHandler({ payload: { state, position_samples: positionSamples, total_samples: 1e9, sample_rate: SAMPLE_RATE, channels: 2, serial: issued, ended: false } });
}

beforeEach(() => {
  issued = 0;
  engineState = "stopped";
  vi.mocked(invoke).mockReset().mockImplementation((name, args) => {
    if (name === "transport_reserve") return Promise.resolve(++issued);
    if (name === "transport_play") {
      report("playing");
      return Promise.resolve((args as { serial: number }).serial);
    }
    if (!NUMBERED.includes(name)) return Promise.resolve(undefined);
    issued++;
    if (name === "transport_resume") engineState = "playing";
    if (name === "transport_stop") engineState = "stopped";
    report(engineState);
    return Promise.resolve(issued);
  });
  vi.mocked(listen).mockReset().mockImplementation((name, handler) => {
    if (name === "transport://state") stateHandler = handler as typeof stateHandler;
    return Promise.resolve(() => {});
  });
});

/** A transport whose subscriptions took effect. */
async function started(): Promise<TransportApi> {
  const transport = createRoot(() => createTransport());
  await vi.waitFor(() => expect(listen).toHaveBeenCalledTimes(4));
  await Promise.resolve();
  return transport;
}

async function playingAt(played: Session, beat: number): Promise<TransportApi> {
  const transport = await started();
  await transport.play(played);
  const framesPerBeat = SAMPLE_RATE * 60 / played.bpm;
  report("playing", beat * framesPerBeat * 2);
  vi.mocked(invoke).mockClear();
  return transport;
}

const calls = () => vi.mocked(invoke).mock.calls.map(([name, args]) => [name, args]);

/** 4/4 at 120 BPM, then 60 BPM from bar 2 (beat 8, 4 seconds in). */
const slowsAtBar2 = (): Session => ({ ...session(120), tempo_changes: [{ bar: 2, bpm: 60 }] });

describe("the playhead and the transport commands follow the song's tempo changes", () => {
  it("reads the playhead after a tempo change through the tempo map", async () => {
    const transport = await started();
    // 8 seconds in: 8 beats in the first 4 seconds, then 4 beats at 60 BPM.
    report("stopped", 8 * SAMPLE_RATE * 2);
    expect(transport.positionBeats(slowsAtBar2())).toBeCloseTo(12, 9);
    expect(transport.positionBeats(session(120))).toBeCloseTo(16, 9);
  });

  it("reads the song length through the tempo map", async () => {
    const transport = await started();
    // `report` gives a length of 1e9 interleaved samples.
    report("stopped");
    const seconds = 1e9 / 2 / SAMPLE_RATE;
    expect(transport.totalBeats(slowsAtBar2())).toBeCloseTo(8 + (seconds - 4), 6);
  });

  it("sends the tempo changes and the time signature with a seek", async () => {
    const transport = await started();
    await transport.seek(12, slowsAtBar2());
    expect(calls()).toContainEqual(["transport_seek", { beat: 12, bpm: 120, tempoChanges: [{ bar: 2, bpm: 60 }], timeSignature: [4, 4] }]);
  });

  it("sends the tempo changes and the time signature with the loop", async () => {
    const transport = await started();
    transport.setLoopRegion(4, 12);
    await transport.sendLoop(transport.loopFor(slowsAtBar2()));
    expect(calls()).toContainEqual(["transport_set_loop",
      { enabled: true, startBeat: 4, endBeat: 12, bpm: 120, tempoChanges: [{ bar: 2, bpm: 60 }], timeSignature: [4, 4] }]);
  });

  it("tells a loop for another tempo map apart from the one the engine has", async () => {
    const transport = await started();
    transport.setLoopRegion(4, 12);
    await transport.sendLoop(transport.loopFor(session(120)));
    expect(sameLoop(transport.loopFor(slowsAtBar2()), transport.engineLoop())).toBe(false);
    expect(sameLoop(transport.loopFor(session(120)), transport.engineLoop())).toBe(true);
  });

  it("needs a re-render when only the tempo changes of the playing song differ", async () => {
    const transport = await playingAt(session(120), 0);
    expect(transport.needsRetime(session(120))).toBe(false);
    expect(transport.needsRetime(slowsAtBar2())).toBe(true);
  });

  it("keeps the bar and beat through a re-render that adds a tempo change", async () => {
    const transport = await playingAt(session(120), 12);
    expect(await transport.retime(slowsAtBar2())).toBe(12);
  });

  it("measures the position for a re-render with the tempo map the engine plays", async () => {
    const transport = await playingAt(session(120), 0);
    await transport.retime(slowsAtBar2());
    // 8 seconds into the slowed song is beat 12.
    report("playing", 8 * SAMPLE_RATE * 2);
    vi.mocked(invoke).mockClear();
    expect(await transport.retime(session(120))).toBeCloseTo(12, 9);
  });
});

describe("retime keeps playing from the same bar and beat", () => {
  it("re-renders at the new tempo, and gives the same beat for the owner's seek", async () => {
    const transport = await playingAt(session(120), 6);
    const faster = session(150);

    expect(await transport.retime(faster)).toBe(6);

    expect(calls().map(([name]) => name)).not.toContain("transport_stop");
    expect(calls()).toContainEqual(["transport_play", { session: faster, metronome: false, onlyIfPlaying: true, serial: expect.any(Number) as number }]);
    // Whether to seek is the owner's decision, made from what is wished then.
    expect(calls().map(([name]) => name)).not.toContain("transport_seek");
  });

  it("keeps the bar and the beat in the bar when the time signature changes", async () => {
    // Bar 3, beat 3 in 4/4 (beat 10 from the start).
    const transport = await playingAt(session(120, 4), 10);

    // Bar 3, beat 3 in 3/4.
    expect(await transport.retime(session(120, 3))).toBe(8);
  });

  it("measures the position at the tempo the engine is playing, across several changes", async () => {
    const transport = await playingAt(session(120), 6);
    await transport.retime(session(150));
    const framesPerBeat = SAMPLE_RATE * 60 / 150;
    report("playing", 8 * framesPerBeat * 2);
    vi.mocked(invoke).mockClear();

    expect(await transport.retime(session(90))).toBe(8);
  });

  it("does nothing when the engine is not playing the song", async () => {
    const transport = await playingAt(session(120), 6);
    transport.invalidateRender();

    expect(await transport.retime(session(150))).toBeNull();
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
    const transport = await started();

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
    const transport = await started();

    await transport.setMix(session(120));

    expect(calls()).toEqual([]);
  });
});

describe("the engine's state", () => {
  it("does not render by itself when a Resume did not lead to playing, and renders on the next Play", async () => {
    const transport = await playingAt(session(120), 0);
    const played = session(120);
    await transport.play(played);
    await transport.stop();
    // The engine holds no song: the Resume runs and nothing plays.
    vi.mocked(invoke).mockImplementationOnce(() => { issued++; report("stopped"); return Promise.resolve(issued); });
    vi.mocked(invoke).mockClear();

    expect(await transport.play(played)).toBe(true);
    expect(calls().map(([name]) => name)).toEqual(["transport_resume"]);

    await transport.play(played);
    expect(calls().map(([name]) => name)).toContain("transport_play");
  });

  it("takes the waiting event as the state when a Play that owed its reply fails", async () => {
    const transport = await playingAt(session(120), 0);
    let failPlay: (error: Error) => void = () => {};
    vi.mocked(invoke).mockImplementationOnce(() => Promise.resolve(++issued));
    vi.mocked(invoke).mockImplementationOnce(() => new Promise((_resolve, reject) => { failPlay = reject; }));
    const played = transport.play(session(130));
    await vi.waitFor(() => expect(invoke).toHaveBeenCalledWith("transport_play", expect.anything()));
    const stopped = transport.stop();
    await vi.waitFor(() => expect(invoke).toHaveBeenCalledWith("transport_stop"));
    expect(transport.state()).toBe("playing");

    failPlay(new Error("render: a sound did not compile"));

    expect(await played).toBe(false);
    await stopped;
    expect(transport.state()).toBe("stopped");
  });

  it("takes a Play's number from a reserve sent just before it, with nothing in between", async () => {
    const transport = await started();

    await transport.play(session(120));

    const names = calls().map(([name]) => name);
    expect(names.slice(0, 2)).toEqual(["transport_reserve", "transport_play"]);
    expect(calls()[1]![1]).toMatchObject({ serial: 1 });
  });

  it("is unknown until an event comes, also after a command sent before anyone listened", async () => {
    let subscribe: () => void = () => {};
    vi.mocked(listen).mockImplementation((name, handler) => new Promise((resolve) => {
      const register = () => {
        if (name === "transport://state") stateHandler = handler as typeof stateHandler;
        resolve(() => {});
      };
      if (name === "transport://state") subscribe = register;
      else register();
    }));
    stateHandler = () => {};
    const transport = createRoot(() => createTransport());
    let done = false;
    // The engine runs the Stop at once, and nobody hears its event.
    void transport.stop().then(() => { done = true; });
    await vi.waitFor(() => expect(invoke).toHaveBeenCalledWith("transport_stop"));
    await Promise.resolve();
    expect(done).toBe(false);

    subscribe();
    await vi.waitFor(() => expect(done).toBe(true));
    expect(transport.known()).toBe(false);
    expect(transport.unanswered()).toBe(false);

    // The next command's event says what the engine does.
    await transport.stop();
    expect(transport.known()).toBe(true);
    expect(transport.state()).toBe("stopped");
  });

  it("sends the loop again with a render at another tempo, and not with a render at the same one", async () => {
    const transport = await playingAt(session(120), 0);
    transport.setLoopRegion(4, 8);
    await transport.sendLoop(transport.loopFor(session(120)));
    vi.mocked(invoke).mockClear();

    await transport.retime(session(150));
    await transport.toggleMetronome(session(150));

    const loops = calls().filter(([name]) => name === "transport_set_loop");
    expect(loops).toEqual([["transport_set_loop", { enabled: true, startBeat: 4, endBeat: 8, bpm: 150, tempoChanges: [], timeSignature: [4, 4] }]]);
  });

  it("waits for every reply, so an older event does not undo a newer command", async () => {
    const transport = await playingAt(session(120), 0);
    let replyToStop: (serial: number) => void = () => {};
    vi.mocked(invoke).mockImplementationOnce(() => new Promise((resolve) => { replyToStop = resolve; }));

    const stopped = transport.stop();
    // An event the engine emitted before it received the Stop.
    report("playing");
    issued++;
    report("stopped");
    expect(transport.state()).toBe("playing");
    replyToStop(issued);
    await stopped;

    expect(transport.state()).toBe("stopped");
  });
});
