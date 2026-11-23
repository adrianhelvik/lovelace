// @vitest-environment jsdom
import { cleanup, render, screen } from "@solidjs/testing-library";
import { afterEach, expect, it, vi } from "vitest";
import { LARGEST_STEP_CELL } from "../stepRow";
import DrumStepRow from "./DrumStepRow";

afterEach(() => { cleanup(); vi.unstubAllGlobals(); });

it("spreads a one-bar phrase's 16 steps over a wide editor, up to the largest cell", () => {
  vi.stubGlobal("ResizeObserver", class { observe() {} disconnect() {} });
  vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockReturnValue(1000);
  render(() => <DrumStepRow rows={[{ pitch: 36, name: "Kick" }]} notes={[]} totalBeats={4} beatsPerBar={4} gridDenom={4}
    pixelsPerBeat={64} color="red" playheadBeats={0} isPlaying={false} onToggle={() => {}} onVelocity={() => {}} onShowKeys={() => {}} />);
  const cell = screen.getByRole("button", { name: /^Step 1\b/ });
  expect(cell.style.width).toBe(`${LARGEST_STEP_CELL}px`);
});

it("puts a file dropped on a pad's row on that pad", async () => {
  const { fireEvent } = await import("@solidjs/testing-library");
  const onDropFile = vi.fn();
  render(() => <DrumStepRow rows={[{ pitch: 36, name: "Kick" }, { pitch: 38, name: "Snare" }]} notes={[]} totalBeats={4} beatsPerBar={4} gridDenom={4}
    pixelsPerBeat={64} color="red" playheadBeats={0} isPlaying={false} onToggle={() => {}} onVelocity={() => {}} onShowKeys={() => {}}
    onDropFile={onDropFile} />);
  const data: Record<string, string> = { "application/x-lovelace-audio-file": "/Samples/Snares/Rim.wav" };
  const dataTransfer = { types: Object.keys(data), getData: (type: string) => data[type] ?? "", dropEffect: "none" };
  const row = screen.getByRole("button", { name: "Play Snare" });
  expect(await fireEvent.dragOver(row, { dataTransfer })).toBe(false);
  await fireEvent.drop(row, { dataTransfer });
  expect(onDropFile).toHaveBeenCalledWith(38, "/Samples/Snares/Rim.wav");
});
