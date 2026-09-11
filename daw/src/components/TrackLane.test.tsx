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

function instrumentDrop(expression: string, id?: number) {
  const event = new Event("drop", { bubbles: true, cancelable: true });
  Object.defineProperty(event, "dataTransfer", {
    value: {
      types: ["application/x-lovelace-instrument", ...(id == null ? [] : ["application/x-lovelace-instrument-id"])],
      dropEffect: "none",
      getData: (type: string) => type === "application/x-lovelace-instrument" ? expression
        : type === "application/x-lovelace-instrument-id" && id != null ? String(id) : "",
    },
  });
  return event;
}

function renderLane(track: Partial<Track> = {}, options: {
  selectedPhraseId?: number | null;
  selectedPhraseLengthBeats?: number;
  onMakeClipUnique?: (clipId: number) => void;
  onDropInstrumentAt?: (instrument: { id?: number; expression: string }, trackId: number, startBars: number) => void;
  onDropInstrumentOnClip?: (instrument: { id?: number; expression: string }, clipId: number) => void;
} = {}) {
  const calls = {
    instrument: vi.fn(), effect: vi.fn(), chain: vi.fn(), phrase: vi.fn(), pattern: vi.fn(), create: vi.fn(),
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
      clipDragDeltaTracks={null}
      rowPitchPx={88}
      onSelectClip={vi.fn()}
      onOpenClip={vi.fn()}
      onDropInstrument={calls.instrument}
      onDropInstrumentAt={options.onDropInstrumentAt}
      onDropInstrumentOnClip={options.onDropInstrumentOnClip}
      onDropEffect={calls.effect}
      onDropEffectChain={calls.chain}
      onPlacePhrase={calls.phrase}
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

  it("places phrase drops on the lane at the snapped timeline position", () => {
    const { container, calls } = renderLane();
    const lane = container.querySelector<HTMLElement>("[data-track-lane]")!;
    vi.spyOn(lane, "getBoundingClientRect").mockReturnValue({ left: 100, top: 0, right: 1124, bottom: 88, width: 1024, height: 88, x: 100, y: 0, toJSON: () => ({}) });
    const event = transferDrop("application/x-lovelace-phrase", "21");
    Object.defineProperty(event, "clientX", { value: 294 });
    lane.dispatchEvent(event);
    expect(calls.phrase).toHaveBeenCalledWith(21, 7, 1.5);
    expect(calls.create).not.toHaveBeenCalled();
  });

  it("routes a shared instrument dropped on empty space with its snapped placement", () => {
    const place = vi.fn();
    const { container, calls } = renderLane({}, { onDropInstrumentAt: place });
    const lane = container.querySelector<HTMLElement>("[data-track-lane]")!;
    vi.spyOn(lane, "getBoundingClientRect").mockReturnValue({ left: 100, top: 0, right: 1124, bottom: 88, width: 1024, height: 88, x: 100, y: 0, toJSON: () => ({}) });
    const event = instrumentDrop("saw(@pitch)", 4);
    Object.defineProperty(event, "clientX", { value: 294 });
    lane.dispatchEvent(event);
    expect(place).toHaveBeenCalledWith({ id: 4, expression: "saw(@pitch)" }, 7, 1.5);
    expect(calls.instrument).not.toHaveBeenCalled();
  });

  it("routes an instrument dropped on a clip to the clip and not the lane", () => {
    const assign = vi.fn(), place = vi.fn();
    const { container, calls } = renderLane({ clips: [{ id: 9, start_bars: 0, length_bars: 2, notes: [] }] }, {
      onDropInstrumentAt: place,
      onDropInstrumentOnClip: assign,
    });
    container.querySelector<HTMLElement>("[data-clip-id='9']")!.dispatchEvent(instrumentDrop("sine(@pitch)", 2));
    expect(assign).toHaveBeenCalledWith({ id: 2, expression: "sine(@pitch)" }, 9);
    expect(place).not.toHaveBeenCalled();
    expect(calls.instrument).not.toHaveBeenCalled();
  });

  it("rejects instrument drops on locked tracks", () => {
    const assign = vi.fn(), place = vi.fn();
    const { container, calls } = renderLane({ locked: true, clips: [{ id: 9, start_bars: 0, length_bars: 2, notes: [] }] }, {
      onDropInstrumentAt: place,
      onDropInstrumentOnClip: assign,
    });
    container.querySelector<HTMLElement>("[data-clip-id='9']")!.dispatchEvent(instrumentDrop("sine(@pitch)", 2));
    container.querySelector<HTMLElement>("[data-track-lane]")!.dispatchEvent(instrumentDrop("saw(@pitch)", 4));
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
    expect(affordance()).not.toBeNull();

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

  it("stamps the selected phrase with its authored length at the snapped hover position", () => {
    const { container, calls } = renderLane({}, { selectedPhraseId: 21, selectedPhraseLengthBeats: 8 });
    const lane = container.querySelector<HTMLElement>("[data-track-lane]")!;
    vi.spyOn(lane, "getBoundingClientRect").mockReturnValue({ left: 100, top: 0, right: 1124, bottom: 88, width: 1024, height: 88, x: 100, y: 0, toJSON: () => ({}) });

    lane.dispatchEvent(new MouseEvent("pointermove", { bubbles: true, clientX: 294 }));
    const ghost = lane.querySelector<HTMLElement>("[data-phrase-placement-ghost='true']")!;
    expect(ghost.style.left).toBe("192px");
    expect(ghost.style.width).toBe("256px");

    lane.dispatchEvent(new MouseEvent("pointerdown", { bubbles: true, button: 0, clientX: 294 }));
    expect(calls.phrase).toHaveBeenCalledWith(21, 7, 1.5);
    expect(calls.create).not.toHaveBeenCalled();
  });

  it("creates an empty clip when no phrase is selected", () => {
    const { container, calls } = renderLane({}, { selectedPhraseId: null });
    const lane = container.querySelector<HTMLElement>("[data-track-lane]")!;
    vi.spyOn(lane, "getBoundingClientRect").mockReturnValue({ left: 100, top: 0, right: 1124, bottom: 88, width: 1024, height: 88, x: 100, y: 0, toJSON: () => ({}) });

    lane.dispatchEvent(new MouseEvent("pointerdown", { bubbles: true, button: 0, clientX: 294 }));
    expect(calls.create).toHaveBeenCalledWith(7, 1.5);
    expect(calls.phrase).not.toHaveBeenCalled();
  });
});
