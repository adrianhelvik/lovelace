// @vitest-environment jsdom
import { beforeEach, describe, expect, it } from "vitest";
import { boundCanvasView, fitCanvasView, freeCardPosition, loadCanvasView, saveCanvasView } from "./canvasView";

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

describe("placing a new card", () => {
  const card = { width: 204, height: 126 };
  const overlaps = (a: { x: number; y: number }, b: { x: number; y: number; width: number; height: number }) =>
    a.x < b.x + b.width && a.x + card.width > b.x && a.y < b.y + b.height && a.y + card.height > b.y;

  it("keeps the preferred spot when it is free", () => {
    expect(freeCardPosition({ x: 10, y: 20 }, [{ x: 400, y: 0, width: 100, height: 100 }], card)).toEqual({ x: 10, y: 20 });
  });

  it("never lands inside a song, even when the preferred spot is deep inside one", () => {
    const song = { x: 0, y: 0, width: 1600, height: 900 };
    const position = freeCardPosition({ x: 700, y: 400 }, [song], card);
    expect(overlaps(position, song)).toBe(false);
  });
});

describe("fitting the canvas to its content", () => {
  it("frames the content tightly, without including the origin", () => {
    const view = fitCanvasView([{ x: 2000, y: 1000, width: 400, height: 200 }], 848, 448);
    expect(view).toEqual({ zoom: 1, x: 24 - 2000 + 200, y: 24 - 1000 + 100 });
  });

  it("zooms out to fit wide content and centres it", () => {
    const view = fitCanvasView([{ x: -100, y: 0, width: 100, height: 100 }, { x: 1400, y: 0, width: 100, height: 100 }], 848, 448)!;
    expect(view.zoom).toBe(.5);
    expect(view.x).toBe(24 + 100 * .5);
    expect(view.y).toBe(24 + (400 - 100 * .5) / 2);
  });

  it("returns nothing for an empty canvas", () => {
    expect(fitCanvasView([], 800, 500)).toBeNull();
  });
});
