// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@solidjs/testing-library";
import { createSignal } from "solid-js";
import { afterEach, expect, it, vi } from "vitest";
import type { Note } from "../types";
import NoteGestureLane from "./NoteGestureLane";

afterEach(cleanup);

const note: Note = {
  pitch: 60, start_beats: 0, length_beats: 2, velocity: 0.8,
  expression: { bend: { from: 0, to: 7, curve: "linear" } },
};

it("returns to the velocity lane through the onClose the parent passes now", () => {
  const first = vi.fn();
  const second = vi.fn();
  const [close, setClose] = createSignal<() => void>(first);
  render(() => <NoteGestureLane {...{ note, kind: "bend" as const, pixelsPerBeat: 40, height: 120, color: "#5b9dff", onChange: () => {}, get onClose() { return close(); } }} />);
  setClose(() => second);
  fireEvent.click(screen.getByTitle("return to velocity lane"));
  expect(first).not.toHaveBeenCalled();
  expect(second).toHaveBeenCalledOnce();
});
