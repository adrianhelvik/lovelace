// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@solidjs/testing-library";
import { createSignal } from "solid-js";
import { afterEach, expect, it, vi } from "vitest";
import type { Session } from "../types";
import GraphSynthPanel from "./GraphSynthPanel";

afterEach(cleanup);

const session = {
  tracks: [],
  graph_synths: [{ name: "Pad", nodes: [{ name: "a", value: "sine(@pitch)" }, { name: "b", value: "a -> lpf(800hz)" }], mods: [], out: "b" }],
} as unknown as Session;

it("closes through the onClose the parent passes now, not the one it passed first", () => {
  const first = vi.fn();
  const second = vi.fn();
  const [close, setClose] = createSignal<() => void>(first);
  // A getter prop: the parent hands over a different handler later.
  render(() => <GraphSynthPanel {...{ session, onChange: () => {}, get onClose() { return close(); } }} />);
  setClose(() => second);
  fireEvent.click(screen.getByTitle("close (Esc)"));
  expect(first).not.toHaveBeenCalled();
  expect(second).toHaveBeenCalledOnce();
});

it("edits the node a row shows after an earlier node is removed", () => {
  const onChange = vi.fn();
  render(() => <GraphSynthPanel session={session} onChange={onChange} onClose={() => {}} />);
  const [, second] = screen.getAllByTitle("remove node");
  fireEvent.click(second!);
  expect(onChange).toHaveBeenCalledWith([expect.objectContaining({ nodes: [{ name: "a", value: "sine(@pitch)" }] })]);
});
