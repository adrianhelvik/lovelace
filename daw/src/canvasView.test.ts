// @vitest-environment jsdom
import { beforeEach, describe, expect, it } from "vitest";
import { boundCanvasView, loadCanvasView, saveCanvasView } from "./canvasView";

beforeEach(() => {
  const values = new Map<string, string>();
  Object.defineProperty(window, "localStorage", { configurable: true, value: {
    getItem: (key: string) => values.get(key) ?? null,
    setItem: (key: string, value: string) => { values.set(key, value); },
    removeItem: (key: string) => { values.delete(key); },
    clear: () => values.clear(),
  } });
});

describe("canvas view restoration", () => {
  it("remembers each saved project's view independently", () => {
    const first = { x: -481, y: 120, zoom: .8 };
    const second = { x: 73, y: -390, zoom: 1.2 };
    saveCanvasView("/first.lvld", first);
    saveCanvasView("/second.lvld", second);
    expect(loadCanvasView("/first.lvld")).toEqual(first);
    expect(loadCanvasView("/second.lvld")).toEqual(second);
    expect(loadCanvasView("/missing.lvld")).toBeNull();
  });

  it("ignores malformed or unavailable saved views", () => {
    window.localStorage.setItem("lovelace-daw:canvas-views:v1", JSON.stringify([["/bad.lvld", { x: Infinity, y: 0, zoom: 1 }]]));
    expect(loadCanvasView("/bad.lvld")).toBeNull();
    window.localStorage.setItem("lovelace-daw:canvas-views:v1", "broken JSON");
    expect(loadCanvasView("/bad.lvld")).toBeNull();
  });

  it("keeps an approximate position when any canvas item remains in view", () => {
    const view = { x: -100, y: -80, zoom: 1 };
    expect(boundCanvasView(view, [{ x: 200, y: 100, width: 204, height: 126 }], 800, 500)).toBe(view);
  });

  it("reveals the closest item in two dimensions after scrolling past content", () => {
    const view = { x: -3000, y: -3000, zoom: 1 };
    const bounded = boundCanvasView(view, [
      { x: 1900, y: 0, width: 100, height: 100 },
      { x: 100, y: 1800, width: 100, height: 100 },
      { x: 2100, y: 2100, width: 100, height: 100 },
    ], 800, 500);
    expect(bounded).toEqual({ x: 400 - 2150, y: 250 - 2150, zoom: 1 });
  });

  it("handles negative coordinates and empty canvases", () => {
    const view = { x: 5000, y: 3000, zoom: .5 };
    expect(boundCanvasView(view, [], 800, 500)).toBe(view);
    expect(boundCanvasView(view, [{ x: -500, y: -200, width: 200, height: 100 }], 800, 500))
      .toEqual({ x: 600, y: 325, zoom: .5 });
  });
});
