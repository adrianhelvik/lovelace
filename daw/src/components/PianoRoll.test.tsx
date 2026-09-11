// @vitest-environment jsdom
import { createSignal } from "solid-js";
import { cleanup, fireEvent, render, screen, within } from "@solidjs/testing-library";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { Clip } from "../types";
import PianoRoll from "./PianoRoll";

vi.mock("../preview", () => ({
  createTrackPreview: () => ({
    setTrack: vi.fn(),
    setSounding: vi.fn(),
    setBend: vi.fn(),
    stopAll: vi.fn(),
    dispose: vi.fn(),
  }),
}));

function pointerEvent(
  type: "pointerdown" | "pointermove" | "pointerup",
  init: { clientX: number; clientY: number; pointerId?: number; button?: number; shiftKey?: boolean; altKey?: boolean },
) {
  const event = new MouseEvent(type, {
    bubbles: true,
    cancelable: true,
    button: init.button ?? 0,
    clientX: init.clientX,
    clientY: init.clientY,
    shiftKey: init.shiftKey,
    altKey: init.altKey,
  });
  Object.defineProperty(event, "pointerId", { value: init.pointerId ?? 7 });
  return event;
}

function gestureDrop(gesture: "vibrato" | "tremolo" | "rise" | "fall") {
  const event = new Event("drop", { bubbles: true, cancelable: true });
  Object.defineProperty(event, "dataTransfer", {
    value: {
      types: ["application/x-lovelace-note-gesture"],
      getData: (type: string) => type === "application/x-lovelace-note-gesture" ? gesture : "",
      dropEffect: "none",
    },
  });
  return event;
}

function renderRoll(initial: Clip, options: {
  onDropInstrument?: (expression: string) => void;
  onOpenMotion?: () => void;
} = {}) {
  const [clip, setClip] = createSignal(initial);
  const rendered = render(() => (
    <PianoRoll
      clip={clip()}
      beatsPerBar={4}
      pixelsPerBeat={100}
      trackColor="#d99a5e"
      ghostNotes={[]}
      gridSubdivisions={4}
      scaleRootPc={0}
      scaleName="Chromatic"
      chordName="—"
      playheadBeats={0}
      isPlaying={false}
      onChangeGrid={() => {}}
      onChangeScale={() => {}}
      onChangeChord={() => {}}
      onChange={(next) =>
        setClip((prev) => (typeof next === "function" ? next(prev) : next))
      }
      onSeekBeat={() => {}}
      onClose={() => {}}
      onDropInstrument={options.onDropInstrument}
      onOpenMotion={options.onOpenMotion}
    />
  ));
  return { ...rendered, clip };
}

function assetDrop(mime: string, value: string) {
  const event = new Event("drop", { bubbles: true, cancelable: true });
  Object.defineProperty(event, "dataTransfer", {
    value: {
      types: [mime],
      getData: (type: string) => type === mime ? value : "",
      dropEffect: "none",
    },
  });
  return event;
}

