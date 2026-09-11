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
  onAddDrums: vi.fn(),
  onAddAudio: vi.fn(),
  onOpenDsl: vi.fn(),
  onBrowseSound: vi.fn(),
  onOpenEffects: vi.fn(),
  onOpenMotion: vi.fn(),
  onToggleRecordArm: vi.fn(),
  onToggleTrackMute: vi.fn(),
  onToggleTrackSolo: vi.fn(),
  onDuplicateTracks: vi.fn(),
  onGroupTracks: vi.fn(),
  onOpenClip: vi.fn(),
  onToggleClipMute: vi.fn(),
  onToggleClipLoop: vi.fn(),
  onDuplicateClips: vi.fn(),
  onBeginTrackPropertyEdit: vi.fn(),
  onChangeTrackVolume: vi.fn(),
  onChangeTrackPan: vi.fn(),
  onChangeTrackTranspose: vi.fn(),
  onResetTrackProperties: vi.fn(),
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

    await fireEvent.click(screen.getByRole("button", { name: "More" }));
    await fireEvent.click(screen.getByRole("menuitem", { name: /Drums/i }));
    expect(actions.onAddDrums).toHaveBeenCalledOnce();

    await fireEvent.click(screen.getByRole("button", { name: "More" }));
    await fireEvent.click(screen.getByRole("menuitem", { name: /Audio \/ mic/i }));
    expect(actions.onAddAudio).toHaveBeenCalledOnce();

    const more = screen.getByRole("button", { name: "More" });
    more.focus();
    await fireEvent.keyDown(more, { key: "ArrowDown" });
    await Promise.resolve();
    expect(document.activeElement).toBe(
      screen.getByRole("menuitem", { name: /Drums/i }),
    );
    await fireEvent.keyDown(document.activeElement!, { key: "Escape" });
    await Promise.resolve();
    expect(document.activeElement).toBe(more);

    await fireEvent.click(more);
    await fireEvent.click(screen.getByRole("menuitem", { name: /Lovelace DSL/i }));
    expect(actions.onOpenDsl).toHaveBeenCalledOnce();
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
    await fireEvent.click(screen.getByRole("button", { name: "Motion" }));
    await fireEvent.click(screen.getByRole("button", { name: "Sound" }));

    expect(actions.onOpenClip).toHaveBeenCalledWith(10);
    expect(actions.onToggleClipLoop).toHaveBeenCalledWith(10);
    expect(actions.onOpenMotion).toHaveBeenCalledWith(1);
    expect(actions.onBrowseSound).toHaveBeenCalledWith(1);
  });

  it("discloses mixed track properties and applies absolute selection values", async () => {
    const actions = callbacks();
    const mixedTracks: Track[] = [
      { ...tracks[0]!, volume: 1, pan: 0, transpose: 0 },
      {
        id: 2,
        name: "Lead",
        instrument: "saw(@pitch)",
        clips: [],
        volume: 0.5,
        pan: 0,
        transpose: 12,
        automation: {
          volume: [
            { beat: 0, value: 0.5 },
            { beat: 4, value: 0.8 },
          ],
        },
      },
    ];
    render(() => (
      <SelectionBar
        {...actions}
        tracks={mixedTracks}
        selectedTrackIds={new Set([1, 2])}
        selectedClipIds={new Set()}
        armedTrackId={null}
      />
    ));

    await fireEvent.click(screen.getByRole("button", { name: /properties/i }));
    expect(screen.getByRole("region", { name: "track properties" })).not.toBeNull();
    expect(screen.getByText("Absolute values")).not.toBeNull();
    expect(screen.getByText("Level · auto")).not.toBeNull();

    const level = screen.getByRole("slider", { name: "Selected track level" });
    expect(level.getAttribute("aria-valuetext")).toContain("Mixed");
    await fireEvent.pointerDown(level);
    await fireEvent.input(level, { target: { value: "0.75" } });
    expect(actions.onBeginTrackPropertyEdit).toHaveBeenCalledOnce();
    expect(actions.onChangeTrackVolume).toHaveBeenCalledWith(1, 0.75);

    const pan = screen.getByRole("slider", { name: "Selected track pan" });
    expect(pan.getAttribute("aria-valuetext")).toBe("C");
    await fireEvent.keyDown(pan, { key: "ArrowLeft" });
    await fireEvent.input(pan, { target: { value: "-0.4" } });
    expect(actions.onBeginTrackPropertyEdit).toHaveBeenCalledTimes(2);
    expect(actions.onChangeTrackPan).toHaveBeenCalledWith(1, -0.4);

    const transpose = screen.getByRole("spinbutton", {
      name: "Selected track transpose",
    });
    expect(transpose.getAttribute("placeholder")).toBe("Mixed");
    await fireEvent.change(transpose, { target: { value: "7" } });
    expect(actions.onChangeTrackTranspose).toHaveBeenCalledWith(1, 7);

    await fireEvent.click(screen.getByRole("button", { name: "Reset" }));
    expect(actions.onResetTrackProperties).toHaveBeenCalledWith(1);
  });
});
