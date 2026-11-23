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
  it("opens the time signatures as a menu that stays open until a pick", async () => {
    const callbacks = renderTransport();
    render(() => <ContextMenuHost />);
    await fireEvent.click(screen.getByTitle("time signature"));
    const menu = await screen.findByRole("menu");
    await fireEvent.mouseLeave(menu);
    await fireEvent.pointerLeave(menu);
    expect(screen.getByRole("menu")).toBe(menu);
    expect(screen.getByRole("menuitem", { name: /4\/4/ }).textContent).toContain("✓");
    await fireEvent.click(screen.getByRole("menuitem", { name: /^3\/4/ }));
    expect(callbacks.onChangeTimeSignature).toHaveBeenCalledWith([3, 4]);
    expect(screen.queryByRole("menu")).toBeNull();
  });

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

  it("clears all markers at once without asking, because undo restores them", async () => {
    const nativeConfirm = vi.fn(() => false);
    vi.stubGlobal("confirm", nativeConfirm);
    const callbacks = renderTransport({ markers: [{ id: 1, bar: 0, name: "Intro" }, { id: 2, bar: 8, name: "Drop" }] });
    await fireEvent.click(screen.getByRole("button", { name: "Markers" }));
    await fireEvent.click(screen.getByRole("button", { name: "Clear all markers" }));
    expect(nativeConfirm).not.toHaveBeenCalled();
    expect(callbacks.onClearAllMarkers).toHaveBeenCalledOnce();
    expect(screen.queryByRole("button", { name: "Clear all markers" })).toBeNull();
    vi.unstubAllGlobals();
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
  expect(screen.getByRole("group", { name: "Playback target: Bass idea" }).textContent).toBe("PlaysSongBass idea");
  expect(screen.getByRole("button", { name: "Target phrase playback" }).getAttribute("aria-pressed")).toBe("true");
  await fireEvent.click(screen.getByRole("button", { name: "Target song playback" }));
  expect(choose).toHaveBeenCalledWith("song");
  expect(callbacks.onPlayStop).not.toHaveBeenCalled();
});

describe("transport state that changes what you hear", () => {
  it("shows an Auto chip while automation write is armed, and a click turns it off", async () => {
    const callbacks = renderTransport({ automationWrite: true });
    const chip = screen.getByRole("button", { name: "Automation write" });
    expect(chip.textContent).toBe("Auto");
    expect(chip.getAttribute("aria-pressed")).toBe("true");
    expect(chip.getAttribute("data-tone")).toBe("record");
    await fireEvent.click(chip);
    expect(callbacks.onToggleAutomationWrite).toHaveBeenCalledOnce();
  });

  it("shows no Auto chip while automation write is off", () => {
    renderTransport({ automationWrite: false });
    expect(screen.queryByRole("button", { name: "Automation write" })).toBeNull();
  });

  it("does not paint the options button in the record colour when follow is off", () => {
    renderTransport({ followPlayhead: false, automationWrite: false });
    expect(screen.getByRole("button", { name: "transport options" }).innerHTML).not.toContain("color-record");
  });

  it("shows a Master muted pill that unmutes on click", async () => {
    const callbacks = renderTransport({ masterMuted: true });
    const pill = screen.getByRole("button", { name: "Master muted" });
    expect(pill.textContent).toMatch(/master muted/i);
    await fireEvent.click(pill);
    expect(callbacks.onToggleMasterMute).toHaveBeenCalledOnce();
  });

  it("shows no Master muted pill while the master plays", () => {
    renderTransport({ masterMuted: false });
    expect(screen.queryByRole("button", { name: "Master muted" })).toBeNull();
  });
});

describe("transport details", () => {
  it("names the record button for what a click does during the count-in", () => {
    renderTransport({ countingIn: true, countInText: "1.2", recordArmed: true });
    expect(screen.getByRole("button", { name: "Cancel count-in" })).toBeTruthy();
  });

  it("selects the whole tempo when its field opens, so typing replaces it", async () => {
    renderTransport({ bpm: 128 });
    await fireEvent.click(screen.getByText("128"));
    const field = await screen.findByRole("spinbutton", { name: "Tempo in BPM" });
    await vi.waitFor(() => expect(document.activeElement).toBe(field));
    const input = field as HTMLInputElement;
    expect([input.selectionStart, input.selectionEnd]).toEqual([0, 3]);
  });

  it("says the allowed range when the typed tempo is out of range, and keeps the field open", async () => {
    const callbacks = renderTransport({ bpm: 120 });
    await fireEvent.click(screen.getByText("120"));
    const field = await screen.findByRole("spinbutton", { name: "Tempo in BPM" });
    await fireEvent.input(field, { target: { value: "500" } });
    await fireEvent.keyDown(field, { key: "Enter" });
    expect(callbacks.onChangeBpm).not.toHaveBeenCalled();
    expect(screen.getByRole("spinbutton", { name: "Tempo in BPM" })).toBeTruthy();
    expect(screen.getByText("20 to 300 BPM")).toBeTruthy();
  });

  it("shows the song length, not the position of its end", () => {
    renderTransport({ totalBeats: 32, beatsPerBar: 4 });
    const length = screen.getByLabelText("Song length");
    expect(length.textContent).toBe("8 bars");
  });

  it("says in words which thing the length measures", () => {
    renderTransport({ totalBeats: 8, beatsPerBar: 4, playbackTargetKind: "phrase", playbackTargetName: "Hook", phraseTargetAvailable: true, onChoosePlaybackTarget: vi.fn() });
    expect(screen.getByLabelText("Phrase length").parentElement!.textContent).toContain("2 bars· phrase");
  });

  it("names the phrase the switch would play while the song plays", () => {
    renderTransport({ playbackTargetKind: "song", playbackTargetName: "Copper Sunrise", phraseTargetName: "Phrase 3", phraseTargetAvailable: true, onChoosePlaybackTarget: vi.fn() });
    expect(screen.getByRole("button", { name: "Target phrase playback" }).textContent).toBe("Phrase 3");
    expect(screen.getByRole("button", { name: "Target song playback" }).getAttribute("aria-pressed")).toBe("true");
  });

  it("calls the length a phrase length while the phrase is the playback target", () => {
    renderTransport({ totalBeats: 8, beatsPerBar: 4, playbackTargetKind: "phrase", playbackTargetName: "Hook", phraseTargetAvailable: true, onChoosePlaybackTarget: vi.fn() });
    expect(screen.getByLabelText("Phrase length").textContent).toBe("2 bars");
  });
});

describe("TransportBar at a narrow window", () => {
  afterEach(() => { Object.defineProperty(window, "innerWidth", { configurable: true, value: 1024 }); });
  const setWidth = (width: number) => Object.defineProperty(window, "innerWidth", { configurable: true, value: width });
  const hidden = (element: Element) => element.closest(".hidden") != null;

  it("hides the loudness number first and keeps the song length, the tempo and Check when the window narrows", async () => {
    setWidth(1200);
    renderTransport({ onToggleMixCheck: () => {} });
    const loudness = () => screen.getByRole("meter", { name: "Momentary loudness" });
    expect(hidden(loudness())).toBe(false);
    setWidth(860);
    await fireEvent(window, new Event("resize"));
    expect(hidden(loudness())).toBe(true);
    expect(hidden(screen.getByLabelText("Song length"))).toBe(false);
    expect(hidden(screen.getByRole("button", { name: "Mix check" }))).toBe(false);
  });

  it("keeps the song length on one line", () => {
    renderTransport();
    expect(screen.getByLabelText("Song length").classList.contains("whitespace-nowrap")).toBe(true);
  });
});
