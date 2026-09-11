// @vitest-environment jsdom
import { createSignal } from "solid-js";
import { cleanup, fireEvent, render, screen } from "@solidjs/testing-library";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { Note } from "../types";
import NoteMotionControls from "./NoteMotionControls";

function note(pitch: number): Note {
  return {
    pitch, start_beats: pitch / 10, length_beats: 2, velocity: 0.8,
    attributes: { pan: -0.2 },
    expression: { bend: { from: -2, to: 3, curve: "ease_out" } },
  };
}

function renderControls(initial: Note[]) {
  const [notes, setNotes] = createSignal(initial);
  render(() => <NoteMotionControls notes={notes()} bpm={120} onTransform={(edit) => setNotes((current) => current.map(edit))} />);
  return notes;
}

function pointer(type: "pointerdown" | "pointermove" | "pointerup" | "pointercancel", x: number, y: number, pointerId = 7) {
  const event = new MouseEvent(type, { bubbles: true, cancelable: true, clientX: x, clientY: y });
  Object.defineProperty(event, "pointerId", { value: pointerId });
  return event;
}

describe("NoteMotionControls", () => {
  afterEach(cleanup);

  it("shapes pitch, vibrato, and tremolo independently across a group", async () => {
    const notes = renderControls([note(60), note(64)]);

    await fireEvent.input(screen.getByLabelText("Motion from"), { target: { value: "-5" } });
    expect(notes().map((note) => note.expression?.bend?.from)).toEqual([-5, -5]);
    await fireEvent.keyDown(screen.getByRole("slider", { name: "Motion start" }), { key: "ArrowRight" });
    expect(notes().map((note) => note.expression?.bend?.from)).toEqual([-4, -4]);

    await fireEvent.click(screen.getByRole("tab", { name: "Vibrato" }));
    await fireEvent.click(screen.getByRole("button", { name: "Enable" }));
    await fireEvent.input(screen.getByLabelText("Motion to"), { target: { value: "72" } });
    await fireEvent.change(screen.getByLabelText("Motion rate mode"), { target: { value: "hz" } });
    await fireEvent.change(screen.getByLabelText("Motion rate Hz"), { target: { value: "8" } });

    expect(notes().map((note) => note.expression?.bend?.from)).toEqual([-4, -4]);
    expect(notes().map((note) => note.expression?.vibrato)).toEqual([
      { rate: { kind: "hz", value: 8 }, depth: { from: 0, to: 72, curve: "ease_in" } },
      { rate: { kind: "hz", value: 8 }, depth: { from: 0, to: 72, curve: "ease_in" } },
    ]);

    await fireEvent.click(screen.getByRole("tab", { name: "Tremolo" }));
    await fireEvent.click(screen.getByRole("button", { name: "Enable" }));
    await fireEvent.input(screen.getByLabelText("Motion from"), { target: { value: "0.25" } });
    expect(notes().map((note) => note.expression?.tremolo?.depth.from)).toEqual([0.25, 0.25]);
    expect(notes().every((note) => note.attributes?.pan === -0.2 && note.expression?.bend && note.expression?.vibrato)).toBe(true);
  });

  it("removes only the active gesture and exposes mixed settings compactly", async () => {
    const notes = renderControls([
      { ...note(60), expression: { ...note(60).expression, vibrato: { rate: { kind: "beats", value: 0.5 }, depth: { from: 0, to: 30, curve: "ease_in" } } } },
      { ...note(64), expression: { ...note(64).expression, vibrato: { rate: { kind: "hz", value: 7 }, depth: { from: 5, to: 40, curve: "ease_out" } } } },
    ]);

    await fireEvent.click(screen.getByRole("tab", { name: "Vibrato" }));
    expect(screen.getByText(/mixed/)).toBeTruthy();
    await fireEvent.click(screen.getByRole("button", { name: "Remove" }));
    expect(notes().map((note) => note.expression?.vibrato)).toEqual([undefined, undefined]);
    expect(notes().map((note) => note.expression?.bend)).toEqual([
      { from: -2, to: 3, curve: "ease_out" },
      { from: -2, to: 3, curve: "ease_out" },
    ]);
  });

  it("tracks a captured endpoint through owner-window events without jumping or accepting another pointer", () => {
    const notes = renderControls([{ ...note(60), expression: { bend: { from: -2, to: 7, curve: "ease_out" } } }]);
    const svg = document.querySelector("svg")!;
    const end = screen.getByRole("slider", { name: "Motion end" }) as unknown as SVGCircleElement;
    Object.assign(svg, { getBoundingClientRect: () => ({ top: 0, height: 96 }) });
    const setCapture = vi.fn();
    const releaseCapture = vi.fn();
    Object.assign(svg, { setPointerCapture: setCapture, hasPointerCapture: () => true, releasePointerCapture: releaseCapture });

    // Default pitch end is +7, laid out at y = 48 - 7 / 24 * 34.
    end.dispatchEvent(pointer("pointerdown", 412, 38.0833333333));
    expect(setCapture).toHaveBeenCalledWith(7);
    // Re-rendering replaces the circle after the change, but the stable SVG
    // owns geometry and the document window continues the gesture.
    window.dispatchEvent(pointer("pointermove", 412, 0, 99));
    expect(notes()[0]?.expression?.bend?.to).toBeCloseTo(7, 6);
    window.dispatchEvent(pointer("pointermove", 412, 38.0833333333));
    expect(notes()[0]?.expression?.bend?.to).toBeCloseTo(7, 6);

    window.dispatchEvent(pointer("pointermove", 412, 36.6666666667));
    expect(notes()[0]?.expression?.bend?.to).toBeCloseTo(8, 6);
    window.dispatchEvent(pointer("pointerup", 412, 36.6666666667));
    expect(releaseCapture).toHaveBeenCalledWith(7);
    window.dispatchEvent(pointer("pointermove", 412, 33.8333333333));
    expect(notes()[0]?.expression?.bend?.to).toBeCloseTo(8, 6);
  });
});
