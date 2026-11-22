import { describe, expect, it } from "vitest";
import { EFFECT_CATALOG } from "./effects";
import { effectSearchHint, rankEffects } from "./effectSearch";

const top = (query: string, count = 3) => rankEffects(query, EFFECT_CATALOG).slice(0, count).map((def) => def.label);

describe("searching effects", () => {
  it("lists the EQ first for \"eq\", then the other EQs, and no filter that only says frequencies", () => {
    expect(top("eq", 1)).toEqual(["EQ"]);
    expect(top("eq", 4)).toEqual(expect.arrayContaining(["Shelf EQ", "Parametric band", "Tilt EQ"]));
    expect(rankEffects("eq", EFFECT_CATALOG).map((def) => def.label)).not.toContain("Low-pass filter");
  });

  it("ranks a match in the name above a match in the description", () => {
    expect(top("filter", 4)).toEqual(["Low-pass filter", "High-pass filter", "Band-pass filter", "Ladder filter"]);
  });

  it("finds effects by the everyday words people use", () => {
    expect(top("equalizer", 1)).toEqual(["EQ"]);
    expect(top("equalizer", 4)).toEqual(expect.arrayContaining(["Shelf EQ", "Parametric band", "Tilt EQ"]));
    expect(top("low cut", 2)).toEqual(expect.arrayContaining(["EQ", "High-pass filter"]));
    expect(top("high cut", 2)).toEqual(expect.arrayContaining(["EQ", "Low-pass filter"]));
    expect(top("echo", 1)).toEqual(["Delay"]);
    expect(top("comp", 1)).toEqual(["Compressor"]);
    expect(top("verb", 1)).toEqual(["Reverb"]);
    expect(top("distortion")).toEqual(expect.arrayContaining(["Overdrive"]));
    expect(top("width", 1)).toEqual(["Stereo width"]);
  });

  it("points a search for sidechain at ducking, which does that job here", () => {
    expect(effectSearchHint("sidechain")).toMatch(/Duck/);
    expect(effectSearchHint("reverb")).toBeNull();
  });
});
