// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@solidjs/testing-library";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { ComponentProps } from "solid-js";
import TransportBar from "./TransportBar";
import ContextMenuHost from "./ContextMenuHost";
import ChoiceDialogHost from "./ChoiceDialogHost";

afterEach(cleanup);

function renderTransport(overrides: Partial<ComponentProps<typeof TransportBar>> = {}) {
  const callbacks = {
    onChangeMetronomeVolume: vi.fn(), onChangeMasterPan: vi.fn(), onToggleMasterMute: vi.fn(),
    onPlayStop: vi.fn(), onChangeCountInBars: vi.fn(), onSelectInputDevice: vi.fn(),
    onRefreshInputDevices: vi.fn(), onToggleMonitor: vi.fn(), onSelectMidiInput: vi.fn(),
    onRefreshMidiInputs: vi.fn(), onToggleRecord: vi.fn(), onPauseResume: vi.fn(),
    onToggleLoop: vi.fn(), onClearLoop: vi.fn(), onSetLoop: vi.fn(), onToggleMetronome: vi.fn(),
    onChangeMasterVolume: vi.fn(), onChangeSwing: vi.fn(), onChangeBpm: vi.fn(),
    onChangeTimeSignature: vi.fn(), onSeekBeat: vi.fn(), onSelectMarkerBar: vi.fn(),
    onClearAllMarkers: vi.fn(), onToggleFollowPlayhead: vi.fn(), onToggleAutomationWrite: vi.fn(),
  };
  const props: ComponentProps<typeof TransportBar> = {
    state: "stopped", positionBeats: 0, totalBeats: 32, beatsPerBar: 4, bpm: 120,
    timeSignature: [4, 4], loopEnabled: false, loopRegion: [0, 8], metronomeEnabled: false,
    metronomeVolume: 0.5, masterVolume: 0.8, masterVolumeAutomated: false,
    masterPan: 0, masterPanAutomated: false, masterMuted: false, swing: 0,
    level: { l: 0.1, r: 0.2 }, recording: false, recordArmed: false,
    recordElapsedMs: 0, countingIn: false, countInText: "", countInBars: 0,
    inputLevel: 0, inputDevices: [], activeInputDevice: null, monitorEnabled: false,
    monitorActive: false, midiInputs: [], activeMidiInput: null, midiActive: false,
    markers: [], followPlayhead: true, automationWrite: false,
    ...callbacks, ...overrides,
  };
  render(() => <TransportBar {...props} />);
  return callbacks;
}

describe("TransportBar", () => {
  it("opens the precise BPM dialog after its context menu closes", async () => {
    renderTransport();
    render(() => <><ContextMenuHost /><ChoiceDialogHost /></>);
    await fireEvent.contextMenu(screen.getByText("120"));
    const item = await screen.findByRole("menuitem", { name: "Type a precise BPM…" });
    await fireEvent.pointerDown(item, { button: 0 });
    await fireEvent.click(item);
    expect(await screen.findByRole("dialog", { name: "Set tempo" })).toBeTruthy();
    expect(screen.getByRole("spinbutton", { name: "BPM" })).toBeTruthy();
  });
  it("uses a single quiet icon row while preserving transport actions", async () => {
    const callbacks = renderTransport();
    const bar = screen.getByTestId("transport-bar");

    expect(bar.className).toContain("h-10");
    expect(bar.textContent).not.toMatch(/Play|Metro|Options|STOPPED/i);
    expect(screen.getByRole("button", { name: "Pause" }).hasAttribute("disabled")).toBe(true);

    await fireEvent.click(screen.getByRole("button", { name: "Play" }));
    await fireEvent.click(screen.getByRole("button", { name: "start recording" }));
    await fireEvent.click(screen.getByRole("button", { name: "Loop 1–2" }));
    await fireEvent.click(screen.getByRole("button", { name: "Metronome" }));

    expect(callbacks.onPlayStop).toHaveBeenCalledOnce();
    expect(callbacks.onToggleRecord).toHaveBeenCalledOnce();
    expect(callbacks.onToggleLoop).toHaveBeenCalledOnce();
    expect(callbacks.onToggleMetronome).toHaveBeenCalledOnce();
  });

  it("keeps recording and count-in state visible without adding control labels", () => {
    renderTransport({ recording: true, recordArmed: true, recordElapsedMs: 65_000 });
    expect(screen.getByRole("button", { name: "stop recording" }).textContent).toContain("1:05");
  });

  it("refreshes recording inputs from the icon context menu", async () => {
    const callbacks = renderTransport();
    await fireEvent.contextMenu(screen.getByRole("button", { name: "start recording" }));
    expect(callbacks.onRefreshInputDevices).toHaveBeenCalledOnce();
    expect(callbacks.onRefreshMidiInputs).toHaveBeenCalledOnce();
  });
});

it("exposes the playback target without starting playback when it changes", async () => {
  const choose = vi.fn();
  const callbacks = renderTransport({ playbackTargetKind: "phrase", playbackTargetName: "Bass idea", phraseTargetAvailable: true, onChoosePlaybackTarget: choose });
  expect(screen.getByRole("group", { name: "Playback target: Bass idea" })).toBeTruthy();
  expect(screen.getByRole("group", { name: "Playback target: Bass idea" }).textContent).toContain("Phrase · Bass idea");
  expect(screen.getByRole("button", { name: "Target phrase playback" }).getAttribute("aria-pressed")).toBe("true");
  await fireEvent.click(screen.getByRole("button", { name: "Target song playback" }));
  expect(choose).toHaveBeenCalledWith("song");
  expect(callbacks.onPlayStop).not.toHaveBeenCalled();
});
