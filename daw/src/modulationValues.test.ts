import { listen } from "@tauri-apps/api/event";
import { createRoot, createSignal } from "solid-js";
import { beforeEach, describe, expect, it, vi } from "vitest";

import { createModulationValues, modulationOf, type ModulationReading } from "./modulationValues";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn(), isTauri: () => true }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn() }));

let emit: (readings: ModulationReading[]) => void = () => {};

beforeEach(() => {
  vi.mocked(listen).mockReset().mockImplementation((name, handler) => {
    if (name === "transport://modulation") emit = (payload) => (handler as (e: { payload: ModulationReading[] }) => void)({ payload });
    return Promise.resolve(() => {});
  });
});

async function start(playing = true) {
  const [isPlaying, setPlaying] = createSignal(playing);
  const values = createRoot(() => createModulationValues({ playing: isPlaying }));
  await vi.waitFor(() => expect(listen).toHaveBeenCalledWith("transport://modulation", expect.any(Function)));
  return { values, setPlaying };
}

describe("modulation values", () => {
  it("shows the value each modulated value plays at while the song plays", async () => {
    const { values, setPlaying } = await start();
    emit([
      { place: "track", id: 3, effect: 1, param: 0, value: 1200 },
      { place: "bus", id: 2, effect: 0, param: 1, value: 0.4 },
      { place: "master", id: null, effect: 2, param: 0, value: -3 },
    ]);
    expect(values.value("track", 3, 1, 0)).toBe(1200);
    expect(values.value("bus", 2, 0, 1)).toBe(0.4);
    expect(values.value("master", null, 2, 0)).toBe(-3);
    expect(values.value("track", 3, 1, 1)).toBeNull();
    expect(values.value("bus", 3, 0, 1)).toBeNull();
    setPlaying(false);
    expect(values.value("track", 3, 1, 0)).toBeNull();
  });

  it("forgets the readings of the last playback when the song starts again", async () => {
    const { values, setPlaying } = await start();
    emit([{ place: "track", id: 1, effect: 0, param: 0, value: 500 }]);
    setPlaying(false);
    setPlaying(true);
    expect(values.value("track", 1, 0, 0)).toBeNull();
  });

  it("reads the values of one effect of a track, a bus or the master, and none of an effect inside a sound", async () => {
    const { values } = await start();
    emit([
      { place: "track", id: 4, effect: 2, param: 1, value: 0.7 },
      { place: "bus", id: 1, effect: 0, param: 0, value: 300 },
      { place: "master", id: null, effect: 1, param: 0, value: -2 },
    ]);
    expect(modulationOf(values, { kind: "track", trackId: 4 }, 2)!(1)).toBe(0.7);
    expect(modulationOf(values, { kind: "bus", busId: 1 }, 0)!(0)).toBe(300);
    expect(modulationOf(values, { kind: "master" }, 1)!(0)).toBe(-2);
    expect(modulationOf(values, { kind: "sound", trackId: 4 }, 2)).toBeUndefined();
    expect(modulationOf(undefined, { kind: "master" }, 1)).toBeUndefined();
  });
});
