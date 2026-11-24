// @vitest-environment jsdom
import { describe, expect, it, vi } from "vitest";
import type { Note } from "../types";
import { createNoteMotionBrush, type NoteMotionBrushPreview } from "./createNoteMotionBrush";

function pointer(type: string, x: number, y: number) {
  const event = new MouseEvent(type, { bubbles: true, cancelable: true, button: 0, clientX: x, clientY: y });
  Object.defineProperty(event, "pointerId", { value: 9 });
  return event as unknown as PointerEvent;
}

function noteElement(index: number, left: number, top: number, right: number, bottom: number) {
  const element = document.createElement("div");
  element.dataset.noteIndex = String(index);
  vi.spyOn(element, "getBoundingClientRect").mockReturnValue({ left, top, right, bottom, width: right - left, height: bottom - top, x: left, y: top, toJSON: () => ({}) });
  return element;
}

const vibrato = { rate: { kind: "hz" as const, value: 5 }, depth: { from: -.2, to: .2, curve: "linear" as const } };

describe("createNoteMotionBrush", () => {
  it("cancels preview without beginning or committing an edit", () => {
    const notes: Note[] = [{ pitch: 60, start_beats: 0, length_beats: 1, velocity: .8, expression: { vibrato } }];
    const preview = vi.fn<(preview: NoteMotionBrushPreview | null) => void>();
    const begin = vi.fn();
    const commit = vi.fn();
    const source = document.body.appendChild(document.createElement("button"));
    const brush = createNoteMotionBrush({ getNotes: () => notes, getSelection: () => new Set(), getNoteElements: () => [], onPreview: preview, onBeginEdit: begin, onCommit: commit });
    source.addEventListener("pointerdown", (event) => brush.start(event, 0, "vibrato"));
    source.dispatchEvent(pointer("pointerdown", 10, 10));
    window.dispatchEvent(new Event("blur"));
    window.dispatchEvent(pointer("pointerup", 20, 20));
    expect(preview).toHaveBeenLastCalledWith(null);
    expect(begin).not.toHaveBeenCalled();
    expect(commit).not.toHaveBeenCalled();
    expect(notes[0]!.expression?.vibrato).toBe(vibrato);
    source.remove();
  });

  it("drops onto a selected group and commits immutable notes once", () => {
    const notes: Note[] = [
      { pitch: 60, start_beats: 0, length_beats: 1, velocity: .8, expression: { vibrato } },
      { pitch: 62, start_beats: 1, length_beats: .5, velocity: .5, muted: true, attributes: { pan: -.4 }, expression: { bend: { from: 0, to: 1, curve: "ease_in" } } },
      { pitch: 64, start_beats: 2, length_beats: .75, velocity: .65 },
    ];
    const original = structuredClone(notes);
    const elements = [noteElement(1, 40, 40, 70, 46), noteElement(2, 80, 80, 110, 86)];
    const preview = vi.fn<(preview: NoteMotionBrushPreview | null) => void>();
    const begin = vi.fn();
    let committed: Note[] | undefined;
    const commit = vi.fn((update: (value: Note[]) => Note[]) => { committed = update(notes); });
    const source = document.body.appendChild(document.createElement("button"));
    const brush = createNoteMotionBrush({ getNotes: () => notes, getSelection: () => new Set([1, 2]), getNoteElements: () => elements, onPreview: preview, onBeginEdit: begin, onCommit: commit });
    source.addEventListener("pointerdown", (event) => brush.start(event, 0, "vibrato"));
    source.dispatchEvent(pointer("pointerdown", 20, 20));
    window.dispatchEvent(pointer("pointerup", 55, 43));

    expect(begin).toHaveBeenCalledTimes(1);
    expect(commit).toHaveBeenCalledTimes(1);
    expect(notes).toEqual(original);
    expect(committed?.[1]).toMatchObject({ pitch: 62, muted: true, attributes: { pan: -.4 }, expression: { bend: original[1]!.expression!.bend, vibrato } });
    expect(committed?.[2]).toMatchObject({ pitch: 64, length_beats: .75, velocity: .65, expression: { vibrato } });
    expect(committed?.[1]).not.toBe(notes[1]);
    expect(committed?.[1]!.expression?.vibrato).not.toBe(vibrato);
    source.remove();
  });

  it.each([true, false])("only copies at release, ignoring crossed notes (empty drop: %s)", (emptyDrop) => {
    const notes: Note[] = [
      { pitch: 60, start_beats: 0, length_beats: 1, velocity: .8, expression: { vibrato } },
      { pitch: 62, start_beats: 0, length_beats: 1, velocity: .8 },
      { pitch: 64, start_beats: 0, length_beats: 1, velocity: .8 },
    ];
    const preview = vi.fn<(preview: NoteMotionBrushPreview | null) => void>();
    const commit = vi.fn((update: (notes: Note[]) => Note[]) => update(notes));
    const source = document.body.appendChild(document.createElement("button"));
    const brush = createNoteMotionBrush({ getNotes: () => notes, getSelection: () => new Set(),
      getNoteElements: () => [noteElement(1, 40, 40, 70, 46), noteElement(2, 80, 80, 110, 86)],
      onPreview: preview, onCommit: commit });
    source.addEventListener("pointerdown", (event) => brush.start(event, 0, "vibrato"));
    source.dispatchEvent(pointer("pointerdown", 20, 20));
    window.dispatchEvent(pointer("pointermove", 55, 43));
    expect(preview.mock.lastCall?.[0]?.targets).toEqual(new Set([1]));
    window.dispatchEvent(pointer("pointermove", 95, 83));
    expect(preview.mock.lastCall?.[0]?.targets).toEqual(new Set([2]));
    expect(commit).not.toHaveBeenCalled();
    window.dispatchEvent(pointer("pointerup", emptyDrop ? 120 : 95, emptyDrop ? 120 : 83));
    if (emptyDrop) expect(commit).not.toHaveBeenCalled();
    else {
      const result = commit.mock.results[0]!.value as Note[];
      expect(result[1]).toBe(notes[1]);
      expect(result[2]!.expression?.vibrato).toEqual(vibrato);
    }
    source.remove();
  });

  it("does not drop onto a note covered by another surface", () => {
    const notes: Note[] = [
      { pitch: 60, start_beats: 0, length_beats: 1, velocity: .8, expression: { vibrato } },
      { pitch: 64, start_beats: 0, length_beats: 1, velocity: .8 },
    ];
    const commit = vi.fn();
    const target = noteElement(1, 10, 10, 80, 80);
    const source = document.body.appendChild(document.createElement("button"));
    const previous = Object.getOwnPropertyDescriptor(document, "elementFromPoint");
    Object.defineProperty(document, "elementFromPoint", { configurable: true, value: () => document.createElement("section") });
    const drag = createNoteMotionBrush({ getNotes: () => notes, getSelection: () => new Set(), getNoteElements: () => [target], onPreview: () => {}, onCommit: commit });
    source.addEventListener("pointerdown", (event) => drag.start(event, 0, "vibrato"));
    source.dispatchEvent(pointer("pointerdown", 0, 0));
    window.dispatchEvent(pointer("pointerup", 40, 40));
    expect(commit).not.toHaveBeenCalled();
    if (previous) Object.defineProperty(document, "elementFromPoint", previous);
    else delete (document as unknown as { elementFromPoint?: unknown }).elementFromPoint;
    source.remove();
  });

});
