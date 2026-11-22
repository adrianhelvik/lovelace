import { describe, expect, it } from "vitest";
import { panAfterDrag, panAfterKey, panLabel } from "./panDrag";

describe("pan drag", () => {
  it("moves a third of the way to one side on a 32 px drag, not all the way", () => {
    expect(panAfterDrag(0, 32, false)).toBe(0.32);
    expect(panLabel(panAfterDrag(0, 32, false))).toBe("R32");
  });

  it("moves five times less with Shift held", () => {
    expect(panAfterDrag(0, 32, true)).toBe(0.06);
  });

  it("stops at full left and full right", () => {
    expect(panAfterDrag(0.5, 500, false)).toBe(1);
    expect(panAfterDrag(-0.5, -500, false)).toBe(-1);
  });

  it("nudges with arrow keys and returns to centre with Home", () => {
    expect(panAfterKey(0, "ArrowRight")).toBe(0.05);
    expect(panAfterKey(0, "ArrowLeft")).toBe(-0.05);
    expect(panAfterKey(0.4, "Home")).toBe(0);
    expect(panAfterKey(0, "a")).toBeUndefined();
  });
});
