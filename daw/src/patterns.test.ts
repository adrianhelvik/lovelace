import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { addUserPattern, loadUserPatterns, renameUserPattern } from "./patterns";

function memoryStorage() {
  const items = new Map<string, string>();
  return {
    getItem: (key: string) => items.get(key) ?? null,
    setItem: (key: string, value: string) => { items.set(key, value); },
  };
}

const notes = (pitch: number) => [{ pitch, start_beats: 0, length_beats: 1, velocity: 0.8 }];

describe("renaming a saved pattern", () => {
  beforeEach(() => vi.stubGlobal("window", { localStorage: memoryStorage() }));
  afterEach(() => vi.unstubAllGlobals());

  it("refuses a name another pattern already has and keeps both patterns", () => {
    addUserPattern("Groove", notes(60), 1);
    addUserPattern("Fill", notes(72), 1);

    const result = renameUserPattern("Fill", "Groove");

    expect(result).toEqual({ error: "A saved phrase called \"Groove\" already exists. Choose another name." });
    expect(loadUserPatterns().map(({ name, notes }) => [name, notes[0]!.pitch]).sort())
      .toEqual([["Fill", 72], ["Groove", 60]]);
  });

  it("renames in place and keeps the notes", () => {
    addUserPattern("Fill", notes(72), 2);

    const result = renameUserPattern("Fill", "  Big fill ");

    expect("patterns" in result && result.patterns.map(({ name, length_bars }) => [name, length_bars])).toEqual([["Big fill", 2]]);
    expect(loadUserPatterns()[0]!.notes[0]!.pitch).toBe(72);
  });

  it("keeps the pattern when the new name is the same", () => {
    addUserPattern("Fill", notes(72), 1);

    renameUserPattern("Fill", "Fill");

    expect(loadUserPatterns().map(({ name }) => name)).toEqual(["Fill"]);
  });
});

describe("saving a pattern", () => {
  beforeEach(() => vi.stubGlobal("window", { localStorage: memoryStorage() }));
  afterEach(() => vi.unstubAllGlobals());

  it("refuses a name another pattern already has and keeps the saved notes", () => {
    addUserPattern("Groove", notes(60), 1);

    const result = addUserPattern("Groove", notes(72), 1);

    expect(result).toEqual({ error: "A saved phrase called \"Groove\" already exists. Choose another name." });
    expect(loadUserPatterns().map(({ name, notes }) => [name, notes[0]!.pitch])).toEqual([["Groove", 60]]);
  });

  it("saves a new name", () => {
    const result = addUserPattern("  Fill ", notes(72), 1.5);

    expect("patterns" in result && result.patterns.map(({ name, length_bars }) => [name, length_bars])).toEqual([["Fill", 2]]);
  });
});
