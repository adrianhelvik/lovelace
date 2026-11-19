// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@solidjs/testing-library";
import { createSignal } from "solid-js";
import { afterEach, describe, expect, it, vi } from "vitest";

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

afterEach(cleanup);

const callbacks = () => ({
  onAddInstrument: vi.fn(),
  onAddSample: vi.fn(),
  onAddDrums: vi.fn(),
  onAddAudio: vi.fn(),
  onOpenDsl: vi.fn(),
  onBrowseSound: vi.fn(),
  onOpenMotion: vi.fn(),
  onSetTracksMuted: vi.fn(),
  onSetTracksSoloed: vi.fn(),
  onDuplicateTracks: vi.fn(),
  onGroupTracks: vi.fn(),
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

  it("names the tracks of clips selected on several tracks", () => {
    const actions = callbacks();
    const twoTracks: Track[] = [
      tracks[0]!,
      { id: 2, name: "Lead", instrument: "saw(@pitch)", clips: [{ id: 20, start_bars: 0, length_bars: 1, notes: [] }] },
    ];
    render(() => (
      <SelectionBar
        {...actions}
        tracks={twoTracks}
        selectedTrackIds={new Set()}
        selectedClipIds={new Set([10, 20])}
      />
    ));

    expect(screen.getByText("2 clips")).not.toBeNull();
    expect(screen.getByText("2 tracks")).not.toBeNull();
  });

  it("offers clip actions for several clips on one track", async () => {
    const actions = callbacks();
    const oneTrack: Track[] = [{ ...tracks[0]!, clips: [...tracks[0]!.clips, { id: 11, start_bars: 1, length_bars: 1, notes: [] }] }];
    render(() => (
      <SelectionBar
        {...actions}
        tracks={oneTrack}
        selectedTrackIds={new Set([1])}
        selectedClipIds={new Set([10, 11])}
      />
    ));

    expect(screen.getByText("Bass")).not.toBeNull();
    await fireEvent.click(screen.getByRole("button", { name: "Duplicate" }));
    await fireEvent.click(screen.getByRole("button", { name: "Motion" }));
    await fireEvent.click(screen.getByRole("button", { name: "Sound" }));

    expect(actions.onDuplicateClips).toHaveBeenCalledOnce();
    expect(actions.onOpenMotion).toHaveBeenCalledWith(1);
    expect(actions.onBrowseSound).toHaveBeenCalledWith(1);
  });

  it("mutes every selected track unless all of them are muted, as the button shows", async () => {
    const actions = callbacks();
    const [selection, setSelection] = createSignal<Track[]>([
      { ...tracks[0]!, muted: true, solo: false },
      { id: 2, name: "Lead", instrument: "saw(@pitch)", clips: [], muted: false, solo: true },
    ]);
    render(() => (
      <SelectionBar
        {...actions}
        tracks={selection()}
        selectedTrackIds={new Set([1, 2])}
        selectedClipIds={new Set()}
      />
    ));

    const mute = screen.getByRole("button", { name: "Mute" });
    const solo = screen.getByRole("button", { name: "Solo" });
    expect(mute.getAttribute("aria-pressed")).toBe("false");
    await fireEvent.click(mute);
    expect(actions.onSetTracksMuted).toHaveBeenLastCalledWith(true);
    await fireEvent.click(solo);
    expect(actions.onSetTracksSoloed).toHaveBeenLastCalledWith(true);

    setSelection((current) => current.map((track) => ({ ...track, muted: true })));
    expect(mute.getAttribute("aria-pressed")).toBe("true");
    await fireEvent.click(mute);
    expect(actions.onSetTracksMuted).toHaveBeenLastCalledWith(false);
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
