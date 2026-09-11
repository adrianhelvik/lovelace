// @vitest-environment jsdom
import { createSignal } from "solid-js";
import { cleanup, fireEvent, render, screen } from "@solidjs/testing-library";
import { afterEach, describe, expect, it, vi } from "vitest";

import type { AutoPoint } from "../types";
import AutomationOverlay, { type AutoRange } from "./AutomationOverlay";

const range: AutoRange = {
  lo: 0,
  hi: 10,
  label: "Amount",
  fmt: (value) => value.toFixed(2),
};

function renderOverlay(initial: AutoPoint[]) {
  const [points, setPoints] = createSignal(initial);
  const onBeginEdit = vi.fn();
  render(() => (
    <div class="relative h-32 w-80">
      <AutomationOverlay
        range={range}
        points={points()}
        staticValue={5}
        songBeats={8}
        pixelsPerBeat={40}
        height={128}
        trackColor="#5b9dff"
        onChange={setPoints}
        onClose={() => {}}
        onBeginEdit={onBeginEdit}
      />
    </div>
  ));
  return { points, onBeginEdit };
}

function pointAt(beat: number) {
  return screen.getByRole("button", { name: new RegExp(`at ${beat.toFixed(2)} beats`) });
}

describe("AutomationOverlay keyboard point editing", () => {
  afterEach(cleanup);

  it("moves points with normal and Alt-fine steps, clamps both axes, and preserves curve metadata", async () => {
    const { points, onBeginEdit } = renderOverlay([
      { beat: 0, value: 0, curve: "exponential" },
      { beat: 8, value: 10, curve: "exponential" },
    ]);

    await fireEvent.keyDown(pointAt(0), { key: "ArrowLeft" });
    await fireEvent.keyDown(pointAt(0), { key: "ArrowDown" });
    expect(points()[0]).toEqual({ beat: 0, value: 0, curve: "exponential" });

    await fireEvent.keyDown(pointAt(0), { key: "ArrowRight" });
    expect(points()[0]).toEqual({ beat: 0.25, value: 0, curve: "exponential" });
    await fireEvent.keyDown(pointAt(0.25), { key: "ArrowRight", altKey: true });
    await fireEvent.keyDown(pointAt(0.275), { key: "ArrowUp" });
    await fireEvent.keyDown(pointAt(0.275), { key: "ArrowDown", altKey: true });
    expect(points()[0]).toEqual({ beat: 0.275, value: 0.09, curve: "exponential" });

    await fireEvent.keyDown(pointAt(8), { key: "ArrowRight" });
    await fireEvent.keyDown(pointAt(8), { key: "ArrowUp" });
    expect(points()[1]).toEqual({ beat: 8, value: 10, curve: "exponential" });
    expect(onBeginEdit).toHaveBeenCalledTimes(8);
  });

  it("deletes the focused point and keeps the whole curve's chosen shape on remaining points", async () => {
    const { points } = renderOverlay([
      { beat: 1, value: 2 },
      { beat: 5, value: 8 },
    ]);

    await fireEvent.click(screen.getByTitle("Step (hold)"));
    expect(points()).toEqual([
      { beat: 1, value: 2, curve: "step" },
      { beat: 5, value: 8, curve: "step" },
    ]);

    await fireEvent.keyDown(pointAt(1), { key: "Delete" });
    expect(points()).toEqual([{ beat: 5, value: 8, curve: "step" }]);
    expect(document.querySelector("polyline")?.getAttribute("stroke-dasharray")).toBe("4 3");
    expect(document.querySelector("polyline")?.getAttribute("points")).toBe("0,64 320,64");
    expect(screen.getAllByRole("button", { name: /Amount:/ })).toHaveLength(1);
  });

  it("seeds a two-endpoint static baseline before inserting the first visible automation point", async () => {
    const { points } = renderOverlay([]);
    const svg = document.querySelector("svg")!;
    Object.assign(svg, {
      setPointerCapture: vi.fn(),
      getBoundingClientRect: () => ({ left: 0, top: 0, width: 320, height: 128 }),
    });

    await fireEvent.pointerDown(svg, { button: 0, clientX: 160, clientY: 64, pointerId: 1 });
    expect(points()).toEqual([
      { beat: 0, value: 5 },
      { beat: 4, value: 5, curve: undefined },
      { beat: 8, value: 5 },
    ]);
  });
});

describe("AutomationOverlay pointer lifecycle", () => {
  afterEach(cleanup);

  function geometry(width = 320, height = 128) {
    const svg = document.querySelector("svg")!;
    Object.assign(svg, { getBoundingClientRect: () => ({ left: 100, top: 200, width, height }) });
    return svg;
  }

  it("tracks the owning window across redraws, ignores other pointers, and preserves grab offset when crossing points", async () => {
    const { points, onBeginEdit } = renderOverlay([{ beat: 1, value: 5 }, { beat: 5, value: 8 }]);
    geometry();
    await fireEvent.pointerDown(pointAt(1), { button: 0, pointerId: 7, clientX: 144, clientY: 267 });
    await fireEvent.pointerMove(window, { pointerId: 9, clientX: 420, clientY: 207 });
    expect(pointAt(1)).toBeTruthy();
    await fireEvent.pointerMove(window, { pointerId: 7, clientX: 244, clientY: 267 });
    expect(pointAt(3.5)).toBeTruthy();
    await fireEvent.pointerMove(window, { pointerId: 7, clientX: 384, clientY: 267 });
    expect(pointAt(7)).toBeTruthy();
    await fireEvent.pointerUp(window, { pointerId: 7, clientX: 384, clientY: 267 });
    expect(points()).toEqual([{ beat: 5, value: 8, curve: undefined }, { beat: 7, value: 5, curve: undefined }]);
    expect(onBeginEdit).toHaveBeenCalledOnce();
    await fireEvent.pointerMove(window, { pointerId: 7, clientX: 100, clientY: 200 });
    expect(points()[1]!.beat).toBe(7);
  });

  it("uses SVG coordinates under CSS scaling and cancels on blur without leaving handlers active", async () => {
    const { points } = renderOverlay([{ beat: 1, value: 5 }, { beat: 8, value: 8 }]);
    geometry(640, 256);
    await fireEvent.pointerDown(pointAt(1), { button: 0, pointerId: 3, clientX: 184, clientY: 332 });
    await fireEvent.pointerMove(window, { pointerId: 3, clientX: 344, clientY: 332 });
    expect(pointAt(3)).toBeTruthy();
    await fireEvent.blur(window);
    expect(pointAt(1)).toBeTruthy();
    await fireEvent.pointerUp(window, { pointerId: 3, clientX: 344, clientY: 332 });
    expect(points()).toEqual([{ beat: 1, value: 5 }, { beat: 8, value: 8 }]);
  });
});
