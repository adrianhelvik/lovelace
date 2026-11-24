// @vitest-environment jsdom
import { cleanup, fireEvent, render, waitFor } from "@solidjs/testing-library";
import { afterEach, describe, expect, it, vi } from "vitest";

const invoke = vi.hoisted(() => vi.fn((command: string) => {
  if (command === "analyze_beats") {
    return Promise.resolve({
      duration_seconds: 2,
      hits: [0, 0.5, 1.03, 1.5].map((seconds) => ({ seconds, strength: 0.9, rise_seconds: 0.001, bass: 0.8 })),
      tempo: { bpm: 120, confidence: 0.8, bar_seconds: 2, first_downbeat_seconds: 0 },
    });
  }
  if (command === "read_audio_peaks") return Promise.resolve({ left: Array.from({ length: 200 }, () => 0.5), right: null });
  return Promise.reject(new Error(command));
}));
vi.mock("@tauri-apps/api/core", () => ({ invoke, isTauri: () => true }));

import WarpEditor from "./WarpEditor";

afterEach(cleanup);

function setup(audio: string) {
  const changes: string[] = [];
  const view = render(() => <WarpEditor audio={audio} songBpm={120} beatsPerBar={4} onChange={(next) => changes.push(next)} />);
  const svg = view.container.querySelector<SVGSVGElement>("[data-warp-editor]")!;
  svg.getBoundingClientRect = () => ({ left: 0, top: 0, width: 1000, height: 160, right: 1000, bottom: 160, x: 0, y: 0, toJSON() {} });
  return { view, svg, changes };
}

describe("the warp marker editor", () => {
  it("draws each hit of the file on the clip's beats", async () => {
    const { view } = setup('warp(file("loop.wav"), tempo: 120)');
    await waitFor(() => expect(view.container.querySelectorAll("[data-hit-beat]")).toHaveLength(4));
    const beats = [...view.container.querySelectorAll("[data-hit-beat]")].map((line) => Number(line.getAttribute("data-hit-beat")));
    expect(beats).toEqual([0, 1, 2.06, 3]);
    expect(view.container.querySelector("[data-warp-waveform]")!.getAttribute("d")).not.toBe("");
  });

  it("adds a marker on a hit by a double-click near it", async () => {
    const { view, svg, changes } = setup('warp(file("loop.wav"), tempo: 120)');
    await waitFor(() => expect(view.container.querySelectorAll("[data-hit-beat]")).toHaveLength(4));
    // Beat 2.06 of 4 is at x = 515. The click lands a little off.
    fireEvent.dblClick(svg, { clientX: 518 });
    expect(changes[changes.length - 1]).toBe('warp(file("loop.wav"), tempo: 120, markers: [{ at: 1.03, beat: 2.06 }])');
  });

  it("moves a marker onto the beat by keys and removes it by Delete", async () => {
    const { view, changes } = setup('warp(file("loop.wav"), tempo: 120, markers: [{ at: 0.5, beat: 1 }, { at: 1.03, beat: 2.06 }, { at: 1.5, beat: 3 }])');
    const marker = await waitFor(() => {
      const found = view.container.querySelector<SVGGElement>('[data-warp-marker="1"]');
      expect(found).not.toBeNull();
      return found!;
    });
    fireEvent.keyDown(marker, { key: "ArrowLeft", shiftKey: true });
    expect(changes[changes.length - 1]).toBe('warp(file("loop.wav"), tempo: 120, markers: [{ at: 0.5, beat: 1 }, { at: 1.03, beat: 2 }, { at: 1.5, beat: 3 }])');
    fireEvent.keyDown(marker, { key: "Delete" });
    expect(changes[changes.length - 1]).toBe('warp(file("loop.wav"), tempo: 120, markers: [{ at: 0.5, beat: 1 }, { at: 1.5, beat: 3 }])');
  });
});
