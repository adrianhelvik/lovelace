// @vitest-environment jsdom
import { createSignal } from "solid-js";
import { cleanup, fireEvent, render, screen } from "@solidjs/testing-library";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { Note } from "../types";
import NoteExpressionSurface from "./NoteExpressionSurface";

afterEach(cleanup);

function makeNote(pitch = 60): Note {
  return {
    pitch, start_beats: 0, length_beats: 2, velocity: 0.8,
    attributes: { pan: -0.2 },
    expression: {
      bend: {
        from: 0, to: 7, curve: "ease_in_out",
        points: [{ position: 0, value: 0 }, { position: 0.5, value: 4 }, { position: 1, value: 7 }],
      },
      tremolo: { rate: { kind: "beats", value: 0.5 }, depth: { from: 0, to: 0.5, curve: "linear" } },
    },
  };
}

function pointer(type: "pointerdown" | "pointermove" | "pointerup", x: number, y: number, pointerId = 7) {
  const event = new MouseEvent(type, { bubbles: true, cancelable: true, clientX: x, clientY: y });
  Object.defineProperty(event, "pointerId", { value: pointerId });
  Object.defineProperty(event, "button", { value: 0 });
  return event;
}

function renderSurface(initial = [makeNote()], initialKind: "bend" | "vibrato" | "tremolo" | "velocity" = "bend") {
  const [notes, setNotes] = createSignal(initial);
  const onBeginEdit = vi.fn();
  const onClose = vi.fn();
  render(() => <NoteExpressionSurface note={notes()[0]!} notes={notes()} bpm={120} color="#5b9dff" initialKind={initialKind}
    onBeginEdit={onBeginEdit} onClose={onClose} onTransform={(edit) => setNotes((current) => current.map(edit))} />);
  const svg = screen.getByLabelText(`${initialKind === "bend" ? "Pitch" : initialKind[0]!.toUpperCase() + initialKind.slice(1)} expression canvas`) as unknown as SVGSVGElement;
  Object.assign(svg, {
    getBoundingClientRect: () => ({ left: 0, top: 0, width: 400, height: 84 }),
    setPointerCapture: vi.fn(), hasPointerCapture: () => true, releasePointerCapture: vi.fn(),
  });
  return { notes, onBeginEdit, onClose, svg };
}

