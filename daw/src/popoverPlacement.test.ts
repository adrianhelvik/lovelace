import { describe, expect, it } from "vitest";
import { placePopover } from "./popoverPlacement";

const window900 = { width: 1440, height: 900 };
const chip = (top: number, left = 1160) => ({ left, top, right: left + 190, bottom: top + 20 });
const inside = (placed: { top: number; left: number; maxHeight: number }, size: { width: number; height: number }, viewport = window900) => {
  const height = Math.min(size.height, placed.maxHeight);
  return placed.top >= 0 && placed.left >= 0 && placed.top + height <= viewport.height && placed.left + size.width <= viewport.width;
};

describe("a popover placed next to the control that opens it", () => {
  const size = { width: 224, height: 220 };

  it("opens below the control when there is room", () => {
    const placed = placePopover(chip(100), size, window900);
    expect(placed.top).toBe(124);
    expect(inside(placed, size)).toBe(true);
  });

  it("opens above the control when there is no room below", () => {
    const placed = placePopover(chip(870), size, window900);
    expect(placed.top + size.height).toBeLessThanOrEqual(870);
    expect(inside(placed, size)).toBe(true);
  });

  it("stays whole inside the window when neither side has room", () => {
    const tall = { width: 224, height: 600 };
    const placed = placePopover(chip(450), tall, window900);
    expect(inside(placed, tall)).toBe(true);
  });

  it("scrolls inside itself when the window is shorter than the popover", () => {
    const short = { width: 1440, height: 300 };
    const placed = placePopover(chip(150), size.height > 0 ? { width: 224, height: 500 } : size, short);
    expect(placed.maxHeight).toBeLessThanOrEqual(300 - placed.top);
    expect(inside(placed, { width: 224, height: 500 }, short)).toBe(true);
  });

  it("moves left to stay inside the right edge", () => {
    const placed = placePopover(chip(100, 1400), size, window900);
    expect(placed.left + size.width).toBeLessThanOrEqual(1440);
  });
});
