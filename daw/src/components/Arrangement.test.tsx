// @vitest-environment jsdom
import { createSignal } from "solid-js";
import { cleanup, fireEvent, render } from "@solidjs/testing-library";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { Session } from "../types";
import { closeContextMenu, contextMenu } from "../contextMenu";
import Arrangement from "./Arrangement";

type ArrangementProps = Parameters<typeof Arrangement>[0];

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  Reflect.deleteProperty(document, "elementFromPoint");
});

beforeEach(() => {
  vi.stubGlobal("requestAnimationFrame", (callback: FrameRequestCallback) => {
    callback(0);
    return 1;
  });
  vi.stubGlobal("cancelAnimationFrame", vi.fn());
});

function pointerEvent(type: "pointerdown" | "pointermove" | "pointerup", clientX: number, clientY: number) {
  const event = new MouseEvent(type, { bubbles: true, cancelable: true, button: 0, clientX, clientY });
  Object.defineProperty(event, "pointerId", { value: 7 });
  return event;
}

function renderArrangement(initialPixels = 64, initialSession?: Session, reveal?: number) {
  const calls = { zoom: vi.fn(), zoomOut: vi.fn(), openClip: vi.fn(), volume: vi.fn(), pan: vi.fn(), placePhrase: vi.fn() };
  let scroll: HTMLDivElement | undefined;
  const session: Session = {
    bpm: 120,
    time_signature: [4, 4],
    tracks: [{
      id: 1,
      name: "Lead",
      instrument: "sine(0.4)",
      clips: [{ id: 9, start_bars: 0, length_bars: 2, notes: [] }],
    }],
  };
  const [sessionState, setSessionState] = createSignal(initialSession ?? session);
  const updateTrack = (id: number, patch: { volume?: number; pan?: number }) => {
    setSessionState((current) => ({
      ...current,
      tracks: current.tracks.map((track) => track.id === id ? { ...track, ...patch } : track),
    }));
  };
  const base: Omit<ArrangementProps, "session" | "pixelsPerBeat" | "onZoomBy" | "onOpenClip" | "registerScrollEl"> = {
    positionBeats: 0,
    isPlaying: false,
    trackLevel: () => 0,
    selectedClipIds: new Set(),
    selectedTrackIds: new Set(),
    loopRegion: null,
    loopEnabled: false,
    onSelectClip: vi.fn(),
    onToggleClipMute: vi.fn(),
    onToggleClipLoop: vi.fn(),
    onClipContextMenu: vi.fn(),
    onLaneContextMenu: vi.fn(),
    onSeekBeat: vi.fn(),
    onSetLoop: vi.fn(),
    onInsertTime: vi.fn(),
    onDuplicateTime: vi.fn(),
    onDeleteTime: vi.fn(),
    onSelectClipsInRegion: vi.fn(),
    markers: [],
    onAddMarker: vi.fn(),
    onRenameMarker: vi.fn(),
    onDeleteMarker: vi.fn(),
    onMoveMarker: vi.fn(),
    onChangeMarkerColor: vi.fn(),
    tempoChanges: [],
    baseBpm: 120,
    onAddTempoChange: vi.fn(),
    onEditTempoChange: vi.fn(),
    onDeleteTempoChange: vi.fn(),
    onMoveTempoChange: vi.fn(),
    sections: [],
    onOpenSections: vi.fn(),
    onAddTrack: vi.fn(),
    onAddSampleTrack: vi.fn(),
    onRenameTrack: vi.fn(),
    onChangeInstrument: vi.fn(),
    onToggleMute: vi.fn(),
    onToggleSolo: vi.fn(),
    onOpenLibrary: vi.fn(),
    onLoadSample: vi.fn(),
    onAddAudioClip: vi.fn(),
    armedTrackId: null,
    onToggleRecordArm: vi.fn(),
    onOpenEffectRack: vi.fn(),
    onChangeVolume: (id, volume) => { calls.volume(id, volume); updateTrack(id, { volume }); },
    onChangePan: (id, pan) => { calls.pan(id, pan); updateTrack(id, { pan }); },
    onChangeTranspose: vi.fn(),
    onChangeTrackColor: vi.fn(),
    onSelectTrack: vi.fn(),
    onRemoveSelectedTracks: vi.fn(),
    onDuplicateSelectedTracks: vi.fn(),
    onToggleTrackCollapse: vi.fn(),
    onResizeTrack: vi.fn(),
    onToggleTrackLock: vi.fn(),
    onMoveTrack: vi.fn(),
    onDuplicateTrack: vi.fn(),
    onInsertTrack: vi.fn(),
    onIsolateTrack: vi.fn(),
    onBounceTrack: vi.fn(),
    onRemoveTrack: vi.fn(),
    onGroupTrack: vi.fn(),
    onRemoveFromGroup: vi.fn(),
    onUngroup: vi.fn(),
    onAddTrackToGroup: vi.fn(),
    onSetAllCollapsed: vi.fn(),
    hideMutedTracks: false,
    onToggleHideMutedTracks: vi.fn(),
    onChangeAutomation: vi.fn(),
    onSetAutomationView: vi.fn(),
    onChangeTrackDelay: vi.fn(),
    onChangeTrackSwing: vi.fn(),
    sessionSwing: 0,
    followPlayhead: false,
    onDropInstrument: vi.fn(),
    onDropEffect: vi.fn(),
    onDropEffectChain: vi.fn(),
    onSaveTrackInstrumentAsPreset: vi.fn(),
    onSaveTrackChainAsPreset: vi.fn(),
    userEffectChains: [],
    onAppendEffectChain: vi.fn(),
    onResetTrack: vi.fn(),
    onToggleSoloDefeat: vi.fn(),
    onToggleFxBypass: vi.fn(),
    onToggleDrumView: vi.fn(),
    onSelectAllClipsOnTrack: vi.fn(),
    onUnmuteAllClipsOnTrack: vi.fn(),
    onClearAllClipsOnTrack: vi.fn(),
    onDuplicateTrackAsTemplate: vi.fn(),
    onChangeTrackNotes: vi.fn(),
    onChangeTrackIcon: vi.fn(),
    onDropPattern: vi.fn(),
    bpm: 120,
    onCreateClipAt: vi.fn(),
    clipSnapBars: 0.25,
    onChangeSnap: vi.fn(),
    clipDragDeltaBars: null,
    clipDragLaneMoves: null,
    onClipMoveStart: vi.fn(),
    onClipMoveMove: vi.fn(),
    onClipMoveEnd: vi.fn(),
    onResizeClip: vi.fn(),
    onResizeClipLeft: vi.fn(),
    onPlacePhrase: calls.placePhrase,
  };
  const [pixels, setPixels] = createSignal(initialPixels);
  const rendered = render(() => (
    <Arrangement
      revealedTrackId={reveal}
      {...base}
      session={sessionState()}
      pixelsPerBeat={pixels()}
      onZoomBy={(factor) => {
        calls.zoom(factor);
        setPixels((value) => value * factor);
      }}
      onZoomOut={calls.zoomOut}
      onOpenClip={calls.openClip}
      registerScrollEl={(element) => { if (element) scroll = element; }}
    />
  ));
  return { ...rendered, calls, props: base, scroll: () => scroll!, session: sessionState };
}

