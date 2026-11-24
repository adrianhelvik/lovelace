import { listen } from "@tauri-apps/api/event";
import { createRoot, createSignal } from "solid-js";
import { beforeEach, describe, expect, it, vi } from "vitest";

import { createGainReduction, type GainReductionReading } from "./gainReduction";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn(), isTauri: () => true }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn() }));

let emit: (readings: GainReductionReading[]) => void = () => {};

beforeEach(() => {
  vi.mocked(listen).mockReset().mockImplementation((name, handler) => {
    if (name === "transport://gain-reduction") emit = (payload) => (handler as (e: { payload: GainReductionReading[] }) => void)({ payload });
    return Promise.resolve(() => {});
  });
});

async function start(playing = true) {
  const [isPlaying, setPlaying] = createSignal(playing);
  const meters = createRoot(() => createGainReduction({ playing: isPlaying }));
  await vi.waitFor(() => expect(listen).toHaveBeenCalledWith("transport://gain-reduction", expect.any(Function)));
  return { meters, setPlaying };
}

describe("gain reduction", () => {
  it("shows each effect's newest reduction while the song plays", async () => {
    const { meters, setPlaying } = await start();
    emit([
      { place: "track", id: 3, effect: 1, band: null, db: 4.5 },
      { place: "bus", id: 2, effect: 0, band: null, db: 1 },
      { place: "master", id: null, effect: 2, band: null, db: 0.5 },
    ]);
    expect(meters.reduction("track", 3, 1)).toBe(4.5);
    expect(meters.reduction("bus", 2, 0)).toBe(1);
    expect(meters.reduction("master", null, 2)).toBe(0.5);
    expect(meters.reduction("track", 3, 0)).toBe(0);
    expect(meters.reduction("bus", 3, 1)).toBe(0);
    setPlaying(false);
    expect(meters.reduction("track", 3, 1)).toBe(0);
  });

  it("keeps the bands of a multiband compressor apart", async () => {
    const { meters } = await start();
    emit([0, 1, 2, 3].map((band) => ({ place: "master" as const, id: null, effect: 0, band, db: band + 1 })));
    expect([0, 1, 2, 3].map((band) => meters.reduction("master", null, 0, band))).toEqual([1, 2, 3, 4]);
  });

  it("holds the largest reduction until playback starts again", async () => {
    const { meters, setPlaying } = await start();
    emit([{ place: "track", id: 1, effect: 0, band: null, db: 6 }]);
    emit([{ place: "track", id: 1, effect: 0, band: null, db: 2 }]);
    expect(meters.reduction("track", 1, 0)).toBe(2);
    expect(meters.peak("track", 1, 0)).toBe(6);
    setPlaying(false);
    expect(meters.peak("track", 1, 0)).toBe(6);
    setPlaying(true);
    expect(meters.peak("track", 1, 0)).toBe(0);
    expect(meters.reduction("track", 1, 0)).toBe(0);
  });

  it("reads 0 for every effect when no reading arrives", async () => {
    const { meters } = await start();
    expect(meters.reduction("track", 1, 0)).toBe(0);
    expect(meters.peak("master", null, 0, 2)).toBe(0);
  });
});
