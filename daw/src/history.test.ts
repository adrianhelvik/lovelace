import { afterEach, describe, expect, it, vi } from "vitest";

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

describe("undo steps held open for one pointer gesture", () => {
  afterEach(() => vi.restoreAllMocks());

  function clock() {
    let now = 1000;
    vi.spyOn(performance, "now").mockImplementation(() => now);
    return { advance: (ms: number) => { now += ms; } };
  }

  it("keeps every change between openStep and closeStep in one step, however long it takes", () => {
    const time = clock();
    const history = createDocumentHistory({ value: 0 });
    history.openStep();
    history.setSession({ value: 1 });
    time.advance(5000);
    history.setSession({ value: 2 });
    history.closeStep();

    history.undo();
    expect(history.session()).toEqual({ value: 0 });
    expect(history.canUndo()).toBe(false);
  });

  it("keeps a change that asks for a new step inside the open step", () => {
    clock();
    const history = createDocumentHistory({ value: 0 });
    history.openStep();
    history.beginTransaction();
    history.setSession({ value: 1 });
    history.beginTransaction();
    history.setSession({ value: 2 });
    history.closeStep();

    history.undo();
    expect(history.session()).toEqual({ value: 0 });
  });

  it("starts a new step for each opened step, even when they follow quickly", () => {
    clock();
    const history = createDocumentHistory({ value: 0 });
    history.openStep();
    history.setSession({ value: 1 });
    history.closeStep();
    history.openStep();
    history.setSession({ value: 2 });
    history.closeStep();

    history.undo();
    expect(history.session()).toEqual({ value: 1 });
  });

  it("starts a new step for a change right after a closed step", () => {
    clock();
    const history = createDocumentHistory({ value: 0 });
    history.openStep();
    history.setSession({ value: 1 });
    history.closeStep();
    history.setSession({ value: 2 });

    history.undo();
    expect(history.session()).toEqual({ value: 1 });
  });
});

describe("putting back a gesture", () => {
  it("returns to the mark with no undo step left behind, and keeps the redo list", () => {
    const h = createDocumentHistory<{ v: number }>({ v: 0 });
    h.setSession({ v: 1 });
    h.beginTransaction();
    h.setSession({ v: 2 });
    h.undo();
    const mark = h.mark();
    h.openStep();
    h.setSession({ v: 5 });
    h.setSession({ v: 6 });
    h.revert(mark);
    expect(h.session()).toEqual({ v: 1 });
    expect(h.stepOpen()).toBe(false);
    expect(h.canRedo()).toBe(true);
    h.undo();
    expect(h.session()).toEqual({ v: 0 });
    expect(h.canUndo()).toBe(false);
  });
});

describe("hearing about a change before it happens", () => {
  it("says what is about to change, and only when something changes", () => {
    const h = createDocumentHistory<{ v: number }>({ v: 0 });
    const causes: string[] = [];
    const stop = h.onWillChange((cause) => causes.push(cause));
    h.setSession((doc) => doc);
    h.undo();
    h.redo();
    expect(causes).toEqual([]);
    h.setSession({ v: 1 });
    h.undo();
    h.redo();
    h.resetSession({ v: 5 });
    expect(causes).toEqual(["edit", "undo", "redo", "reset"]);
    stop();
    h.setSession({ v: 6 });
    expect(causes).toHaveLength(4);
  });

  it("lets a listener close an open step, so the change becomes a step of its own", () => {
    const h = createDocumentHistory<{ v: number }>({ v: 0 });
    h.openStep();
    h.setSession({ v: 1 });
    h.onWillChange(() => h.closeStep());
    h.setSession({ v: 2 });
    h.undo();
    expect(h.session()).toEqual({ v: 1 });
  });

  it("applies an edit on top of the document a listener put back", () => {
    const h = createDocumentHistory<{ v: number; w: number }>({ v: 0, w: 0 });
    const mark = h.mark();
    h.openStep();
    h.setSession({ v: 1, w: 0 });
    const stop = h.onWillChange(() => { stop(); h.revert(mark); });
    h.setSession((doc) => doc && { ...doc, w: 1 });
    expect(h.session()).toEqual({ v: 0, w: 1 });
    h.undo();
    expect(h.session()).toEqual({ v: 0, w: 0 });
  });
});
