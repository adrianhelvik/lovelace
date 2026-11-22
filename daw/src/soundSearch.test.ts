import { describe, expect, it } from "vitest";
import { localSoundSearchTokens, matchesLocalSoundSearch, rankLocalSoundSearch } from "./soundSearch";

describe("local sound search", () => {
  it("ignores grammatical filler and tokenizes punctuation", () => {
    expect(localSoundSearchTokens("A bass, with sine sounds please")).toEqual(["bass", "sine"]);
    expect(matchesLocalSoundSearch("bass with sine", ["Sub Sine", "Clean bass"])).toBe(true);
  });

  it("keeps comparative intent words conservative", () => {
    expect(localSoundSearchTokens("less metallic, more soft")).toEqual(["less", "metallic", "more", "soft"]);
    expect(matchesLocalSoundSearch("less metallic", ["Metallic pluck"])).toBe(false);
  });

  it("exports stable local ranking for semantic-search comparisons", () => {
    const candidates = [
      { name: "Bass", description: "deep sine" },
      { name: "Pluck", description: "soft short" },
    ];
    expect(rankLocalSoundSearch("soft pluck", candidates, (item) => [item.name, item.description]))
      .toEqual([candidates[1]]);
  });
});

describe("ranked search shared by the sound and effect pickers", async () => {
  const { rankSearch } = await import("./soundSearch");
  const items = [
    { name: "Low-pass filter", text: "Rolls off high frequencies." },
    { name: "Shelf EQ", text: "Tone control." },
  ];
  it("matches the start of a word, not the middle of one", () => {
    expect(rankSearch("eq", items, (item) => ({ name: item.name, text: [item.text] }))).toEqual([items[1]]);
  });
  it("ranks a match in the name above a match in the text", () => {
    const both = [{ name: "Warm pad", text: "bright" }, { name: "Bright keys", text: "warm" }];
    expect(rankSearch("bright", both, (item) => ({ name: item.name, text: [item.text] }))).toEqual([both[1], both[0]]);
  });
});