describe("Arrangement semantic timeline zoom", () => {
  it("reveals a destination inside a collapsed folder without changing its state", () => {
    const source: Session = { bpm: 120, time_signature: [4, 4], tracks: [
      { id: 1, name: "Folder", is_group: true, collapsed: true, instrument: "", clips: [] },
      { id: 2, name: "Hidden melody", group_id: 1, instrument: "sine(@pitch)", clips: [
        { id: 8, name: "Destination", start_bars: 2, length_bars: 1, notes: [] },
      ] },
    ] };
    const view = renderArrangement(64, source, 2);
    expect(view.getByRole("group", { name: "Destination clip" })).toBeTruthy();
    expect(view.session()).toBe(source);
    expect(source.tracks[0].collapsed).toBe(true);
  });
  it("labels a lane from its referenced shared phrase sounds", () => {
    const shared: Session = {
      bpm: 120,
      time_signature: [4, 4],
      instruments: [
        { id: 3, name: "Sub", expression: "sine(@pitch)", kind: "melodic" },
        { id: 4, name: "Bell", expression: "fm(@pitch)", kind: "melodic" },
      ],
      patterns: [
        { id: 20, notes: [], length_beats: 4, instrument_id: 3 },
        { id: 21, notes: [], length_beats: 4, instrument_id: 4 },
      ],
      tracks: [{
        id: 1,
        name: "Lead",
        instrument: "saw(@pitch)",
        clips: [{ id: 9, start_bars: 0, length_bars: 1, notes: [], pattern_id: 20 }],
      }],
    };
    const single = renderArrangement(64, shared);
    expect(single.container.textContent).toContain("Sub");
    single.unmount();
    shared.tracks[0].clips.push({ id: 10, start_bars: 1, length_bars: 1, notes: [], pattern_id: 21 });
    const mixed = renderArrangement(64, shared);
    expect(mixed.container.textContent).toContain("2 sounds");
  });

  it("places a phrase drop on a new lane from the blank arrangement row", () => {
    const { container, calls } = renderArrangement(32);
    const blank = container.querySelector<HTMLElement>("button[aria-label='Add track'] + div")!;
    vi.spyOn(blank, "getBoundingClientRect").mockReturnValue({ left: 208, top: 0, right: 1232, bottom: 88, width: 1024, height: 88, x: 208, y: 0, toJSON: () => ({}) });
    const event = new MouseEvent("drop", { bubbles: true, cancelable: true, clientX: 400 });
    Object.defineProperty(event, "dataTransfer", { value: { types: ["application/x-lovelace-phrase"], getData: () => "31" } });
    blank.dispatchEvent(event);
    expect(calls.placePhrase).toHaveBeenCalledWith(31, undefined, 1.5);
  });

  it("anchors Ctrl-wheel zoom at the beat under the pointer", () => {
    const { calls, scroll } = renderArrangement(64);
    const viewport = scroll();
    Object.defineProperty(viewport, "getBoundingClientRect", {
      value: () => ({ left: 10, top: 0, right: 810, bottom: 500, width: 800, height: 500 }),
    });
    viewport.scrollLeft = 100;

    viewport.dispatchEvent(new WheelEvent("wheel", {
      bubbles: true, cancelable: true, ctrlKey: true, deltaY: -100, clientX: 318,
    }));

    const factor = Math.exp(0.8);
    expect(calls.zoom).toHaveBeenCalledWith(factor);
    // x=100 after the sticky 208px header, so the original beat is 200/64.
    expect(viewport.scrollLeft).toBeCloseTo((200 / 64) * (64 * factor) - 100);
  });

  it("opens a clip on a further Ctrl-wheel zoom once timeline zoom is dense", () => {
    const { container, calls } = renderArrangement(128);
    container.querySelector<HTMLElement>("[data-clip-id='9']")!.dispatchEvent(
      new WheelEvent("wheel", {
        bubbles: true, cancelable: true, ctrlKey: true, deltaY: -1, clientX: 250,
      }),
    );

    expect(calls.openClip).toHaveBeenCalledWith(9);
    expect(calls.zoom).not.toHaveBeenCalled();
  });

  it("hands a further zoom-out to workspace navigation at the timeline minimum", () => {
    const { calls, scroll } = renderArrangement(16);
    scroll().dispatchEvent(new WheelEvent("wheel", { bubbles: true, cancelable: true, ctrlKey: true, deltaY: 100, clientX: 300 }));
    expect(calls.zoomOut).toHaveBeenCalledWith(Math.exp(-0.8));
    expect(calls.zoom).not.toHaveBeenCalled();
  });

  it("opens the pinched clip through WKWebView gesture events at dense zoom", () => {
    const { container, calls, scroll } = renderArrangement(128);
    const clip = container.querySelector<HTMLElement>("[data-clip-id='9']")!;
    Object.defineProperty(document, "elementFromPoint", { configurable: true, value: () => clip });
    const gesture = (type: "gesturestart" | "gesturechange", scale: number) => {
      const event = new Event(type, { bubbles: true, cancelable: true });
      Object.defineProperties(event, {
        clientX: { value: 250 }, clientY: { value: 80 }, scale: { value: scale },
      });
      return event;
    };

    scroll().dispatchEvent(gesture("gesturestart", 1));
    scroll().dispatchEvent(gesture("gesturechange", 1.1));

    expect(calls.openClip).toHaveBeenCalledWith(9);
    expect(calls.zoom).not.toHaveBeenCalled();
  });

  it("keeps the mix pad mounted through immutable track updates during one drag", () => {
    const { container, calls, session } = renderArrangement();
    const pad = container.querySelector<HTMLElement>("[aria-label='Mix position for Lead'] > div")!;
    Object.defineProperty(pad, "getBoundingClientRect", {
      value: () => ({ left: 0, top: 0, right: 100, bottom: 20, width: 100, height: 20 }),
    });

    pad.dispatchEvent(pointerEvent("pointerdown", 100, 100));
    window.dispatchEvent(pointerEvent("pointermove", 120, 100));
    expect(calls.pan).toHaveBeenLastCalledWith(1, 0.5);
    expect(session().tracks[0]?.pan).toBe(0.5);
    expect(container.querySelector("[aria-label='Mix position for Lead'] > div")).toBe(pad);

    window.dispatchEvent(pointerEvent("pointermove", 140, 90));
    expect(calls.pan).toHaveBeenLastCalledWith(1, 1);
    expect(calls.volume).toHaveBeenCalledTimes(2);
    expect(container.querySelector("[aria-label='Mix position for Lead'] > div")).toBe(pad);
    window.dispatchEvent(pointerEvent("pointerup", 140, 90));
  });
});

