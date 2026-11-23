// @vitest-environment jsdom
import { cleanup, render } from "@solidjs/testing-library";
import { afterEach, describe, expect, it, vi } from "vitest";

import type { Track } from "../types";
import TrackLane from "./TrackLane";

afterEach(cleanup);

function transferDrop(type: string, value: string) {
  const event = new Event("drop", { bubbles: true, cancelable: true });
  Object.defineProperty(event, "dataTransfer", {
    value: {
      types: [type],
      dropEffect: "none",
      getData: (requested: string) => requested === type ? value : "",
    },
  });
  return event;
}

function instrumentDrop(expression: string, name?: string) {
  const event = new Event("drop", { bubbles: true, cancelable: true });
  Object.defineProperty(event, "dataTransfer", {
    value: {
      types: ["application/x-lovelace-instrument", ...(name == null ? [] : ["application/x-lovelace-instrument-name"])],
      dropEffect: "none",
      getData: (type: string) => type === "application/x-lovelace-instrument" ? expression
        : type === "application/x-lovelace-instrument-name" && name != null ? name : "",
    },
  });
  return event;
}

function renderLane(track: Partial<Track> = {}, options: {
  selectedPhraseId?: number | null;
  selectedPhraseLengthBeats?: number;
  onMakeClipUnique?: (clipId: number) => void;
  onDropInstrumentAt?: (instrument: { expression: string; name?: string }, trackId: number, startBars: number) => void;
  onDropInstrumentOnClip?: (instrument: { expression: string; name?: string }, clipId: number) => void;
} = {}) {
  const calls = {
    instrument: vi.fn(), effect: vi.fn(), chain: vi.fn(), pattern: vi.fn(), create: vi.fn(),
  };
  const model: Track = {
    id: 7,
    name: "Lead",
    instrument: "sine(0.4)",
    clips: [],
    ...track,
  };
  const rendered = render(() => (
    <TrackLane
      track={model}
      trackColor="#c89b56"
      height={88}
      totalBars={8}
      beatsPerBar={4}
      pixelsPerBeat={32}
      selectedClipIds={new Set()}
      selectedPhraseId={options.selectedPhraseId}
      selectedPhraseLengthBeats={options.selectedPhraseLengthBeats}
      clipSnapBars={0.25}
      clipDragDeltaBars={null}
      clipDragOffsetYPx={null}
      onSelectClip={vi.fn()}
      onOpenClip={vi.fn()}
      onDropInstrument={calls.instrument}
      onDropInstrumentAt={options.onDropInstrumentAt}
      onDropInstrumentOnClip={options.onDropInstrumentOnClip}
      onDropEffect={calls.effect}
      onDropEffectChain={calls.chain}
      onMakeClipUnique={options.onMakeClipUnique}
      onToggleClipMute={vi.fn()}
      onToggleClipLoop={vi.fn()}
      onClipContextMenu={vi.fn()}
      onLaneContextMenu={vi.fn()}
      onCreateClipAt={calls.create}
      onClipMoveStart={vi.fn()}
      onClipMoveMove={vi.fn()}
      onClipMoveEnd={vi.fn()}
      onResizeClip={vi.fn()}
      onResizeClipLeft={vi.fn()}
      onChangeAutomation={vi.fn()}
      onSetAutomationView={vi.fn()}
      onDropPattern={calls.pattern}
      playheadBars={null}
    />
  ));
  return { ...rendered, calls };
}

