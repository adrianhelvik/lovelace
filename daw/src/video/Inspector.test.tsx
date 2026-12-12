// @vitest-environment jsdom

import { cleanup, fireEvent, render, screen } from "@solidjs/testing-library";
import { createSignal } from "solid-js";
import { afterEach, describe, expect, it, vi } from "vitest";
import Inspector from "./Inspector";
import { parseVideoSource } from "./model";

const title = [
  "documentsize 640x360",
  "shape label template=text",
  '  content "Hello"',
  "place title shape=label at=20,40",
].join("\n");

function mountInspector(source: string, line: number | null) {
  const [current, setSource] = createSignal(source);
  const [selection, select] = createSignal(line);
  const edit = vi.fn((value: string) => setSource(value));
  const reveal = vi.fn();
  const warn = vi.fn();
  render(() => (
    <Inspector source={current()} model={parseVideoSource(current())} selectedLine={selection()}
      info={{ width: 640, height: 360, duration: 5, fps: 30, has_audio: false, shots: [] }}
      time={1.5} edit={edit} select={select} reveal={reveal} warn={warn}
      secondsAt={(beats) => beats / 2} beatsPerBar={4} />
  ));
  return { current, edit, reveal, warn };
}

afterEach(cleanup);

describe("video inspector", () => {
  it("edits placement geometry and text through scoped source patches", () => {
    const { current, warn } = mountInspector(title, 3);
    fireEvent.change(screen.getByLabelText("X"), { target: { value: "120" } });
    fireEvent.change(screen.getByLabelText("Content"), { target: { value: "Hello, scene #1" } });
    expect(current()).toBe(title.replace("at=20,40", 'at=120,40\n  content "Hello, scene #1"'));
    expect(warn).not.toHaveBeenCalled();
  });

  it("links a keyframed property and reveals a protected expression in source", () => {
    const source = title + "\n  opacity $t\ntimeline duration=5s\n  0s..2s title at 20,40 -> (50 + $x,30)";
    const { edit, reveal } = mountInspector(source, 3);
    expect(screen.queryByLabelText("X")).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Edit in source" }));
    expect(reveal).toHaveBeenCalledWith(3);
    fireEvent.click(screen.getByRole("button", { name: "Edit keyframes" }));
    const to = screen.getByLabelText<HTMLInputElement>("To");
    expect(to.readOnly).toBe(true);
    fireEvent.change(screen.getByLabelText("Start"), { target: { value: "1beat" } });
    expect(edit).toHaveBeenCalledWith(source.replace("0s..2s", "1beat..2s"));
  });

  it("creates and selects a keyframe track beginning at the playhead", () => {
    const { current } = mountInspector(title, 3);
    fireEvent.click(screen.getByRole("button", { name: "Keyframe rotation at playhead" }));
    expect(current()).toContain("1.5s..2.5s title rotation 0 -> 0 ease=in-out");
    expect(screen.getByLabelText("From")).toBeTruthy();
  });

  it("edits the selected shot and leaves a neighboring shot untouched", () => {
    const source = [
      "sequence fps=30",
      '  shot "opening.strok" duration=1bar',
      '  shot "ending.strok" transition=fade(1beat,#000000)',
    ].join("\n");
    const { current } = mountInspector(source, 2);
    fireEvent.change(screen.getByLabelText("Type"), { target: { value: "crossfade" } });
    expect(current()).toBe(source.replace("fade(1beat,#000000)", "crossfade(1beat)"));
    fireEvent.change(screen.getByLabelText("Transition duration"), { target: { value: "0.7s" } });
    expect(current()).toBe(source.replace("fade(1beat,#000000)", "crossfade(0.7s)"));
  });

  it("shows the clip filename and scopes playback edits to the selected placement", () => {
    const source = [
      "shape clip template=video",
      '  src "media/First take.mp4"',
      "  speed 1 + $t",
      "place take shape=clip size=160x90",
    ].join("\n");
    const { current } = mountInspector(source, 3);
    expect(screen.getByLabelText<HTMLInputElement>("File").value).toBe("First take.mp4");
    expect(screen.getByLabelText<HTMLInputElement>("Speed").readOnly).toBe(true);
    fireEvent.change(screen.getByLabelText("In point"), { target: { value: "2.25" } });
    expect(current()).toBe(source + "\n  from 2.25");
  });
});
