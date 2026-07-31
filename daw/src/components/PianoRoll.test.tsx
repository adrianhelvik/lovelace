// @vitest-environment jsdom
import { createSignal } from "solid-js";
import { render } from "@solidjs/testing-library";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { Clip } from "../types";
import PianoRoll from "./PianoRoll";

vi.mock("../preview", () => ({
  createNotePreview: () => ({
    setTrack: vi.fn(),
    setSounding: vi.fn(),
    setBend: vi.fn(),
    stopAll: vi.fn(),
    dispose: vi.fn(),
  }),
}));

function pointerEvent(
  type: "pointerdown" | "pointermove" | "pointerup",
  init: { clientX: number; clientY: number; pointerId?: number; button?: number },
) {
  const event = new MouseEvent(type, {
    bubbles: true,
    cancelable: true,
    button: init.button ?? 0,
    clientX: init.clientX,
    clientY: init.clientY,
  });
  Object.defineProperty(event, "pointerId", { value: init.pointerId ?? 7 });
  return event;
}

function renderRoll(initial: Clip) {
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
    />
  ));
  return { ...rendered, clip };
}

describe("PianoRoll pointer gestures", () => {
  beforeEach(() => {
    vi.stubGlobal("requestAnimationFrame", (callback: FrameRequestCallback) => {
      callback(0);
      return 1;
    });
  });

  afterEach(() => vi.unstubAllGlobals());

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
});
