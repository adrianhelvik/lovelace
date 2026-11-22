import { describe, expect, it } from "vitest";
import { lockedMove, nextDragAxis, type DragAxis } from "./dragAxis";

/** The axis after a pointer path, one move at a time. */
function axisAlong(path: Array<[number, number]>): DragAxis {
  return path.reduce<DragAxis>((axis, [dx, dy]) => nextDragAxis(axis, dx, dy), null);
}

describe("drag axis lock", () => {
  it("keeps a mostly sideways drag on the sideways value", () => {
    const axis = axisAlong([[4, 1], [30, 6], [90, 15]]);
    expect(axis).toBe("x");
    expect(lockedMove(axis, 90, 15)).toEqual({ dx: 90, dy: 0 });
  });

  it("frees the other value once the pointer clearly moves that way", () => {
    const axis = axisAlong([[4, 1], [30, 6], [40, 30]]);
    expect(axis).toBe("both");
    expect(lockedMove(axis, 40, 30)).toEqual({ dx: 40, dy: 30 });
  });

  it("locks to up and down when that is the first move", () => {
    expect(axisAlong([[1, -5], [10, -40]])).toBe("y");
  });

  it("moves nothing before the pointer has moved a few pixels", () => {
    expect(axisAlong([[1, 1]])).toBeNull();
    expect(lockedMove(null, 1, 1)).toEqual({ dx: 0, dy: 0 });
  });
});
