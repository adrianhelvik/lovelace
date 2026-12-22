// @vitest-environment jsdom
import { describe, expect, it } from "vitest";
import { parseVideoSource } from "./model";
import { moveLayer } from "./Stage";

describe("moving a layer on the stage", () => {
  it("moves every place its movements pass", () => {
    const source = [
      "shape dot template=ellipse",
      "place moon shape=dot at=5,5",
      "timeline duration=4s",
      "  0s..1s moon at 0,0 -> 10,10 -> 20,0",
      "  2s..3s moon at -> 40,50",
    ].join("\n");
    const model = parseVideoSource(source);
    const moved = moveLayer(source, model, model.layers[0]!, 1, 2);
    expect(moved).toContain("at=6,7");
    expect(moved).toContain("moon at 1,2 -> 11,12 -> 21,2");
    expect(moved).toContain("moon at -> 41,52");
  });
});
