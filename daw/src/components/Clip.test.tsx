// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@solidjs/testing-library";
import { afterEach, describe, expect, it, vi } from "vitest";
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

  it("passes Alt as the copy intent when a clip move starts", () => {
    const move = vi.fn();
    render(() => <Clip {...base} clip={clip()} onMoveStart={move} />);
    const object = screen.getByRole("group");
    Object.defineProperty(object, "setPointerCapture", { value: vi.fn() });
    fireEvent.pointerDown(object, { button: 0, pointerId: 3, altKey: true });
    expect(move).toHaveBeenCalledWith(11, true);
  });

  it("makes a linked placement unique from its direct variation control", () => {
    const unique = vi.fn(), move = vi.fn();
    render(() => <Clip {...base} clip={{ ...clip(), pattern_id: 4 }} onMakeUnique={unique} onMoveStart={move} />);
    const button = screen.getByRole("button", { name: "Make this placement a variation" });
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
});
