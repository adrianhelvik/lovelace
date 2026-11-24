// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@solidjs/testing-library";
import { afterEach, describe, expect, it, vi } from "vitest";

import { closeContextMenu, contextMenu } from "../contextMenu";
import Ruler from "./Ruler";

afterEach(() => {
  closeContextMenu();
  cleanup();
});

// 32px a beat, 4 beats a bar: 128px a bar.
function renderRuler(snapBars = 0.25) {
  const calls = { seek: vi.fn(), addMarker: vi.fn(), clearLoop: vi.fn() };
  const view = render(() => (
    <Ruler
      totalBars={8} beatsPerBar={4} pixelsPerBeat={32} snapBars={snapBars}
      loopRegion={null} loopEnabled={false} markers={[]}
      onSeekBeat={calls.seek} onSetLoop={vi.fn()} onClearLoop={calls.clearLoop}
      onInsertTime={vi.fn()} onDuplicateTime={vi.fn()} onDeleteTime={vi.fn()} onSelectClipsInRegion={vi.fn()}
      onAddMarker={calls.addMarker} onRenameMarker={vi.fn()} onDeleteMarker={vi.fn()} onMoveMarker={vi.fn()}
      onChangeMarkerColor={vi.fn()} playheadBeats={0} playheadSmooth={false}
      tempoChanges={[]} baseBpm={120} onAddTempoChange={vi.fn()} onEditTempoChange={vi.fn()}
      onDeleteTempoChange={vi.fn()} onMoveTempoChange={vi.fn()} sections={[]} onOpenSections={vi.fn()}
    />
  ));
  const ruler = view.container.firstElementChild as HTMLElement;
  vi.spyOn(ruler, "getBoundingClientRect").mockReturnValue(new DOMRect(0, 0, 1024, 32));
  return { ...view, ruler, calls };
}

function click(ruler: HTMLElement, x: number, altKey = false) {
  fireEvent.mouseDown(ruler, { button: 0, clientX: x, altKey });
  fireEvent.mouseUp(window, { button: 0, clientX: x, altKey });
}

describe("Ruler bar selection", () => {
  it("clears the selected bars on a double-click", () => {
    const { ruler, calls } = renderRuler();
    fireEvent.dblClick(ruler, { button: 0, clientX: 200 });
    expect(calls.clearLoop).toHaveBeenCalledOnce();
  });

  it("clears the selected bars on a ⌘-click, without seeking", () => {
    const { ruler, calls } = renderRuler();
    fireEvent.mouseDown(ruler, { button: 0, clientX: 200, metaKey: true });
    fireEvent.mouseUp(window, { button: 0, clientX: 200, metaKey: true });
    expect(calls.clearLoop).toHaveBeenCalledOnce();
    expect(calls.seek).not.toHaveBeenCalled();
  });
});

describe("Ruler seek", () => {
  it("seeks to the clip grid, so a clip moved to the playhead lands on the grid", () => {
    const { ruler, calls } = renderRuler(0.25);
    // 1.3 beats is nearest the beat line at 1.
    click(ruler, 1.3 * 32);
    expect(calls.seek).toHaveBeenCalledWith(1);
  });

  it("seeks to the exact point while Alt is held", () => {
    const { ruler, calls } = renderRuler(0.25);
    click(ruler, 1.3 * 32, true);
    expect(calls.seek.mock.calls[0]![0]).toBeCloseTo(1.3);
  });

  it("seeks to the exact point when the grid is off", () => {
    const { ruler, calls } = renderRuler(0);
    click(ruler, 1.3 * 32);
    expect(calls.seek.mock.calls[0]![0]).toBeCloseTo(1.3);
  });

  it("shows a pointer, not a text cursor", () => {
    const { ruler } = renderRuler();
    expect(ruler.classList.contains("cursor-text")).toBe(false);
    expect(ruler.classList.contains("cursor-pointer")).toBe(true);
  });
});

describe("Ruler right-click", () => {
  it("adds the marker at the bar under the pointer, however close to the next bar", () => {
    const { ruler, calls } = renderRuler();
    // Bar 3 (index 2) ends at 384px.
    fireEvent.contextMenu(ruler, { clientX: 380 });
    const item = contextMenu()?.items.find((entry) => entry.type === "item" && entry.label.startsWith("Add marker at bar"));
    expect(item?.type === "item" && item.label).toBe("Add marker at bar 3");
    if (item?.type === "item") item.onSelect();
    expect(calls.addMarker).toHaveBeenCalledWith(2);
  });
});

describe("Ruler hover position", () => {
  it("shows the bar and beat below the ruler, inside the scrolled view", () => {
    const { ruler } = renderRuler();
    fireEvent.mouseMove(ruler, { clientX: 130 });
    const label = screen.getByText("2.1");
    expect(label.classList.contains("-translate-y-full")).toBe(false);
    expect(label.classList.contains("top-full")).toBe(true);
  });
});

describe("Ruler playhead", () => {
  it("draws the playhead head in the ruler, above the lanes", () => {
    const { container } = renderRuler();
    expect(container.querySelector("[data-playhead-head]")).not.toBeNull();
  });
});
