import { describe, expect, it } from "vitest";
import { soundUseLabel } from "./soundUse";

describe("soundUseLabel", () => {
  it("says nothing about sharing when one phrase plays the sound", () => {
    expect(soundUseLabel(1)).toBeNull();
    expect(soundUseLabel(0)).toBeNull();
  });

  it("says shared, and what that means, when more phrases play it", () => {
    expect(soundUseLabel(3)).toEqual({ text: "Shared by 3 phrases", title: expect.stringContaining("changes all 3 phrases") as string });
  });

  it("names a sound that belongs to the track alone", () => {
    expect(soundUseLabel(undefined)?.text).toBe("This track only");
  });
});
