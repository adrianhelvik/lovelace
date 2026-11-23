// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@solidjs/testing-library";
import { afterEach, describe, expect, it, vi } from "vitest";
import { createSignal } from "solid-js";
import Clip from "./Clip";
import type { Clip as ClipModel } from "../types";

afterEach(cleanup);
const clip = (notes: ClipModel["notes"] = []): ClipModel => ({ id: 11, start_bars: 0, length_bars: 2, notes });
const base = { beatsPerBar: 4, pixelsPerBeat: 32, trackHeight: 88, trackColor: "#c89b56", snapBars: 0.25 };

describe("arrangement sound objects", () => {
  it("opens an empty clip directly without beginning a move", () => {
    const open = vi.fn(), move = vi.fn();
    render(() => <Clip {...base} clip={clip()} onOpen={open} onMoveStart={move} />);
    const add = screen.getByRole("button", { name: "Add notes to clip" });
    fireEvent.pointerDown(add, { button: 0 });
    fireEvent.click(add);
    expect(open).toHaveBeenCalledOnce();
    expect(move).not.toHaveBeenCalled();
    expect(screen.getByRole("group").getAttribute("data-clip-id")).toBe("11");
  });

  it("keeps editing, loop and mute actions beside the content without dragging", () => {
    const open = vi.fn(), loop = vi.fn(), mute = vi.fn(), move = vi.fn();
    render(() => <Clip {...base} clip={{ ...clip([{ pitch: 60, start_beats: 0, length_beats: 1, velocity: 0.8 }]), loop: true, muted: true }} selected onOpen={open} onToggleLoop={loop} onToggleMute={mute} onMoveStart={move} />);
    for (const name of ["Edit notes", "Stop clip looping", "Unmute clip"]) {
      const button = screen.getByRole("button", { name });
      fireEvent.pointerDown(button, { button: 0 });
      fireEvent.click(button);
    }
    expect(open).toHaveBeenCalledOnce();
    expect(loop).toHaveBeenCalledOnce();
    expect(mute).toHaveBeenCalledOnce();
    expect(move).not.toHaveBeenCalled();
    expect(screen.getByRole("button", { name: "Stop clip looping" }).getAttribute("aria-pressed")).toBe("true");
  });

  it("opens and selects from the keyboard without leaking transport shortcuts", () => {
    const open = vi.fn(), select = vi.fn(), parentKey = vi.fn();
    render(() => <div onKeyDown={parentKey}><Clip {...base} clip={clip()} onOpen={open} onSelect={select} /></div>);
    const object = screen.getByRole("group");
    fireEvent.keyDown(object, { key: "Enter" });
    fireEvent.keyDown(object, { key: " ", shiftKey: true });
    expect(open).toHaveBeenCalledOnce();
    expect(select).toHaveBeenCalledWith(true);
    expect(parentKey).not.toHaveBeenCalled();
  });

  it("does not show an add-notes affordance on audio, and retains stereo content", () => {
    const { container } = render(() => <Clip {...base} clip={{ ...clip(), audio: 'file("voice.wav")' }} samplePeaks={{ left: [0.4, 0.8], right: [0.2, 0.6] }} onOpen={vi.fn()} />);
    expect(screen.queryByRole("button", { name: "Add notes to clip" })).toBeNull();
    expect(screen.getByRole("button", { name: "Edit audio clip" })).toBeTruthy();
    expect(container.querySelector('svg[viewBox="0 0 2 4"]')?.querySelectorAll("rect")).toHaveLength(4);
  });

  it("locked clips can still be selected without starting a move or exposing trim handles", () => {
    const select = vi.fn(), move = vi.fn();
    render(() => <Clip {...base} clip={clip()} locked onSelect={select} onMoveStart={move} />);
    const event = new MouseEvent("pointerdown", { bubbles: true, button: 0 });
    fireEvent(screen.getByRole("group"), event);
    expect(select).toHaveBeenCalledWith(false);
    expect(move).not.toHaveBeenCalled();
    expect(screen.queryByTitle("drag to trim / extend from the left")).toBeNull();
  });

  it("starts a copy with the copy key and a plain move with Alt", () => {
    const move = vi.fn();
    render(() => <Clip {...base} clip={clip()} onMoveStart={move} />);
    const object = screen.getByRole("group");
    Object.defineProperty(object, "setPointerCapture", { value: vi.fn() });
    // jsdom is not a Mac, so the copy key is Ctrl.
    fireEvent.pointerDown(object, { button: 0, pointerId: 3, ctrlKey: true });
    expect(move).toHaveBeenLastCalledWith(11, true);
    fireEvent.pointerUp(object, { pointerId: 3 });
    fireEvent.pointerDown(object, { button: 0, pointerId: 4, altKey: true });
    expect(move).toHaveBeenLastCalledWith(11, false);
  });

  it("names both drag modifiers in the tooltip", () => {
    render(() => <Clip {...base} clip={clip()} />);
    const title = screen.getByRole("group").getAttribute("title") ?? "";
    expect(title).toContain("Alt-drag to move without snapping");
    expect(title).toContain("Ctrl-drag to copy");
  });

  it("gives each edge a grab zone of at least 10 px that reaches past the edge", () => {
    const { container } = render(() => <Clip {...base} clip={clip()} onResize={() => {}} onResizeLeft={() => {}} />);
    const [left, right] = [...container.querySelectorAll<HTMLElement>(".cursor-ew-resize")];
    expect(parseFloat(left!.style.width)).toBeGreaterThanOrEqual(10);
    expect(parseFloat(right!.style.width)).toBeGreaterThanOrEqual(10);
    expect(parseFloat(left!.style.left)).toBeLessThan(0);
    expect(parseFloat(right!.style.right)).toBeLessThan(0);
    // The clip clips its picture, not its handles.
    expect(screen.getByRole("group").classList.contains("overflow-hidden")).toBe(false);
  });

  describe("right-edge resize", () => {
    // 32px per beat × 4 beats per bar = 128px per bar.
    function dragRightEdge(props: Partial<Parameters<typeof Clip>[0]>, toBars: number) {
      const resize = vi.fn();
      const { container } = render(() => <Clip {...base} clip={clip()} onResize={resize} {...props} />);
      const handle = container.querySelectorAll<HTMLElement>(".cursor-ew-resize")[1]!;
      Object.defineProperty(handle, "setPointerCapture", { value: vi.fn() });
      fireEvent.pointerDown(handle, { button: 0, pointerId: 1, clientX: 0 });
      const startBars = props.clip?.start_bars ?? 0;
      const lengthBars = props.clip?.length_bars ?? 2;
      fireEvent.pointerMove(handle, { pointerId: 1, clientX: (toBars - startBars - lengthBars) * 128 });
      const previewPx = parseFloat(screen.getByRole("group").style.width);
      fireEvent.pointerUp(handle, { pointerId: 1 });
      return { previewBars: previewPx / 128, committed: resize.mock.calls[0]?.[1] as number | undefined };
    }

    it("snaps the end of the clip to the grid", () => {
      const { previewBars, committed } = dragRightEdge({ clip: { ...clip(), start_bars: 0.1, length_bars: 2 } }, 1.02);
      expect(previewBars).toBeCloseTo(0.9);
      expect(committed).toBeCloseTo(0.9);
    });

    it("stops an audio clip at the end of its source in the preview", () => {
      const { previewBars, committed } = dragRightEdge({ clip: { ...clip(), audio: 'file("a.wav")' }, maxLengthBars: 2.5 }, 4);
      expect(previewBars).toBe(2.5);
      expect(committed).toBe(2.5);
    });
  });

  describe("left-edge trim", () => {
    it("stops an audio clip at the start of its source in the preview", () => {
      const resizeLeft = vi.fn();
      const { container } = render(() => <Clip {...base} clip={{ ...clip(), start_bars: 2, audio: 'file("a.wav")' }} minStartBars={1.5} onResizeLeft={resizeLeft} />);
      const handle = container.querySelectorAll<HTMLElement>(".cursor-ew-resize")[0]!;
      Object.defineProperty(handle, "setPointerCapture", { value: vi.fn() });
      fireEvent.pointerDown(handle, { button: 0, pointerId: 1, clientX: 0 });
      fireEvent.pointerMove(handle, { pointerId: 1, clientX: -2 * 128 });
      expect(parseFloat(screen.getByRole("group").style.left) / 128).toBe(1.5);
      fireEvent.pointerUp(handle, { pointerId: 1 });
      expect(resizeLeft).toHaveBeenCalledWith(11, 1.5);
    });
  });

  it("makes one resize gesture one undo step", () => {
    const openStep = vi.fn(), closeStep = vi.fn(), resize = vi.fn();
    const { container } = render(() => <Clip {...base} clip={clip()} onResize={resize} onOpenUndoStep={openStep} onCloseUndoStep={closeStep} />);
    const handle = container.querySelectorAll<HTMLElement>(".cursor-ew-resize")[1]!;
    Object.defineProperty(handle, "setPointerCapture", { value: vi.fn() });
    fireEvent.pointerDown(handle, { button: 0, pointerId: 1, clientX: 0 });
    expect(openStep).toHaveBeenCalledOnce();
    fireEvent.pointerMove(handle, { pointerId: 1, clientX: 128 });
    fireEvent.pointerUp(handle, { pointerId: 1 });
    expect(resize).toHaveBeenCalledWith(11, 3);
    expect(closeStep).toHaveBeenCalledOnce();
    expect(openStep.mock.invocationCallOrder[0]).toBeLessThan(resize.mock.invocationCallOrder[0]!);
    expect(resize.mock.invocationCallOrder[0]).toBeLessThan(closeStep.mock.invocationCallOrder[0]!);
  });

  describe("a narrow clip", () => {
    it("keeps its middle third free to grab for a move", () => {
      // 9px wide at 128px a bar.
      const { container } = render(() => <Clip {...base} clip={{ ...clip(), length_bars: 9 / 128 }} />);
      const handles = [...container.querySelectorAll<HTMLElement>(".cursor-ew-resize")];
      expect(handles).toHaveLength(2);
      // The part of each grab zone inside the clip.
      for (const handle of handles) expect(parseFloat(handle.style.width) + parseFloat(handle.style.left || handle.style.right)).toBeLessThanOrEqual(3);
    });

    it("hides the hover toolbar, whose actions are in the right-click menu", () => {
      const actions = { onOpen: vi.fn(), onToggleLoop: vi.fn(), onToggleMute: vi.fn() };
      const note = { pitch: 60, start_beats: 0, length_beats: 1, velocity: 0.8 };
      render(() => <Clip {...base} clip={{ ...clip([note]), length_bars: 0.5 }} {...actions} />);
      expect(screen.queryByRole("button", { name: "Loop clip" })).toBeNull();
      cleanup();
      render(() => <Clip {...base} clip={clip([note])} {...actions} />);
      expect(screen.getByRole("button", { name: "Loop clip" })).toBeTruthy();
    });

    it("shortens the shared-notes label before the clip name", () => {
      render(() => <Clip {...base} clip={{ ...clip(), name: "Verse", pattern_id: 4 }} phraseUseCount={3} />);
      const pill = screen.getByText("Shared notes · 3");
      expect(pill.classList.contains("shrink-0")).toBe(false);
      expect(pill.classList.contains("truncate")).toBe(true);
    });

    it("shows the shared-notes label only when another clip plays the same phrase", () => {
      render(() => <Clip {...base} clip={{ ...clip(), pattern_id: 4 }} phraseUseCount={1} />);
      expect(screen.queryByText(/Shared notes/)).toBeNull();
      cleanup();
      render(() => <Clip {...base} clip={{ ...clip(), pattern_id: 4 }} />);
      expect(screen.queryByText(/Shared notes/)).toBeNull();
      cleanup();
      render(() => <Clip {...base} clip={{ ...clip(), pattern_id: 4 }} phraseUseCount={2} />);
      expect(screen.getByText("Shared notes · 2")).toBeTruthy();
    });
  });

  it("shows a clip volume boost as well as a cut", () => {
    render(() => <Clip {...base} clip={{ ...clip(), gain: 1.5 }} />);
    expect(screen.getByTitle("Clip volume").textContent).toBe("+3.5 dB");
  });

  it("shows no clip volume at 0 dB", () => {
    render(() => <Clip {...base} clip={{ ...clip(), gain: 1 }} />);
    expect(screen.queryByTitle("Clip volume")).toBeNull();
  });

  describe("when the clip cannot move", () => {
    it("does not offer drag or resize in the tooltip", () => {
      render(() => <Clip {...base} clip={clip()} locked />);
      const title = screen.getByRole("group").getAttribute("title") ?? "";
      expect(title).not.toContain("drag to move");
      expect(title).not.toContain("drag either edge");
      expect(title).toContain("Track locked");
    });

    it("shows a lock on every clip of a locked track", () => {
      render(() => <Clip {...base} clip={clip()} locked />);
      expect(screen.getByRole("img", { name: "Track locked" })).toBeTruthy();
    });

    it("tells a locked clip from a locked track", () => {
      render(() => <Clip {...base} clip={{ ...clip(), locked: true }} locked />);
      expect(screen.getByRole("img", { name: "Clip locked" })).toBeTruthy();
    });
  });

  it("makes a linked placement unique from its direct variation control", () => {
    const unique = vi.fn(), move = vi.fn();
    render(() => <Clip {...base} clip={{ ...clip(), pattern_id: 4 }} onMakeUnique={unique} onMoveStart={move} />);
    const button = screen.getByRole("button", { name: "Make variation" });
    fireEvent.pointerDown(button, { button: 0 });
    fireEvent.click(button);
    expect(unique).toHaveBeenCalledOnce();
    expect(move).not.toHaveBeenCalled();
  });

  it("draws repeats at the phrase period including trailing silence", () => {
    const { container } = render(() => <Clip
      {...base}
      clip={{
        ...clip([{ pitch: 60, start_beats: 0, length_beats: 1, velocity: 0.8 }]),
        length_bars: 4,
        loop: true,
        loop_unit_beats: 8,
      }}
    />);
    const boundaries = [...container.querySelectorAll("svg line")]
      .map((line) => line.getAttribute("x1"));
    expect(boundaries).toEqual(["8"]);
  });

  describe("when the clip loops", () => {
    const note = { pitch: 60, start_beats: 0, length_beats: 1, velocity: 0.8 };

    it("shows the loop length in bars beside the loop icon", () => {
      render(() => <Clip {...base} clip={{ ...clip([note]), length_bars: 4, loop: true }} />);
      expect(screen.getByTitle("Loops every 1 bar")).toBeTruthy();
    });

    it("shows a loop length of several bars from the phrase period", () => {
      render(() => <Clip {...base} clip={{ ...clip([note]), length_bars: 4, loop: true, loop_unit_beats: 8 }} />);
      expect(screen.getByTitle("Loops every 2 bars")).toBeTruthy();
    });

    it("shows the loop length in beats when it is not whole bars", () => {
      render(() => <Clip {...base} clip={{ ...clip([note]), length_bars: 2, loop: true, loop_unit_beats: 2 }} />);
      expect(screen.getByTitle("Loops every 2 beats")).toBeTruthy();
    });

    it("shows the loop length even when one pass fills the clip", () => {
      render(() => <Clip {...base} clip={{ ...clip([{ ...note, length_beats: 8 }]), length_bars: 2, loop: true }} />);
      expect(screen.getByTitle("Loops every 2 bars")).toBeTruthy();
    });

    it("draws the repeated notes fainter than the first pass", () => {
      const { container } = render(() => <Clip {...base} clip={{ ...clip([note]), length_bars: 2, loop: true }} />);
      const opacities = [...container.querySelectorAll("svg rect")].map((rect) => Number(rect.getAttribute("opacity")));
      expect(opacities).toHaveLength(2);
      expect(opacities[1]).toBeLessThan(opacities[0]! / 2);
    });
  });

  it("shows no loop length when the clip does not loop", () => {
    render(() => <Clip {...base} clip={clip([{ pitch: 60, start_beats: 0, length_beats: 1, velocity: 0.8 }])} />);
    expect(screen.queryByTitle(/^Loops/)).toBeNull();
  });

  it("reports the loop and mute toggles as pressed only while they are on", () => {
    const [current, setCurrent] = createSignal<ClipModel>(clip([{ pitch: 60, start_beats: 0, length_beats: 1, velocity: 0.8 }]));
    render(() => <Clip {...base} clip={current()} onToggleLoop={vi.fn()} onToggleMute={vi.fn()} />);
    const loop = () => screen.getByRole("button", { name: /loop/i });
    const mute = () => screen.getByRole("button", { name: /mute/i });
    expect(loop().getAttribute("aria-pressed")).toBe("false");
    expect(mute().getAttribute("aria-pressed")).toBe("false");
    setCurrent((c) => ({ ...c, loop: true, muted: true }));
    expect(loop().getAttribute("aria-pressed")).toBe("true");
    expect(mute().getAttribute("aria-pressed")).toBe("true");
  });
});
