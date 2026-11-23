import { describe, expect, it } from "vitest";
import { createPlayheadFollow, type FollowView } from "./playheadFollow";

const view = (scrollLeft: number): FollowView => ({ scrollLeft, width: 1000, covered: 0 });

describe("a timeline following the playhead", () => {
  it("turns the page when the playhead nears the right edge", () => {
    const follow = createPlayheadFollow();
    expect(follow.step(view(0), 500)).toBeNull();
    const to = follow.step(view(0), 980);
    expect(to).toBe(932);
  });

  it("stays where the person scrolled to while the playhead is out of view", () => {
    const follow = createPlayheadFollow();
    follow.step(view(0), 500);
    follow.scrolled(3000);
    expect(follow.step(view(3000), 520)).toBeNull();
    expect(follow.step(view(3000), 1100)).toBeNull();
  });

  it("follows again once the playhead reaches the part the person scrolled to", () => {
    const follow = createPlayheadFollow();
    follow.step(view(0), 500);
    follow.scrolled(800);
    expect(follow.step(view(800), 700)).toBeNull();
    expect(follow.step(view(800), 900)).toBeNull();
    expect(follow.step(view(800), 1790)).toBe(1742);
  });

  it("follows a loop back to its start while following", () => {
    const follow = createPlayheadFollow();
    const to = follow.step(view(0), 980)!;
    follow.landed(to);
    follow.scrolled(to);
    expect(follow.step(view(to), 100)).toBe(52);
  });

  it("brings the playhead into view when playback starts", () => {
    const follow = createPlayheadFollow();
    follow.step(view(0), 100);
    follow.scrolled(5000);
    follow.restart();
    expect(follow.step(view(5000), 100)).toBe(52);
  });
});
