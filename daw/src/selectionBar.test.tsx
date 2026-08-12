// @vitest-environment jsdom
import { fireEvent, render, screen } from "@solidjs/testing-library";
import { describe, expect, it, vi } from "vitest";

import SelectionBar from "./components/SelectionBar";
import type { Track } from "./types";

const tracks: Track[] = [
  {
    id: 1,
    name: "Bass",
    instrument: "sine(@pitch)",
    clips: [{ id: 10, start_bars: 0, length_bars: 1, notes: [] }],
  },
];

const callbacks = () => ({
  onAddInstrument: vi.fn(),
  onAddSample: vi.fn(),
  onBrowseSound: vi.fn(),
  onOpenEffects: vi.fn(),
  onToggleRecordArm: vi.fn(),
  onToggleTrackMute: vi.fn(),
  onToggleTrackSolo: vi.fn(),
  onDuplicateTracks: vi.fn(),
  onGroupTracks: vi.fn(),
  onOpenClip: vi.fn(),
  onToggleClipMute: vi.fn(),
  onToggleClipLoop: vi.fn(),
  onDuplicateClips: vi.fn(),
});

describe("selection action bar", () => {
  it("keeps creation actions available without a selection", async () => {
    const actions = callbacks();
    render(() => (
      <SelectionBar
        {...actions}
        tracks={tracks}
        selectedTrackIds={new Set()}
        selectedClipIds={new Set()}
        armedTrackId={null}
      />
    ));

    await fireEvent.click(screen.getByRole("button", { name: "+ Instrument" }));
    await fireEvent.click(screen.getByRole("button", { name: "+ Sample" }));
    expect(actions.onAddInstrument).toHaveBeenCalledOnce();
    expect(actions.onAddSample).toHaveBeenCalledOnce();
  });

  it("offers the shortest common actions for one selected clip", async () => {
    const actions = callbacks();
    render(() => (
      <SelectionBar
        {...actions}
        tracks={tracks}
        selectedTrackIds={new Set([1])}
        selectedClipIds={new Set([10])}
        armedTrackId={null}
      />
    ));

    expect(screen.getByText("clip 10")).not.toBeNull();
    expect(screen.getByText("Bass")).not.toBeNull();

    await fireEvent.click(screen.getByRole("button", { name: "Edit notes" }));
    await fireEvent.click(screen.getByRole("button", { name: "Loop" }));
    await fireEvent.click(screen.getByRole("button", { name: "Sound" }));

    expect(actions.onOpenClip).toHaveBeenCalledWith(10);
    expect(actions.onToggleClipLoop).toHaveBeenCalledWith(10);
    expect(actions.onBrowseSound).toHaveBeenCalledWith(1);
  });
});
