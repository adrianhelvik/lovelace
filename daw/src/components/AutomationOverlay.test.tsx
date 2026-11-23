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

function renderOverlay(initial: AutoPoint[], extra: { snapBeats?: number } = {}) {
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
        beatsPerBar={4}
        snapBeats={extra.snapBeats}
      />
    </div>
  ));
  return { points, onBeginEdit };
}

function pointAt(beat: number) {
  const found = [...document.querySelectorAll<SVGCircleElement>("circle[data-pt]")]
    .find((circle) => Math.abs(Number(circle.getAttribute("cx")) - beat * 40) < 1e-6);
  if (!found) throw new Error(`no point at beat ${beat}`);
  return found;
}

describe("AutomationOverlay keyboard point editing", () => {
  afterEach(cleanup);

  it("moves a point in time with Shift and the side arrows, and its value with up and down, Alt for fine steps", async () => {
    const { points, onBeginEdit } = renderOverlay([
      { beat: 0, value: 0, curve: "exponential" },
      { beat: 8, value: 10, curve: "exponential" },
    ]);

    await fireEvent.keyDown(pointAt(0), { key: "ArrowLeft", shiftKey: true });
    await fireEvent.keyDown(pointAt(0), { key: "ArrowDown" });
    expect(points()[0]).toEqual({ beat: 0, value: 0, curve: "exponential" });

    await fireEvent.keyDown(pointAt(0), { key: "ArrowRight", shiftKey: true });
    expect(points()[0]).toEqual({ beat: 0.25, value: 0, curve: "exponential" });
    await fireEvent.keyDown(pointAt(0.25), { key: "ArrowRight", shiftKey: true, altKey: true });
    await fireEvent.keyDown(pointAt(0.275), { key: "ArrowUp" });
    await fireEvent.keyDown(pointAt(0.275), { key: "ArrowDown", altKey: true });
    expect(points()[0]).toEqual({ beat: 0.275, value: 0.09, curve: "exponential" });

    await fireEvent.keyDown(pointAt(8), { key: "ArrowRight", shiftKey: true });
    await fireEvent.keyDown(pointAt(8), { key: "ArrowUp" });
    expect(points()[1]).toEqual({ beat: 8, value: 10, curve: "exponential" });
    expect(onBeginEdit).toHaveBeenCalledTimes(8);
  });

  it("gives the lane one Tab stop, and the side arrows go from point to point", async () => {
    renderOverlay([{ beat: 0, value: 2 }, { beat: 4, value: 5 }, { beat: 8, value: 8 }]);
    const stops = [...document.querySelectorAll("circle[data-pt]")].filter((c) => c.getAttribute("tabindex") === "0");
    expect(stops).toHaveLength(1);
    (stops[0] as SVGElement).focus();
    await fireEvent.keyDown(document.activeElement!, { key: "ArrowRight" });
    expect(document.activeElement).toBe(pointAt(4));
    await fireEvent.keyDown(document.activeElement!, { key: "ArrowRight" });
    expect(document.activeElement).toBe(pointAt(8));
    await fireEvent.keyDown(document.activeElement!, { key: "ArrowLeft" });
    expect(document.activeElement).toBe(pointAt(4));
    expect([...document.querySelectorAll("circle[data-pt]")].filter((c) => c.getAttribute("tabindex") === "0")).toEqual([pointAt(4)]);
  });

  it("selects and focuses a point on a click, and says how to type its value", async () => {
    const { points } = renderOverlay([{ beat: 4, value: 5 }, { beat: 6, value: 8 }]);
    const svg = document.querySelector("svg")!;
    Object.assign(svg, { setPointerCapture: vi.fn(), getBoundingClientRect: () => ({ left: 0, top: 0, width: 320, height: 128 }) });
    const before = points();
    const at = { button: 0, clientX: 160, clientY: Number(pointAt(4).getAttribute("cy")), pointerId: 1 };
    await fireEvent.pointerDown(pointAt(4), at);
    await fireEvent.pointerUp(window, at);
    await Promise.resolve();
    expect(points()).toBe(before);
    expect(document.activeElement).toBe(pointAt(4));
    expect(screen.getByText("Double-click a point to type its value")).toBeTruthy();
  });

  it("takes a typed value after two quick presses on a point, as a real double-click makes", async () => {
    renderOverlay([{ beat: 4, value: 5 }, { beat: 6, value: 8 }]);
    const svg = document.querySelector("svg")!;
    Object.assign(svg, { setPointerCapture: vi.fn(), getBoundingClientRect: () => ({ left: 0, top: 0, width: 320, height: 128 }) });
    const at = { button: 0, clientX: 160, clientY: Number(pointAt(4).getAttribute("cy")) };
    await fireEvent.pointerDown(pointAt(4), { ...at, pointerId: 1, detail: 1 });
    await fireEvent.pointerUp(window, { ...at, pointerId: 1 });
    await fireEvent.pointerDown(pointAt(4), { ...at, pointerId: 1, detail: 2 });
    await fireEvent.pointerUp(window, { ...at, pointerId: 1 });
    expect(screen.getByRole("textbox", { name: "Amount at bar 2" })).toBeTruthy();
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
    // One point holds its value over the whole lane.
    expect(document.querySelector("polyline")?.getAttribute("stroke-dasharray")).toBeNull();
    const drawn = document.querySelector("polyline")!.getAttribute("points")!.split(" ").map((xy) => xy.split(",").map((n) => Number(Number(n).toFixed(3))).join(","));
    expect(drawn).toEqual(["0,29.8", "200,29.8", "320,29.8"]);
    expect(screen.getAllByRole("button", { name: /Amount:/ })).toHaveLength(1);
  });

  it("stores only the points the person makes, and draws flat lines before the first and after the last", async () => {
    const { points } = renderOverlay([]);
    const svg = document.querySelector("svg")!;
    Object.assign(svg, {
      setPointerCapture: vi.fn(),
      getBoundingClientRect: () => ({ left: 0, top: 0, width: 320, height: 128 }),
    });

    await fireEvent.pointerDown(svg, { button: 0, clientX: 40, clientY: 64, pointerId: 1 });
    await fireEvent.pointerUp(window, { button: 0, clientX: 40, clientY: 64, pointerId: 1 });
    expect(points()).toEqual([{ beat: 1, value: 5, curve: undefined }]);
    await fireEvent.pointerDown(svg, { button: 0, clientX: 160, clientY: 7, pointerId: 2 });
    await fireEvent.pointerUp(window, { button: 0, clientX: 160, clientY: 7, pointerId: 2 });
    expect(points()).toEqual([{ beat: 1, value: 5, curve: undefined }, { beat: 4, value: 10, curve: undefined }]);
    expect(document.querySelector("polyline")?.getAttribute("points")).toBe("0,64 40,64 160,7 320,7");
  });

  it("snaps a new point to the grid, and Alt places it freely", async () => {
    const { points } = renderOverlay([], { snapBeats: 1 });
    const svg = document.querySelector("svg")!;
    Object.assign(svg, {
      setPointerCapture: vi.fn(),
      getBoundingClientRect: () => ({ left: 0, top: 0, width: 320, height: 128 }),
    });
    await fireEvent.pointerDown(svg, { button: 0, clientX: 163, clientY: 64, pointerId: 1 });
    await fireEvent.pointerUp(window, { button: 0, clientX: 163, clientY: 64, pointerId: 1 });
    expect(points().map((p) => p.beat)).toEqual([4]);
    await fireEvent.pointerDown(svg, { button: 0, clientX: 203, clientY: 64, pointerId: 2, altKey: true });
    await fireEvent.pointerUp(window, { button: 0, clientX: 203, clientY: 64, pointerId: 2, altKey: true });
    expect(points().map((p) => p.beat)).toEqual([4, 5.075]);
  });

  it("shows a point's value and bar while the pointer is over it", async () => {
    renderOverlay([{ beat: 4, value: 5 }, { beat: 6, value: 8 }]);
    await fireEvent.pointerEnter(pointAt(4));
    expect(screen.getByText("5.00 · bar 2")).toBeTruthy();
    await fireEvent.pointerLeave(pointAt(4));
    await fireEvent.pointerEnter(pointAt(6));
    expect(screen.getByText("8.00 · bar 2.3")).toBeTruthy();
  });

  it("takes a typed value after a double-click on a point", async () => {
    const { points } = renderOverlay([{ beat: 4, value: 5 }, { beat: 6, value: 8 }]);
    await fireEvent.dblClick(pointAt(4));
    const field = screen.getByRole("textbox", { name: "Amount at bar 2" }) as HTMLInputElement;
    await fireEvent.input(field, { target: { value: "7" } });
    await fireEvent.keyDown(field, { key: "Enter" });
    expect(points()).toEqual([{ beat: 4, value: 7 }, { beat: 6, value: 8 }]);
    expect(screen.queryByRole("textbox", { name: "Amount at bar 2" })).toBeNull();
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

describe("AutomationOverlay value labels", () => {
  afterEach(cleanup);

  it("keeps the label of the first and the last point inside the lane", async () => {
    renderOverlay([{ beat: 0, value: 2 }, { beat: 8, value: 4 }]);
    await fireEvent.pointerEnter(pointAt(0));
    const first = screen.getByText("2.00 · bar 1");
    expect(first.style.left).toBe("0px");
    expect(first.className).not.toContain("-translate-x-1/2");
    await fireEvent.pointerLeave(pointAt(0));
    await fireEvent.pointerEnter(pointAt(8));
    const last = screen.getByText("4.00 · bar 3");
    expect(last.className).toContain("-translate-x-full");
  });
});
