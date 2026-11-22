import { describe, expect, it } from "vitest";
import { failureReason } from "./failureReason";

describe("failureReason", () => {
  it("says the engine is missing when the page runs in a plain browser", () => {
    expect(failureReason(new TypeError("Cannot read properties of undefined (reading 'invoke')")))
      .toBe(" This browser has no Lovelace engine. Open the project in the Lovelace app.");
  });

  it("names the file system problems a user can fix", () => {
    expect(failureReason("io: Permission denied (os error 13)")).toBe(" You don't have permission to write there.");
    expect(failureReason("io: No space left on device (os error 28)")).toBe(" The disk is full.");
  });

  it("quotes any other error in its own words and asks to try again", () => {
    expect(failureReason(new Error("render failed."))).toBe(' The error says: "render failed". Try again.');
  });

  it("shortens a very long error", () => {
    expect(failureReason("x".repeat(500)).length).toBeLessThan(200);
  });
});

describe("a refused copy to the clipboard", () => {

  it("says the browser did not allow it, and what to do", () => {
    const refused = Object.assign(new Error("Document is not focused."), { name: "NotAllowedError" });
    expect(failureReason(refused)).toBe(" The browser did not allow it. Click in the window and try again.");
  });
});
