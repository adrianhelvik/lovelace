// @vitest-environment jsdom

import { cleanup, fireEvent, render, screen } from "@solidjs/testing-library";
import { createSignal } from "solid-js";
import { afterEach, describe, expect, it, vi } from "vitest";
import { parseVideoSource } from "./model";
import Timeline from "./Timeline";
import { formatTimecode, snapEndpoint, momentInSeconds, stepFrame, timeInSeconds } from "./timelineHelpers";

const source = [
  "documentsize 1280x720",
  "timeline duration=4s fps=20",
  "  0beats..4beats title rotation 0deg -> 15deg ease=out-sine",
].join("\n");

function renderTimeline(options: { withShots?: boolean } = {}) {
  const [currentSource, setSource] = createSignal(source);
  const [time, setTime] = createSignal(1);
  const [selectedLine, setSelectedLine] = createSignal<number | null>(null);
  const [playing, setPlaying] = createSignal(false);
  const seek = vi.fn((time: number) => setTime(time));
  const select = vi.fn((line: number) => setSelectedLine(line));
  const edit = vi.fn((text: string) => setSource(text));
  const toggle = vi.fn(() => setPlaying((previous) => !previous));
  const shots = options.withShots ? [
    { name: "Opening", path: "opening.strok", start: 0, end: 1.5 },
    { name: "Title", path: "title.strok", start: 1, end: 4 },
  ] : [];

  render(() => <Timeline model={parseVideoSource(currentSource())} source={currentSource()}
    time={time()} selectedLine={selectedLine()} playing={playing()} seek={seek} select={select} edit={edit}
    info={{ width: 1280, height: 720, duration: 4, fps: 20, has_audio: false, shots }}
    secondsAt={(beats) => beats / 2} beatsPerBar={4} togglePlayback={toggle} />);
  const ruler = screen.getByRole("slider", { name: "Picture playhead" });
  vi.spyOn(ruler, "getBoundingClientRect").mockReturnValue(new DOMRect(100, 0, 400, 28));
  return { ruler, seek, select, edit, toggle };
}

afterEach(cleanup);

describe("picture timeline", () => {
  it("scrubs with the active pointer and steps by one frame", () => {
    const { ruler, seek, toggle } = renderTimeline();
    fireEvent.pointerDown(ruler, { pointerId: 1, button: 0, clientX: 250 });
    fireEvent.pointerMove(ruler, { pointerId: 2, clientX: 350 });
    expect(seek.mock.calls).toEqual([[1.5]]);
    fireEvent.pointerMove(ruler, { pointerId: 1, clientX: 230 });
    fireEvent.pointerUp(ruler, { pointerId: 1, clientX: 225 });
    expect(seek).toHaveBeenLastCalledWith(1.25);
    expect(screen.getByLabelText("Current time").textContent).toBe("00:01:05");

    fireEvent.click(screen.getByRole("button", { name: "Previous frame" }));
    expect(seek).toHaveBeenLastCalledWith(1.2);
    fireEvent.keyDown(ruler, { key: "ArrowRight" });
    expect(seek).toHaveBeenLastCalledWith(1.25);
    fireEvent.keyDown(ruler, { key: " " });
    expect(toggle).toHaveBeenCalledOnce();
    expect(screen.getByRole("button", { name: "Pause picture" })).toBeTruthy();
  });

  it("shows overlapping shots and jumps to a shot's start", () => {
    const { seek } = renderTimeline({ withShots: true });
    expect(screen.getByLabelText("Current shot").textContent).toBe("Opening / Title");
    fireEvent.click(screen.getByRole("button", { name: "Shot: Opening" }));
    expect(seek).toHaveBeenLastCalledWith(0);
    expect(screen.getByLabelText("Current shot").textContent).toBe("Opening");
  });

  it("previews endpoint drags and writes the snapped source once on release", () => {
    const { edit, select } = renderTimeline();
    const end = screen.getByRole("button", { name: "title · rotation end keyframe" });
    fireEvent.pointerDown(end, { pointerId: 1, button: 0, clientX: 300 });
    fireEvent.pointerMove(end, { pointerId: 1, clientX: 316 });
    expect(select).toHaveBeenLastCalledWith(2);
    expect(end.style.left).toBe("53.75%");
    expect(edit).not.toHaveBeenCalled();
    fireEvent.pointerUp(end, { pointerId: 1, clientX: 326 });
    expect(edit).toHaveBeenCalledExactlyOnceWith(source.replace("..4beats", "..2.25s"));
    expect(end.style.left).toBe("56.25%");
  });

  it("drops a canceled drag without editing source", () => {
    const { edit } = renderTimeline();
    const end = screen.getByRole("button", { name: "title · rotation end keyframe" });
    fireEvent.pointerDown(end, { pointerId: 1, button: 0, clientX: 300 });
    fireEvent.pointerMove(end, { pointerId: 1, clientX: 316 });
    fireEvent.keyDown(end, { key: "Escape" });
    fireEvent.pointerUp(end, { pointerId: 1, clientX: 326 });
    expect(edit).not.toHaveBeenCalled();
    expect(end.style.left).toBe("50%");
  });
});

describe("timeline time", () => {
  it("uses explicit timeline tempo or the supplied score map", () => {
    const scoreTime = (beats: number) => beats * 0.6;
    expect(timeInSeconds("500ms", scoreTime, 3)).toBe(0.5);
    expect(timeInSeconds("1bar", scoreTime, 3)).toBeCloseTo(1.8);
    expect(timeInSeconds("1bar", scoreTime, 3, 120)).toBe(2);
    expect(timeInSeconds("3beats", scoreTime, 3, 90)).toBe(2);
  });

  it("finds moments that have a name", () => {
    // The song goes twice as fast from the fourth beat.
    const secondsAt = (beats: number) => beats <= 4 ? beats : 4 + (beats - 4) / 2;
    const cues = [{ name: "drop", time: "1bar" }, { name: "loop", time: "loop" }];
    const at = (raw: string) => momentInSeconds(raw, {
      model: { timeline: { bpm: null, cues } }, secondsAt, beatsPerBar: 4,
      info: { clock: { sections: [["chorus", 6], ["chorus", 9], ["Big Drop", 12], ["2", 15], ["Big Drop", 20]] } },
    });
    expect(at("drop")).toBe(4);
    expect(at("drop-2beats")).toBeCloseTo(2);
    expect(at("drop+2beats")).toBeCloseTo(5);
    expect(at("chorus.2")).toBe(9);
    expect(at("chorus+500ms")).toBe(6.5);
    expect(at("big_drop")).toBe(12);
    expect(at("big_drop.2-1s")).toBe(19);
    expect(at("section_2")).toBe(15);
    expect(at("loop")).toBeNull();
    expect(at("verse")).toBeNull();
  });

  it("steps to adjacent frames and confines snapping to valid frames", () => {
    expect(stepFrame(0.12, -1, 20, 2)).toBe(0.1);
    expect(stepFrame(0.12, 1, 20, 2)).toBe(0.15);
    expect(stepFrame(0.15, 1, 20, 2)).toBe(0.2);
    expect(stepFrame(2, 1, 20, 2)).toBe(2);
    expect(snapEndpoint(1, 0, 0.73, 20)).toBe(0.7);
    expect(snapEndpoint(0, 0.73, 3, 20)).toBe(0.75);
    expect(snapEndpoint(0, 0.71, 0.74, 20)).toBeNull();
    expect(formatTimecode(30 / 29.97, 29.97)).toBe("00:01:00");
  });
});