describe("Arrangement track removal", () => {
  function chooseMenuItem(label: string) {
    const item = contextMenu()?.items.find((entry) => entry.type === "item" && entry.label === label);
    if (item?.type !== "item") throw new Error(`No menu item "${label}"`);
    closeContextMenu();
    item.onSelect();
  }

  function stubNativeConfirm() {
    const nativeConfirm = vi.fn(() => false);
    vi.stubGlobal("confirm", nativeConfirm);
    return nativeConfirm;
  }

  it("removes a track at once, because undo restores it", async () => {
    const nativeConfirm = stubNativeConfirm();
    const view = renderArrangement();
    await fireEvent.click(view.getByRole("button", { name: "track actions for Lead" }));
    chooseMenuItem("Remove track");
    expect(nativeConfirm).not.toHaveBeenCalled();
    expect(view.props.onRemoveTrack).toHaveBeenCalledWith(1);
  });

  it("clears a track's clips at once, because undo restores them", async () => {
    const nativeConfirm = stubNativeConfirm();
    const view = renderArrangement();
    await fireEvent.click(view.getByRole("button", { name: "track actions for Lead" }));
    chooseMenuItem("Clear 1 clip");
    expect(nativeConfirm).not.toHaveBeenCalled();
    expect(view.props.onClearAllClipsOnTrack).toHaveBeenCalledWith(1);
  });

  it("deletes a group at once, because undo restores it", async () => {
    const nativeConfirm = stubNativeConfirm();
    const view = renderArrangement(64, { bpm: 120, time_signature: [4, 4], tracks: [
      { id: 1, name: "Drums", is_group: true, instrument: "", clips: [] },
      { id: 2, name: "Kick", group_id: 1, instrument: "sine(@pitch)", clips: [] },
    ] });
    await fireEvent.contextMenu(view.getByRole("button", { name: "Mute group Drums" }));
    chooseMenuItem("Delete group");
    expect(nativeConfirm).not.toHaveBeenCalled();
    expect(view.props.onRemoveTrack).toHaveBeenCalledWith(1);
  });
});
