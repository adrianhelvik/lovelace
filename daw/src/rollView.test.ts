import { expect, it } from "vitest";
import { phraseLengthUnit, rollViewBeats } from "./rollView";

it("shows the phrase and a little room after it, never more than the clip", () => {
  expect(rollViewBeats(4, 56, 4)).toBe(8);
  expect(rollViewBeats(64, 64, 4)).toBe(64);
  expect(rollViewBeats(32, 64, 4)).toBe(40);
  expect(rollViewBeats(3, 42, 3)).toBe(6);
});

it("says a phrase's length in bars and beats, with the right word for one", () => {
  expect(phraseLengthUnit(1, 4)).toBe("bar");
  expect(phraseLengthUnit(4, 4)).toBe("bars");
  expect(phraseLengthUnit(32 / 3, 3)).toBe("bars · 10 bars 2 beats");
});
