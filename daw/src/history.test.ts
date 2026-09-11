import { describe, expect, it } from "vitest";

import { createDocumentHistory, createSessionHistory } from "./history";
import type { Session } from "./types";

const blank: Session = {
  bpm: 120,
  time_signature: [4, 4],
  tracks: [],
};

describe("session recovery history", () => {
  it("restores as dirty without manufacturing a blank undo step", () => {
    const history = createSessionHistory(blank);
    const recovered = { ...blank, bpm: 132 };

    history.restoreSession(recovered);
    expect(history.session()).toBe(recovered);
    expect(history.isDirty()).toBe(true);
    expect(history.canUndo()).toBe(false);

    history.markSaved(recovered);
    expect(history.isDirty()).toBe(false);
  });

  it("tracks an arbitrary canonical document with the same undo and dirty semantics", () => {
    const initial = { name: "Project", songs: 1 };
    const history = createDocumentHistory(initial);
    history.beginTransaction();
    const edited = { ...initial, songs: 2 };
    history.setSession(edited);
    expect(history.session()).toBe(edited);
    expect(history.isDirty()).toBe(true);
    history.undo();
    expect(history.session()).toBe(initial);
    expect(history.isDirty()).toBe(false);
    history.redo();
    expect(history.session()).toBe(edited);
  });

  it("starts a new undo branch after undo and discards abandoned redo state", () => {
    const initial = { value: "a" };
    const history = createDocumentHistory(initial);
    history.beginTransaction();
    history.setSession({ value: "b" });
    history.undo();
    history.setSession({ value: "c" });
    expect(history.canRedo()).toBe(false);
    expect(history.canUndo()).toBe(true);
    history.undo();
    expect(history.session()).toBe(initial);
  });
});