describe("PianoRoll pointer gestures", () => {
  beforeEach(() => {
    vi.stubGlobal("requestAnimationFrame", (callback: FrameRequestCallback) => {
      callback(0);
      return 1;
    });
  });

  afterEach(() => {
    cleanup();
    vi.unstubAllGlobals();
    Reflect.deleteProperty(document, "elementFromPoint");
  });

  it("resizes all selected notes from their original lengths and leaves other notes alone", () => {
    const { container, clip } = renderRoll({
      id: 1,
      start_bars: 0,
      length_bars: 2,
      notes: [
        { pitch: 60, start_beats: 1, length_beats: 1, velocity: 0.8 },
        { pitch: 62, start_beats: 2, length_beats: 2, velocity: 0.7 },
        { pitch: 64, start_beats: 3, length_beats: 1, velocity: 0.6 },
      ],
    });
    for (const pitch of ["C4", "D4"]) {
      container.querySelector<HTMLElement>(`div[title^="${pitch} · vel"]`)!
        .dispatchEvent(pointerEvent("pointerdown", { clientX: 200, clientY: 200, shiftKey: true }));
    }
    const handle = container.querySelector<HTMLElement>('div[title^="D4 · vel"] .cursor-ew-resize');
    expect(handle).not.toBeNull();
    handle!.dispatchEvent(pointerEvent("pointerdown", { clientX: 400, clientY: 200 }));

    window.dispatchEvent(pointerEvent("pointermove", { clientX: 450, clientY: 200 }));
    expect(clip().notes.map((n) => n.length_beats)).toEqual([1.5, 2.5, 1]);
    window.dispatchEvent(pointerEvent("pointermove", { clientX: 500, clientY: 200 }));
    expect(clip().notes.map((n) => n.length_beats)).toEqual([2, 3, 1]);

    window.dispatchEvent(pointerEvent("pointermove", { clientX: 250, clientY: 200 }));
    expect(clip().notes.map((n) => n.length_beats)).toEqual([0.25, 0.5, 1]);
    window.dispatchEvent(pointerEvent("pointermove", { clientX: 400, clientY: 200 }));
    expect(clip().notes).toEqual([
      { pitch: 60, start_beats: 1, length_beats: 1, velocity: 0.8 },
      { pitch: 62, start_beats: 2, length_beats: 2, velocity: 0.7 },
      { pitch: 64, start_beats: 3, length_beats: 1, velocity: 0.6 },
    ]);
    window.dispatchEvent(pointerEvent("pointerup", { clientX: 400, clientY: 200 }));
  });

  it("applies shaped note motion only to selected notes and keeps that selection while editing", async () => {
    const { container, clip } = renderRoll({
      id: 1,
      start_bars: 0,
      length_bars: 2,
      notes: [
        { pitch: 60, start_beats: 1, length_beats: 1, velocity: 0.8 },
        { pitch: 62, start_beats: 2, length_beats: 2, velocity: 0.7 },
        { pitch: 64, start_beats: 3, length_beats: 1, velocity: 0.6 },
      ],
    });
    for (const pitch of ["C4", "D4"]) {
      container.querySelector<HTMLElement>(`div[title^="${pitch} · vel"]`)!
        .dispatchEvent(pointerEvent("pointerdown", { clientX: 200, clientY: 200, shiftKey: true }));
    }

    await fireEvent.click(screen.getByRole("button", { name: "Open motion controls" }));
    const panel = screen.getByRole("dialog", { name: "Note motion" });
    expect(panel).toBeTruthy();
    expect(within(panel).getByText("2 notes")).toBeTruthy();
    await fireEvent.click(within(panel).getByRole("tab", { name: "Vibrato" }));
    await fireEvent.click(within(panel).getByRole("button", { name: "Enable" }));
    await fireEvent.input(within(panel).getByLabelText("Motion from"), { target: { value: "52" } });

    expect(clip().notes.slice(0, 2).map((note) => note.expression?.vibrato?.depth.from)).toEqual([52, 52]);
    expect(clip().notes[2]).toEqual({ pitch: 64, start_beats: 3, length_beats: 1, velocity: 0.6 });
    expect(within(panel).getByText("2 notes")).toBeTruthy();
  });

  it("applies a dock gesture to the selected group only when dropped on that group", () => {
    const { container, clip } = renderRoll({
      id: 1,
      start_bars: 0,
      length_bars: 2,
      notes: [
        { pitch: 60, start_beats: 1, length_beats: 1, velocity: 0.8 },
        { pitch: 62, start_beats: 2, length_beats: 1, velocity: 0.7 },
        { pitch: 64, start_beats: 3, length_beats: 1, velocity: 0.6 },
      ],
    });
    for (const pitch of ["C4", "D4"]) {
      container.querySelector<HTMLElement>(`div[title^="${pitch} · vel"]`)!
        .dispatchEvent(pointerEvent("pointerdown", { clientX: 200, clientY: 200, shiftKey: true }));
    }

    container.querySelector<HTMLElement>('div[title^="C4 · vel"]')!.dispatchEvent(gestureDrop("rise"));
    expect(clip().notes.slice(0, 2).map((note) => note.expression?.bend?.to)).toEqual([7, 7]);
    expect(clip().notes[2]?.expression).toBeUndefined();

    container.querySelector<HTMLElement>('div[title^="E4 · vel"]')!.dispatchEvent(gestureDrop("fall"));
    expect(clip().notes.slice(0, 2).map((note) => note.expression?.bend?.to)).toEqual([7, 7]);
    expect(clip().notes[2]?.expression?.bend?.to).toBe(-7);
  });

  it("uses pointer dragging from the dock when native HTML drag events are unavailable", () => {
    const { container, clip } = renderRoll({
      id: 1, start_bars: 0, length_bars: 1,
      notes: [{ pitch: 60, start_beats: 0, length_beats: 1, velocity: 0.8 }],
    });
    const note = container.querySelector<HTMLElement>('div[title^="C4 · vel"]')!;
    Object.defineProperty(document, "elementFromPoint", {
      configurable: true,
      value: () => note,
    });
    const vibrato = screen.getByRole("button", { name: "Apply vibrato" });

    vibrato.dispatchEvent(pointerEvent("pointerdown", { clientX: 10, clientY: 10 }));
    vibrato.dispatchEvent(pointerEvent("pointermove", { clientX: 24, clientY: 24 }));
    expect(note.style.outline).toContain("var(--color-accent-bright)");
    vibrato.dispatchEvent(pointerEvent("pointerup", { clientX: 24, clientY: 24 }));

    expect(clip().notes[0]?.expression?.vibrato?.depth.to).toBe(30);
  });

  it("uses the dock click for the selected notes and keeps unrelated notes untouched", async () => {
    const { container, clip } = renderRoll({
      id: 1, start_bars: 0, length_bars: 2,
      notes: [
        { pitch: 60, start_beats: 1, length_beats: 1, velocity: 0.8 },
        { pitch: 62, start_beats: 2, length_beats: 1, velocity: 0.7 },
        { pitch: 64, start_beats: 3, length_beats: 1, velocity: 0.6 },
      ],
    });
    for (const pitch of ["C4", "D4"]) {
      container.querySelector<HTMLElement>(`div[title^="${pitch} · vel"]`)!
        .dispatchEvent(pointerEvent("pointerdown", { clientX: 200, clientY: 200, shiftKey: true }));
    }
    await fireEvent.click(screen.getByRole("button", { name: "Apply vibrato" }));
    expect(clip().notes.slice(0, 2).map((note) => note.expression?.vibrato?.depth.to)).toEqual([30, 30]);
    expect(clip().notes[2]?.expression).toBeUndefined();
  });

  it("uses the whole phrase for a dock click when no note is selected", async () => {
    const { clip } = renderRoll({
      id: 1, start_bars: 0, length_bars: 1,
      notes: [
        { pitch: 60, start_beats: 0, length_beats: 1, velocity: 0.8 },
        { pitch: 64, start_beats: 1, length_beats: 1, velocity: 0.7 },
      ],
    });
    await fireEvent.click(screen.getByRole("button", { name: "Apply tremolo" }));
    expect(clip().notes.map((note) => note.expression?.tremolo?.depth.to)).toEqual([0.65, 0.65]);
  });

  it("accepts a browser instrument drop anywhere on the focused roll", () => {
    const onDropInstrument = vi.fn();
    renderRoll(
      { id: 1, start_bars: 0, length_bars: 1, notes: [] },
      { onDropInstrument },
    );
    screen.getByRole("dialog", { name: "Piano roll" }).dispatchEvent(
      assetDrop("application/x-lovelace-instrument", 'saw(0.4)'),
    );
    expect(onDropInstrument).toHaveBeenCalledWith('saw(0.4)');
  });

  it("opens timeline motion directly from the gesture dock", async () => {
    const onOpenMotion = vi.fn();
    renderRoll({ id: 1, start_bars: 0, length_bars: 1, notes: [] }, { onOpenMotion });
    await fireEvent.click(screen.getByRole("button", { name: "Timeline motion" }));
    expect(onOpenMotion).toHaveBeenCalledTimes(1);
  });

  it("keeps moving a note through window events and ends on window release", () => {
    const initial: Clip = {
      id: 1,
      start_bars: 0,
      length_bars: 2,
      notes: [{ pitch: 60, start_beats: 1, length_beats: 1, velocity: 0.8 }],
    };
    const { container, clip } = renderRoll(initial);

    const noteBefore = container.querySelector<HTMLElement>('div[title^="C4 · vel"]');
    expect(noteBefore).not.toBeNull();
    noteBefore!.dispatchEvent(pointerEvent("pointerdown", { clientX: 200, clientY: 200 }));

    // The cursor is now left of the roll. The note update replaces its DOM
    // node, but the gesture continues because window owns active tracking.
    window.dispatchEvent(pointerEvent("pointermove", { clientX: -50, clientY: 200 }));
    expect(clip().notes[0]?.start_beats).toBe(0);
    expect(container.querySelector('div[title^="C4 · vel"]')).not.toBe(noteBefore);

    window.dispatchEvent(pointerEvent("pointermove", { clientX: 150, clientY: 200 }));
    expect(clip().notes[0]?.start_beats).toBe(0.5);

    window.dispatchEvent(pointerEvent("pointerup", { clientX: 150, clientY: 200 }));
    window.dispatchEvent(pointerEvent("pointermove", { clientX: 300, clientY: 200 }));
    expect(clip().notes[0]?.start_beats).toBe(0.5);
  });

  it("moves the note created by an empty-grid drag instead of painting more notes", () => {
    const { container, clip } = renderRoll({
      id: 1,
      start_bars: 0,
      length_bars: 2,
      notes: [],
    });
    const grid = container.querySelector<HTMLElement>("[data-grid]");
    expect(grid).not.toBeNull();

    grid!.dispatchEvent(pointerEvent("pointerdown", { clientX: 100, clientY: 180 }));
    expect(clip().notes).toHaveLength(1);
    expect(clip().notes[0]?.start_beats).toBe(1);

    window.dispatchEvent(pointerEvent("pointermove", { clientX: 200, clientY: 180 }));
    expect(clip().notes).toHaveLength(1);
    expect(clip().notes[0]?.start_beats).toBe(2);

    window.dispatchEvent(pointerEvent("pointerup", { clientX: 200, clientY: 180 }));
  });

  it("opens note expressions on double-click without deleting the note", async () => {
    const { container, clip } = renderRoll({
      id: 1,
      start_bars: 0,
      length_bars: 2,
      notes: [{ pitch: 60, start_beats: 1, length_beats: 2, velocity: 0.8 }],
    });
    const note = container.querySelector<HTMLElement>('div[title^="C4 · vel"]');
    expect(note).not.toBeNull();

    await fireEvent.dblClick(note!, { clientX: 220, clientY: 180 });

    expect(clip().notes).toHaveLength(1);
    expect(screen.getByRole("dialog", { name: "Edit C4 note expression" })).toBeTruthy();

    await fireEvent.click(screen.getByRole("button", { name: /bend/i }));
    expect(clip().notes[0]?.expression?.bend?.from).toBe(0);
    expect(clip().notes[0]?.expression?.bend?.to).toBe(7);
  });
});