describe("TrackLane asset drops and empty-space affordance", () => {
  it("dispatches instrument, effect, and chain drops to the lane without creating clips", () => {
    const { container, calls } = renderLane();
    const lane = container.querySelector<HTMLElement>("[data-track-lane]")!;

    lane.dispatchEvent(transferDrop("application/x-lovelace-instrument", "saw(0.4)"));
    lane.dispatchEvent(transferDrop("application/x-lovelace-effect", "reverb"));
    lane.dispatchEvent(transferDrop("application/x-lovelace-effect-chain", '[{"kind":"lpf"}]'));

    expect(calls.instrument).toHaveBeenCalledWith("saw(0.4)");
    expect(calls.effect).toHaveBeenCalledWith("reverb");
    expect(calls.chain).toHaveBeenCalledWith('[{"kind":"lpf"}]');
    expect(calls.create).not.toHaveBeenCalled();
  });

  it("places a preset dropped on empty space at the snapped position, with the preset's name", () => {
    const place = vi.fn();
    const { container, calls } = renderLane({}, { onDropInstrumentAt: place });
    const lane = container.querySelector<HTMLElement>("[data-track-lane]")!;
    vi.spyOn(lane, "getBoundingClientRect").mockReturnValue({ left: 100, top: 0, right: 1124, bottom: 88, width: 1024, height: 88, x: 100, y: 0, toJSON: () => ({}) });
    const event = instrumentDrop("saw(@pitch)", "Saw Lead");
    Object.defineProperty(event, "clientX", { value: 294 });
    lane.dispatchEvent(event);
    expect(place).toHaveBeenCalledWith({ expression: "saw(@pitch)", name: "Saw Lead" }, 7, 1.5);
    expect(calls.instrument).not.toHaveBeenCalled();
  });

  it("routes an instrument dropped on a clip to the clip and not the lane", () => {
    const assign = vi.fn(), place = vi.fn();
    const { container, calls } = renderLane({ clips: [{ id: 9, start_bars: 0, length_bars: 2, notes: [] }] }, {
      onDropInstrumentAt: place,
      onDropInstrumentOnClip: assign,
    });
    container.querySelector<HTMLElement>("[data-clip-id='9']")!.dispatchEvent(instrumentDrop("sine(@pitch)", "Sub"));
    expect(assign).toHaveBeenCalledWith({ expression: "sine(@pitch)", name: "Sub" }, 9);
    expect(place).not.toHaveBeenCalled();
    expect(calls.instrument).not.toHaveBeenCalled();
  });

  it("rejects instrument drops on locked tracks", () => {
    const assign = vi.fn(), place = vi.fn();
    const { container, calls } = renderLane({ locked: true, clips: [{ id: 9, start_bars: 0, length_bars: 2, notes: [] }] }, {
      onDropInstrumentAt: place,
      onDropInstrumentOnClip: assign,
    });
    container.querySelector<HTMLElement>("[data-clip-id='9']")!.dispatchEvent(instrumentDrop("sine(@pitch)"));
    container.querySelector<HTMLElement>("[data-track-lane]")!.dispatchEvent(instrumentDrop("saw(@pitch)"));
    expect(assign).not.toHaveBeenCalled();
    expect(place).not.toHaveBeenCalled();
    expect(calls.instrument).not.toHaveBeenCalled();
  });

  it("leaves pattern drops to the clip instead of intercepting them at the lane", () => {
    const { container, calls } = renderLane({
      clips: [{ id: 9, start_bars: 0, length_bars: 2, notes: [] }],
    });
    const clip = container.querySelector<HTMLElement>("[data-clip-id='9']")!;

    clip.dispatchEvent(transferDrop("application/x-lovelace-pattern", '{"name":"motif"}'));

    expect(calls.pattern).toHaveBeenCalledWith(9, '{"name":"motif"}');
    expect(calls.instrument).not.toHaveBeenCalled();
    expect(calls.effect).not.toHaveBeenCalled();
    expect(calls.chain).not.toHaveBeenCalled();
  });

  it("shows the create affordance only over writable empty lane space", () => {
    const { container } = renderLane({
      clips: [{ id: 9, start_bars: 0, length_bars: 2, notes: [] }],
    });
    const lane = container.querySelector<HTMLElement>("[data-track-lane]")!;
    const affordance = () => lane.querySelector('[aria-hidden="true"].border-dashed');

    lane.dispatchEvent(new MouseEvent("pointermove", { bubbles: true, clientX: 140 }));
    expect(affordance()).toBeNull();

    lane.querySelector<HTMLElement>("[data-clip-id='9']")!.dispatchEvent(
      new MouseEvent("pointermove", { bubbles: true, clientX: 140 }),
    );
    expect(affordance()).toBeNull();

    cleanup();
    const automated = renderLane({ automation_view: "volume" });
    const automationLane = automated.container.querySelector<HTMLElement>("[data-track-lane]")!;
    automationLane.dispatchEvent(new MouseEvent("pointermove", { bubbles: true, clientX: 140 }));
    expect(automationLane.querySelector('[aria-hidden="true"].border-dashed')).toBeNull();

    cleanup();
    const locked = renderLane({ locked: true });
    const lockedLane = locked.container.querySelector<HTMLElement>("[data-track-lane]")!;
    lockedLane.dispatchEvent(new MouseEvent("pointermove", { bubbles: true, clientX: 140 }));
    expect(lockedLane.querySelector('[aria-hidden="true"].border-dashed')).toBeNull();
  });

  it("does not stamp the selected phrase on hover or click", () => {
    const { container, calls } = renderLane({}, { selectedPhraseId: 21, selectedPhraseLengthBeats: 8 });
    const lane = container.querySelector<HTMLElement>("[data-track-lane]")!;
    vi.spyOn(lane, "getBoundingClientRect").mockReturnValue({ left: 100, top: 0, right: 1124, bottom: 88, width: 1024, height: 88, x: 100, y: 0, toJSON: () => ({}) });

    lane.dispatchEvent(new MouseEvent("pointermove", { bubbles: true, clientX: 294 }));
    expect(lane.querySelector("[data-phrase-placement-ghost]")).toBeNull();

    lane.dispatchEvent(new MouseEvent("pointerdown", { bubbles: true, button: 0, clientX: 294 }));
    expect(calls.create).not.toHaveBeenCalled();
  });

  it("does not create an empty clip from a plain click", () => {
    const { container, calls } = renderLane({}, { selectedPhraseId: null });
    const lane = container.querySelector<HTMLElement>("[data-track-lane]")!;
    vi.spyOn(lane, "getBoundingClientRect").mockReturnValue({ left: 100, top: 0, right: 1124, bottom: 88, width: 1024, height: 88, x: 100, y: 0, toJSON: () => ({}) });

    lane.dispatchEvent(new MouseEvent("pointerdown", { bubbles: true, button: 0, clientX: 294 }));
    expect(calls.create).not.toHaveBeenCalled();
  });
});

