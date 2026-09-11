import { describe, expect, it } from "vitest";
import { miniatureDropTarget, songDropAtPoint } from "./miniatureDrop";

describe("miniatureDropTarget", () => {
  const rect = { left: 100, top: 40, width: 224, height: 60 };

  it("maps track rows and snaps time to a quarter bar", () => {
    expect(miniatureDropTarget(177, 50, rect, [11, 12], 8)).toEqual({ trackId: 11, startBars: 2.75, row: 0 });
    expect(miniatureDropTarget(250, 65, rect, [11, 12], 8)).toEqual({ trackId: 12, startBars: 5.25, row: 1 });
  });

  it("reserves the bottom row for creating a track and rejects outside points", () => {
    expect(miniatureDropTarget(324, 95, rect, [11, 12], 8)).toEqual({ trackId: undefined, startBars: 8, row: 2 });
    expect(miniatureDropTarget(99, 50, rect, [11], 8)).toBeUndefined();
  });

  it("resolves the stable miniature element for external pointer handoffs", () => {
    const miniature = { getBoundingClientRect: () => rect };
    const card = { querySelector: () => miniature } as unknown as Element;
    const song = { id: 4, tracks: [{ id: 9, clips: [] }] };
    expect(songDropAtPoint(card, song, 212, 50)).toEqual({ trackId: 9, startBars: 4, row: 0 });
  });

  it("skips group rows and marks locked destinations as blocked", () => {
    const miniature = { getBoundingClientRect: () => rect };
    const card = { querySelector: () => miniature } as unknown as Element;
    const song = { id: 4, tracks: [
      { id: 8, is_group: true, clips: [] },
      { id: 9, locked: true, clips: [] },
      { id: 10, clips: [] },
    ] };
    expect(songDropAtPoint(card, song, 150, 50)).toMatchObject({ trackId: 9, row: 0, blocked: true });
    expect(songDropAtPoint(card, song, 150, 70)).toEqual({ trackId: 10, startBars: 1.75, row: 1 });
  });
});
