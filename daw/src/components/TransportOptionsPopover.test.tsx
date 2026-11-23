// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@solidjs/testing-library";
import { afterEach, expect, it, vi } from "vitest";
import TransportOptionsPopover from "./TransportOptionsPopover";

afterEach(cleanup);

function open(loopRegion: [number, number] | null, beatsPerBar = 4) {
  const onSetLoop = vi.fn();
  render(() => (
    <TransportOptionsPopover state="stopped" positionBeats={0} totalBeats={64} beatsPerBar={beatsPerBar} loopRegion={loopRegion} followPlayhead
      metronomeVolume={0.5} swing={0} bpm={120} automationWrite={false}
      onSetLoop={onSetLoop} onClearLoop={vi.fn()} onChangeMetronomeVolume={vi.fn()} onToggleFollowPlayhead={vi.fn()}
      onToggleAutomationWrite={vi.fn()} onChangeSwing={vi.fn()} onChangeBpm={vi.fn()} />
  ));
  fireEvent.click(screen.getByRole("button", { name: "transport options" }));
  return { onSetLoop };
}

it("shows the loop as bars and loops the bars typed into its start and end fields", async () => {
  const { onSetLoop } = open([16, 36]);
  expect(screen.getByText("bars 5–9")).toBeTruthy();
  expect(screen.queryByText(/beats/)).toBeNull();
  const start = screen.getByRole("textbox", { name: "Loop start bar" }) as HTMLInputElement;
  const end = screen.getByRole("textbox", { name: "Loop end bar" }) as HTMLInputElement;
  expect([start.value, end.value]).toEqual(["5", "9"]);
  await fireEvent.input(end, { target: { value: "8" } });
  await fireEvent.keyDown(end, { key: "Enter" });
  expect(onSetLoop).toHaveBeenLastCalledWith(16, 32);
});

it("says why a typed end bar before the start bar is not taken", async () => {
  const { onSetLoop } = open([16, 32]);
  const end = screen.getByRole("textbox", { name: "Loop end bar" });
  await fireEvent.input(end, { target: { value: "3" } });
  await fireEvent.keyDown(end, { key: "Enter" });
  expect(onSetLoop).not.toHaveBeenCalled();
  expect(screen.getByText("The end bar comes before the start bar.")).toBeTruthy();
});