describe("TrackLane double-click", () => {
  const laneRect = { left: 100, top: 0, right: 1124, bottom: 88, width: 1024, height: 88, x: 100, y: 0, toJSON: () => ({}) };
  const doubleClick = (target: Element, clientX: number) =>
    target.dispatchEvent(new MouseEvent("dblclick", { bubbles: true, button: 0, clientX }));

  it("creates a clip in the grid cell under the pointer", () => {
    const { container, calls } = renderLane();
    const lane = container.querySelector<HTMLElement>("[data-track-lane]")!;
    vi.spyOn(lane, "getBoundingClientRect").mockReturnValue(laneRect);
    // 194 px at 128 px per bar is bar 1.52, inside the cell that starts at 1.5.
    doubleClick(lane, 294);
    expect(calls.create).toHaveBeenCalledWith(7, 1.5);
  });

  it("leaves a double-click on a clip to the clip", () => {
    const { container, calls } = renderLane({ clips: [{ id: 9, start_bars: 0, length_bars: 2, notes: [] }] });
    doubleClick(container.querySelector("[data-clip-id='9']")!, 140);
    expect(calls.create).not.toHaveBeenCalled();
  });

  it("creates nothing on a locked track or over a curve", () => {
    const locked = renderLane({ locked: true });
    doubleClick(locked.container.querySelector("[data-track-lane]")!, 140);
    expect(locked.calls.create).not.toHaveBeenCalled();
    cleanup();
    const curve = renderLane({ automation_view: "volume" });
    doubleClick(curve.container.querySelector("[data-track-lane]")!, 140);
    expect(curve.calls.create).not.toHaveBeenCalled();
  });
});

describe("TrackLane curve", () => {
  it("draws its curve in a layer of its own, so the track header stays on top of it", () => {
    renderLane({ automation_view: "volume", automation: { volume: [{ beat: 0, value: 1 }, { beat: 8, value: 0.5 }] } } as Partial<Track>);
    const lane = document.querySelector<HTMLElement>("[data-track-lane]")!;
    expect(lane.querySelector("svg")).not.toBeNull();
    expect(lane.style.isolation).toBe("isolate");
    expect(lane.style.overflow).toBe("hidden");
  });
});

describe("TrackLane clip pictures", () => {
  it("draws the clips of one track on one pitch scale, so a transposed copy sits higher", () => {
    const notes = [{ pitch: 60, start_beats: 0, length_beats: 1, velocity: 100 }, { pitch: 64, start_beats: 1, length_beats: 1, velocity: 100 }];
    const up = notes.map((note) => ({ ...note, pitch: note.pitch + 12 }));
    renderLane({ clips: [
      { id: 1, start_bars: 0, length_bars: 1, notes },
      { id: 2, start_bars: 1, length_bars: 1, notes: up },
    ] } as Partial<Track>);
    const yOf = (clipId: number) => [...document.querySelectorAll(`[data-clip-id="${clipId}"] svg rect`)].map((r) => Number(r.getAttribute("y")) / Number((r.closest("svg")!.getAttribute("viewBox") ?? "0 0 0 1").split(" ")[3]));
    const low = yOf(1), high = yOf(2);
    expect(low.length).toBeGreaterThan(0);
    expect(high[0]!).toBeLessThan(low[0]!);
  });
});
