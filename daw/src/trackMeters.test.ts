import { listen } from "@tauri-apps/api/event";
import { createRoot, createSignal } from "solid-js";
import { beforeEach, describe, expect, it, vi } from "vitest";

import { createBusMeters, createTrackMeters } from "./trackMeters";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn(), isTauri: () => true }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn() }));

type Levels = { track_id: number; l: number; r: number }[];
let emit: (levels: Levels) => void = () => {};

beforeEach(() => {
  vi.mocked(listen).mockReset().mockImplementation((name, handler) => {
    if (name === "transport://track-levels") emit = (payload) => (handler as (e: { payload: Levels }) => void)({ payload });
    return Promise.resolve(() => {});
  });
});

describe("track meters", () => {
  it("show each track's live post-fader level while playing", async () => {
    const [playing, setPlaying] = createSignal(true);
    const meters = createRoot(() =>
      createTrackMeters({ playing }),
    );
    await vi.waitFor(() => expect(listen).toHaveBeenCalledWith("transport://track-levels", expect.any(Function)));

    emit([{ track_id: 3, l: 0.2, r: 0.5 }, { track_id: 4, l: 0, r: 0 }]);

    expect(meters.level(3)).toBe(0.5);
    expect(meters.level(4)).toBe(0);
    expect(meters.level(99)).toBe(0);
    setPlaying(false);
    expect(meters.level(3)).toBe(0);
  });
});

describe("bus meters", () => {
  it("show each bus's live level while playing and 0 when the song is not playing", async () => {
    let emitBus: (levels: { bus_id: number; l: number; r: number }[]) => void = () => {};
    vi.mocked(listen).mockImplementation((name, handler) => {
      if (name === "transport://bus-levels") emitBus = (payload) => (handler as (e: { payload: typeof payload }) => void)({ payload });
      return Promise.resolve(() => {});
    });
    const [playing, setPlaying] = createSignal(true);
    const meters = createRoot(() => createBusMeters({ playing }));
    await vi.waitFor(() => expect(listen).toHaveBeenCalledWith("transport://bus-levels", expect.any(Function)));

    emitBus([{ bus_id: 7, l: 0.6, r: 0.3 }]);

    expect(meters.level(7)).toBe(0.6);
    expect(meters.level(8)).toBe(0);
    setPlaying(false);
    expect(meters.level(7)).toBe(0);
  });
});
