import { describe, expect, it, vi } from "vitest";

import { createDocumentHistory } from "./history";
import { createSoundTry, type TrySound } from "./soundTry";

type Doc = { sound: string; name?: string; other: number };

/** A document with an earlier edit already undone, so both lists hold a step. */
function start() {
  const history = createDocumentHistory<Doc>({ sound: "sine", other: 0 });
  history.setSession({ sound: "sine", other: 1 });
  history.beginTransaction();
  history.setSession({ sound: "sine", other: 2 });
  history.undo();
  const before = { session: history.session(), canUndo: history.canUndo(), canRedo: history.canRedo() };
  const onEnd = vi.fn();
  const apply = (sound: TrySound) => history.setSession((doc) => doc && { ...doc, sound: sound.expression, name: sound.name });
  const tryer = createSoundTry({ history, apply, onEnd });
  return { history, tryer, onEnd, before };
}

describe("trying sounds on a track", () => {
  it("puts each sound stepped to on the track at once", () => {
    const { history, tryer } = start();
    tryer.begin({ expression: "sine" });
    expect(tryer.active()).toBe(true);
    tryer.step({ expression: "saw" });
    expect(history.session()!.sound).toBe("saw");
    tryer.step({ expression: "square", name: "Square Bass" });
    expect(history.session()).toEqual({ sound: "square", name: "Square Bass", other: 1 });
    expect(tryer.tried()).toEqual({ expression: "square", name: "Square Bass" });
  });

  it("keeps the last sound as one undo step, however many were tried", () => {
    const { history, tryer, onEnd, before } = start();
    tryer.begin({ expression: "sine" });
    for (const sound of ["saw", "square", "fm", "pluck"]) tryer.step({ expression: sound });
    tryer.keep();
    expect(onEnd).toHaveBeenCalledWith("kept");
    expect(tryer.active()).toBe(false);
    expect(history.stepOpen()).toBe(false);
    expect(history.session()!.sound).toBe("pluck");
    expect(history.canRedo()).toBe(false);
    history.undo();
    expect(history.session()).toBe(before.session);
    history.undo();
    expect(history.session()).toEqual({ sound: "sine", other: 0 });
    expect(history.canUndo()).toBe(false);
  });

  it("starts a new undo step for the next edit after a keep", () => {
    const { history, tryer } = start();
    tryer.begin({ expression: "sine" });
    tryer.step({ expression: "saw" });
    tryer.keep();
    history.setSession((doc) => doc && { ...doc, other: 9 });
    history.undo();
    expect(history.session()!.sound).toBe("saw");
    expect(history.session()!.other).toBe(1);
  });

  it("leaves the document and both undo lists as they were after a revert", () => {
    const { history, tryer, onEnd, before } = start();
    tryer.begin({ expression: "sine" });
    tryer.step({ expression: "saw" });
    tryer.step({ expression: "square" });
    tryer.revert();
    expect(onEnd).toHaveBeenCalledWith("reverted");
    expect(history.session()).toBe(before.session);
    expect(history.canUndo()).toBe(before.canUndo);
    expect(history.canRedo()).toBe(before.canRedo);
    expect(history.stepOpen()).toBe(false);
    // The redo list is the one from before: redo brings back the edit undone.
    history.redo();
    expect(history.session()).toEqual({ sound: "sine", other: 2 });
  });

  it("leaves no undo step when the try ends on the sound it started with", () => {
    const { history, tryer, before } = start();
    tryer.begin({ expression: "sine" });
    tryer.step({ expression: "saw" });
    tryer.step({ expression: "sine" });
    tryer.keep();
    expect(history.session()).toBe(before.session);
    expect(history.canRedo()).toBe(true);
  });

  it("keeps the try when an edit is made elsewhere, so the edit is its own step and survives", () => {
    const { history, tryer, onEnd } = start();
    tryer.begin({ expression: "sine" });
    tryer.step({ expression: "saw" });
    history.setSession((doc) => doc && { ...doc, other: 7 });
    expect(onEnd).toHaveBeenCalledWith("interrupted");
    expect(tryer.active()).toBe(false);
    expect(history.session()).toEqual({ sound: "saw", other: 7 });
    // A revert after the try ended does nothing.
    tryer.revert();
    expect(history.session()).toEqual({ sound: "saw", other: 7 });
    history.undo();
    expect(history.session()!).toEqual({ sound: "saw", other: 1 });
    history.undo();
    expect(history.session()!).toEqual({ sound: "sine", other: 1 });
  });

  it("applies an edit made elsewhere on the start when the try had come back to it", () => {
    const { history, tryer, before } = start();
    tryer.begin({ expression: "sine" });
    tryer.step({ expression: "saw" });
    tryer.step({ expression: "sine" });
    history.setSession((doc) => doc && { ...doc, other: 7 });
    expect(history.session()).toEqual({ sound: "sine", other: 7 });
    history.undo();
    expect(history.session()).toBe(before.session);
  });

  it("keeps the try before an undo, so the undo takes back the whole try", () => {
    const { history, tryer, onEnd, before } = start();
    tryer.begin({ expression: "sine" });
    tryer.step({ expression: "saw" });
    tryer.step({ expression: "square" });
    history.undo();
    expect(onEnd).toHaveBeenCalledWith("interrupted");
    expect(history.session()).toBe(before.session);
    history.redo();
    expect(history.session()!.sound).toBe("square");
  });

  it("ends without touching the new history when a project is opened", () => {
    const { history, tryer, onEnd } = start();
    tryer.begin({ expression: "sine" });
    tryer.step({ expression: "saw" });
    history.resetSession({ sound: "organ", other: 0 });
    expect(onEnd).toHaveBeenCalledWith("interrupted");
    expect(history.session()).toEqual({ sound: "organ", other: 0 });
    expect(history.canUndo()).toBe(false);
    tryer.revert();
    expect(history.session()).toEqual({ sound: "organ", other: 0 });
  });

  it("ignores an edit elsewhere that changes nothing", () => {
    const { history, tryer, onEnd } = start();
    tryer.begin({ expression: "sine" });
    tryer.step({ expression: "saw" });
    history.setSession((doc) => doc);
    expect(onEnd).not.toHaveBeenCalled();
    expect(tryer.active()).toBe(true);
  });

  it("does nothing on a step, keep or revert when no try is open", () => {
    const { history, tryer, onEnd, before } = start();
    tryer.step({ expression: "saw" });
    tryer.keep();
    tryer.revert();
    expect(history.session()).toBe(before.session);
    expect(onEnd).not.toHaveBeenCalled();
  });
});