describe("NoteExpressionSurface", () => {
  it("reveals an existing arbitrary curve inside the note without mutating", () => {
    const source = makeNote();
    const onTransform = vi.fn();
    render(() => <NoteExpressionSurface note={source} notes={[source]} bpm={120} color="#5b9dff"
      onBeginEdit={() => {}} onClose={() => {}} onTransform={onTransform} />);

    const surface = screen.getByLabelText("Note expression");
    expect(surface.className).toContain("h-[154px]");
    expect(surface.className).not.toContain("border");
    expect(surface.style.pointerEvents).toBe("auto");
    expect(screen.getAllByRole("slider", { name: /Pitch point/ })).toHaveLength(3);
    expect(onTransform).not.toHaveBeenCalled();
  });

  it("draws from a neutral baseline and maps the new point across selected notes", async () => {
    const a = { ...makeNote(60), expression: { tremolo: makeNote().expression!.tremolo } };
    const b = { ...makeNote(64), expression: { tremolo: makeNote().expression!.tremolo }, velocity: 0.6 };
    const { notes, onBeginEdit, svg } = renderSurface([a, b]);

    await fireEvent.click(svg, { clientX: 200, clientY: 25 });

    for (const note of notes()) {
      expect(note.expression?.bend?.points).toEqual([
        { position: 0, value: 0 }, { position: 0.5, value: 12 }, { position: 1, value: 0 },
      ]);
      expect(note.expression?.tremolo).toEqual(makeNote().expression!.tremolo);
    }
    expect(notes()[1]!.velocity).toBe(0.6);
    expect(onBeginEdit).toHaveBeenCalledOnce();
  });

  it("tracks a point through owner-window capture and ignores other pointers", () => {
    const { notes, onBeginEdit, svg } = renderSurface();
    const middle = screen.getByRole("slider", { name: "Pitch point 2" });

    middle.dispatchEvent(pointer("pointerdown", 200, 36.3333333333));
    window.dispatchEvent(pointer("pointermove", 50, 70, 99));
    expect(notes()[0]!.expression!.bend!.points![1]).toEqual({ position: 0.5, value: 4 });

    window.dispatchEvent(pointer("pointermove", 200, 36.3333333333));
    expect(notes()[0]!.expression!.bend!.points![1]).toEqual({ position: 0.5, value: 4 });
    window.dispatchEvent(pointer("pointermove", 500, 19.3333333333));
    expect(notes()[0]!.expression!.bend!.points![1]!.position).toBeCloseTo(0.995);
    window.dispatchEvent(pointer("pointermove", 296, 19.3333333333));
    expect(notes()[0]!.expression!.bend!.points![1]!.position).toBeCloseTo(0.75);
    expect(notes()[0]!.expression!.bend!.points![1]!.value).toBeCloseTo(16);
    window.dispatchEvent(pointer("pointerup", 296, 19.3333333333));
    window.dispatchEvent(pointer("pointermove", 100, 60));
    expect(notes()[0]!.expression!.bend!.points![1]!.position).toBeCloseTo(0.75);
    expect(onBeginEdit).toHaveBeenCalledOnce();
    expect((svg.setPointerCapture as unknown as ReturnType<typeof vi.fn>)).toHaveBeenCalledWith(7);
  });

  it("pins envelope endpoints while dragging", () => {
    const { notes } = renderSurface();
    screen.getByRole("slider", { name: "Pitch point 1" }).dispatchEvent(pointer("pointerdown", 8, 42));
    window.dispatchEvent(pointer("pointermove", 160, 20));
    window.dispatchEvent(pointer("pointerup", 160, 20));
    expect(notes()[0]!.expression!.bend!.points![0]!.position).toBe(0);
  });

  it("deletes a focused breakpoint while preserving other expressions", async () => {
    const { notes } = renderSurface();
    await fireEvent.keyDown(screen.getByRole("slider", { name: "Pitch point 2" }), { key: "Delete" });

    expect(notes()[0]!.expression?.bend?.points).toEqual([
      { position: 0, value: 0 }, { position: 1, value: 7 },
    ]);
    expect(notes()[0]!.expression?.tremolo).toEqual(makeNote().expression!.tremolo);
  });

  it("shapes periodic depth, edits rate, and clears only the active expression", async () => {
    const { notes } = renderSurface([makeNote()], "vibrato");
    await fireEvent.click(screen.getByRole("button", { name: "Swell" }));
    await fireEvent.click(screen.getByRole("button", { name: "Free rate" }));
    await fireEvent.change(screen.getByLabelText("Rate Hz"), { target: { value: "7.5" } });

    expect(notes()[0]!.expression?.vibrato).toEqual({
      rate: { kind: "hz", value: 7.5 },
      depth: {
        from: 0, to: 0, curve: "linear",
        points: [{ position: 0, value: 0 }, { position: 0.5, value: 30 }, { position: 1, value: 0 }],
      },
    });
    await fireEvent.click(screen.getByRole("button", { name: "Clear vibrato" }));
    expect(notes()[0]!.expression?.vibrato).toBeUndefined();
    expect(notes()[0]!.expression?.bend).toBeDefined();
  });

  it("uses direct curve and synced-rate controls without native selects", async () => {
    const { notes } = renderSurface([makeNote()], "vibrato");
    expect(document.querySelector("select")).toBeNull();
    await fireEvent.click(screen.getByRole("button", { name: "Curve Ease out" }));
    await fireEvent.click(screen.getByRole("button", { name: "Rate 1/16" }));
    expect(notes()[0]!.expression?.vibrato?.depth.curve).toBe("ease_out");
    expect(notes()[0]!.expression?.vibrato?.rate).toEqual({ kind: "beats", value: 0.25 });
  });

  it("edits tremolo depth without changing pitch and displays volume pulses", async () => {
    const source = makeNote();
    const { notes } = renderSurface([source]);
    await fireEvent.click(screen.getByRole("tab", { name: "Tremolo" }));
    const before = document.querySelector("[data-tremolo-volume]")!.getAttribute("d");
    await fireEvent.keyDown(screen.getByRole("slider", { name: "Tremolo point 2" }), { key: "ArrowUp" });
    expect(notes()[0]?.expression?.tremolo?.depth.to).toBeCloseTo(.51);
    expect(notes()[0]!.expression?.bend).toEqual(source.expression!.bend);
    expect(notes()[0]!.pitch).toBe(source.pitch);
    await fireEvent.click(screen.getByRole("button", { name: "Rate 1/16" }));
    expect(document.querySelector("[data-tremolo-volume]")!.getAttribute("d")).not.toBe(before);
  });

  it("scales expression amount without losing breakpoints when dragged through zero", () => {
    const source = makeNote();
    const { notes } = renderSurface([source], "bend");
    const amount = screen.getByRole("button", { name: "Pitch range" });
    amount.dispatchEvent(pointer("pointerdown", 0, 100));
    window.dispatchEvent(pointer("pointermove", 0, 200));
    expect(notes()[0]!.expression?.bend?.to).toBe(0);
    window.dispatchEvent(pointer("pointermove", 0, 60));
    expect(notes()[0]?.expression?.bend?.points).toEqual([
      { position: 0, value: 0 }, { position: .5, value: 8 }, { position: 1, value: 14 },
    ]);
    window.dispatchEvent(pointer("pointerup", 0, 60));
    expect(notes()[0]!.expression?.tremolo).toEqual(source.expression!.tremolo);
  });

  it("restores mixed selected velocities when an amount gesture is cancelled", () => {
    const originals = [{ ...makeNote(), velocity: .8 }, { ...makeNote(64), velocity: .3 }];
    const { notes } = renderSurface(originals, "velocity");
    screen.getByRole("button", { name: "Velocity amount" }).dispatchEvent(pointer("pointerdown", 0, 100));
    window.dispatchEvent(pointer("pointermove", 0, 90));
    fireEvent.keyDown(window, { key: "Escape" });
    expect(notes()).toEqual(originals);
  });

  it("makes motion constant without silently increasing its depth", async () => {
    const source = { ...makeNote(), expression: { vibrato: { rate: { kind: "hz" as const, value: 5 }, depth: { from: 0, to: 8, curve: "linear" as const } } } };
    const { notes } = renderSurface([source], "vibrato");
    await fireEvent.click(screen.getByRole("button", { name: "Constant" }));
    expect(notes()[0]?.expression?.vibrato?.depth.from).toBe(8);
    expect(notes()[0]?.expression?.vibrato?.depth.to).toBe(8);
    await fireEvent.click(screen.getByRole("button", { name: "Swell" }));
    expect(notes()[0]?.expression?.vibrato?.depth.points?.[1]?.value).toBe(8);
  });

  it("preserves the audible rate when switching between beat and Hz units", async () => {
    const source = { ...makeNote(), expression: { vibrato: { rate: { kind: "beats" as const, value: .5 }, depth: { from: 8, to: 8, curve: "linear" as const } } } };
    const { notes } = renderSurface([source], "vibrato");
    await fireEvent.click(screen.getByRole("button", { name: "Free rate" }));
    expect(notes()[0]?.expression?.vibrato?.rate).toEqual({ kind: "hz", value: 4 });
    await fireEvent.click(screen.getByRole("button", { name: "Sync rate" }));
    expect(notes()[0]?.expression?.vibrato?.rate).toEqual({ kind: "beats", value: .5 });
    expect(notes()[0]!.expression?.vibrato?.depth).toEqual(source.expression.vibrato.depth);
  });

  it("edits velocity with a horizontal captured handle", () => {
    const { notes, svg } = renderSurface([makeNote(), makeNote(64)], "velocity");
    screen.getByRole("slider", { name: "Velocity" }).dispatchEvent(pointer("pointerdown", 315.2, 42));
    window.dispatchEvent(pointer("pointermove", 296, 42));
    window.dispatchEvent(pointer("pointerup", 296, 42));

    expect(notes()[0]!.velocity).toBeCloseTo(0.75);
    expect(notes()[1]!.velocity).toBeCloseTo(0.75);
    expect(notes().every((note) => note.expression?.bend?.points?.length === 3)).toBe(true);
    expect(svg).not.toBeNull();
  });

  it("reacts to a new semantic zoom target", async () => {
    const note = makeNote();
    const [initialKind, setInitialKind] = createSignal<"bend" | "vibrato">("bend");
    render(() => <NoteExpressionSurface note={note} notes={[note]} bpm={120} color="#5b9dff" initialKind={initialKind()}
      onBeginEdit={() => {}} onClose={() => {}} onTransform={() => {}} />);
    expect(screen.getByRole("tab", { name: "Pitch" }).getAttribute("aria-selected")).toBe("true");
    setInitialKind("vibrato");
    await Promise.resolve();
    expect(screen.getByRole("tab", { name: "Vibrato" }).getAttribute("aria-selected")).toBe("true");
  });
});
