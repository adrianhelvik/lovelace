import { describe, expect, it } from "vitest";
import { defaultNoteEditScope, resolveNoteEditTarget } from "./noteEditTarget";

describe("note edit targets", () => {
  it("makes an empty selection explicitly target all notes", () => {
    expect(defaultNoteEditScope(new Set())).toBe("all");
    expect(resolveNoteEditTarget("all", new Set(), 3)).toEqual({
      scope: "all", indices: new Set([0, 1, 2]), count: 3, label: "All 3 notes",
    });
  });

  it("filters stale selected indices", () => {
    expect(resolveNoteEditTarget("selected", new Set([1, 9]), 3)).toEqual({
      scope: "selected", indices: new Set([1]), count: 1, label: "Selected 1 note",
    });
  });
});
