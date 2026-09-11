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
