// @vitest-environment jsdom
import { createSignal } from "solid-js";
import { cleanup, fireEvent, render, screen, within } from "@solidjs/testing-library";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { Clip } from "../types";
import type { MidiEvent } from "../midiInput";
import PianoRoll from "./PianoRoll";
import { contextMenu } from "../contextMenu";
import { createDocumentHistory } from "../history";
import { dismissToast, toastList } from "../toasts";

const previews = vi.hoisted(() => [] as Array<{ setSounding: ReturnType<typeof vi.fn> }>);
vi.mock("../preview", () => ({
  createTrackPreview: () => {
    const preview = {
      setTrack: vi.fn(),
      setSounding: vi.fn(),
      setBend: vi.fn(),
      stopAll: vi.fn(),
      dispose: vi.fn(),
    };
    previews.push(preview);
    return preview;
  },
}));
/** Pitches the roll's preview was last asked to sound. */
const lastSoundedPitches = () => {
  const calls = previews[previews.length - 1]!.setSounding.mock.calls;
  return [...(calls[calls.length - 1]![0] as Map<number, unknown>).keys()];
};

function pointerEvent(
  type: "pointerdown" | "pointermove" | "pointerup",
  init: { clientX: number; clientY: number; pointerId?: number; button?: number; shiftKey?: boolean; altKey?: boolean },
) {
  const event = new MouseEvent(type, {
    bubbles: true,
    cancelable: true,
    button: init.button ?? 0,
    clientX: init.clientX,
    clientY: init.clientY,
    shiftKey: init.shiftKey,
    altKey: init.altKey,
  });
  Object.defineProperty(event, "pointerId", { value: init.pointerId ?? 7 });
  return event;
}

function gestureDrop(gesture: "vibrato" | "tremolo" | "rise" | "fall") {
  const event = new Event("drop", { bubbles: true, cancelable: true });
  Object.defineProperty(event, "dataTransfer", {
    value: {
      types: ["application/x-lovelace-note-gesture"],
      getData: (type: string) => type === "application/x-lovelace-note-gesture" ? gesture : "",
      dropEffect: "none",
    },
  });
  return event;
}

function renderRoll(initial: Clip, options: {
  phraseMode?: boolean;
  onChangePhraseLength?: (bars: number) => void;
  onSeekBeat?: (beat: number) => void;
  onAudition?: () => void;
  onBeginNoteEdit?: () => void;
  onOpenUndoStep?: () => void;
  onCloseUndoStep?: () => void;
  scaleName?: string;
  chordName?: string;
  onChangeScale?: (rootPc: number, scaleName: string) => void;
  onChangeChord?: (chordName: string) => void;
  onZoomBy?: (factor: number) => void;
  drumView?: boolean;
  onRegisterMidi?: (handler: ((ev: MidiEvent) => void) | null) => void;
  playheadBeats?: number;
  onDropInstrument?: (expression: string) => void;
  onOpenMotion?: () => void;
  onOpenSound?: () => void;
  onOpenSoundEffects?: () => void;
  onOpenLaneEffects?: () => void;
  instrument?: string | (() => string);
  soundName?: string;
  soundUsageCount?: number;
  onTweakInstrument?: (expression: string) => void;
  onMakeSoundPrivate?: () => void;
} = {}) {
  const [clip, setClip] = createSignal(initial);
  const rendered = render(() => (
    <PianoRoll
      phraseMode={options.phraseMode}
      onChangePhraseLength={options.onChangePhraseLength}
      onAudition={options.onAudition}
      onBeginNoteEdit={options.onBeginNoteEdit}
      onOpenUndoStep={options.onOpenUndoStep}
      onCloseUndoStep={options.onCloseUndoStep}
      clip={clip()}
      beatsPerBar={4}
      pixelsPerBeat={100}
      trackColor="#d99a5e"
      ghostNotes={[]}
      gridSubdivisions={4}
      scaleRootPc={0}
      scaleName={options.scaleName ?? "Chromatic"}
      chordName={options.chordName ?? "—"}
      playheadBeats={options.playheadBeats ?? 0}
      isPlaying={false}
      onChangeGrid={() => {}}
      onChangeScale={options.onChangeScale ?? (() => {})}
      onChangeChord={options.onChangeChord ?? (() => {})}
      onZoomBy={options.onZoomBy}
      drumView={options.drumView}
      onRegisterMidi={options.onRegisterMidi}
      onChange={(next) =>
        setClip((prev) => (typeof next === "function" ? next(prev) : next))
      }
      onSeekBeat={options.onSeekBeat ?? (() => {})}
      onClose={() => {}}
      onDropInstrument={options.onDropInstrument}
      onOpenMotion={options.onOpenMotion}
      onOpenSound={options.onOpenSound}
      onOpenSoundEffects={options.onOpenSoundEffects}
      onOpenLaneEffects={options.onOpenLaneEffects}
      instrument={typeof options.instrument === "function" ? options.instrument() : options.instrument}
      soundName={options.soundName}
      soundUsageCount={options.soundUsageCount}
      onTweakInstrument={options.onTweakInstrument}
      onMakeSoundPrivate={options.onMakeSoundPrivate}
    />
  ));
  return { ...rendered, clip, setClip };
}

function assetDrop(mime: string, value: string) {
  const event = new Event("drop", { bubbles: true, cancelable: true });
  Object.defineProperty(event, "dataTransfer", {
    value: {
      types: [mime],
      getData: (type: string) => type === mime ? value : "",
      dropEffect: "none",
    },
  });
  return event;
}

describe("PianoRoll pointer gestures", () => {
  beforeEach(() => {
    vi.stubGlobal("requestAnimationFrame", (callback: FrameRequestCallback) => {
      callback(0);
      return 1;
    });
    vi.stubGlobal("matchMedia", () => ({ matches: true }));
  });

  afterEach(() => {
    cleanup();
    vi.unstubAllGlobals();
    Reflect.deleteProperty(document, "elementFromPoint");
  });

  it("dismisses expanded note with an outside right-click without erasing notes", () => {
    const { container, clip } = renderRoll({ id: 1, start_bars: 0, length_bars: 4, notes: [
      { pitch: 60, start_beats: 0, length_beats: 1, velocity: .8 },
      { pitch: 64, start_beats: 1, length_beats: 1, velocity: .8 },
    ] });
    fireEvent.dblClick(container.querySelector('[data-note-index="0"]')!);
    expect(container.querySelector("[data-note-detail]")).toBeTruthy();
    const other = container.querySelector('[data-note-index="1"]')!;
    other.dispatchEvent(pointerEvent("pointerdown", { clientX: 120, clientY: 100, button: 2 }));
    fireEvent.contextMenu(other);
    expect(container.querySelector("[data-note-detail]")).toBeNull();
    expect(clip().notes).toHaveLength(2);
    expect(container.querySelectorAll("[data-note-index].ring-2")).toHaveLength(0);
  });

  it("consumes the first outside left press and allows the next press to create a note", () => {
    const { container, clip } = renderRoll({ id: 1, start_bars: 0, length_bars: 4, notes: [
      { pitch: 60, start_beats: 0, length_beats: 1, velocity: .8 },
    ] });
    fireEvent.dblClick(container.querySelector('[data-note-index="0"]')!);
    const grid = container.querySelector("[data-grid]")!;
    grid.dispatchEvent(pointerEvent("pointerdown", { clientX: 200, clientY: 100 }));
    window.dispatchEvent(pointerEvent("pointerup", { clientX: 200, clientY: 100 }));
    expect(container.querySelector("[data-note-detail]")).toBeNull();
    expect(clip().notes).toHaveLength(1);
    grid.dispatchEvent(pointerEvent("pointerdown", { clientX: 200, clientY: 100 }));
    window.dispatchEvent(pointerEvent("pointerup", { clientX: 200, clientY: 100 }));
    expect(clip().notes).toHaveLength(2);
  });

  it("opens an expression-only menu and removes vibrato without changing the note or bend", () => {
    const begin = vi.fn();
    const bend = { from: 0, to: 2, curve: "linear" as const };
    const { clip } = renderRoll({ id: 1, start_bars: 0, length_bars: 4, notes: [
      { pitch: 72, start_beats: 1, length_beats: 2, velocity: .8, expression: {
        bend, vibrato: { rate: { kind: "hz", value: 6 }, depth: { from: 0, to: 30, curve: "linear" } },
      } },
    ] }, { onBeginNoteEdit: begin });
    fireEvent.contextMenu(screen.getByRole("button", { name: "Carry vibrato from C5" }));
    const items = contextMenu()!.items;
    expect(items.some((item) => item.type === "item" && item.label === "Delete note")).toBe(false);
    const remove = items.find((item) => item.type === "item" && item.label === "Remove vibrato");
    if (remove?.type !== "item") throw new Error("Missing vibrato menu");
    remove.onSelect();
    expect(begin).toHaveBeenCalledOnce();
    expect(clip().notes).toEqual([{ pitch: 72, start_beats: 1, length_beats: 2, velocity: .8, expression: { bend } }]);
  });

  it("copies motion only onto the drop target, previews then commits once", () => {
    const begin = vi.fn();
    const vibrato = { rate: { kind: "hz" as const, value: 5.7 }, depth: { from: 3, to: 42, curve: "linear" as const } };
    const { container, clip } = renderRoll({ id: 1, start_bars: 0, length_bars: 4, notes: [
      { pitch: 72, start_beats: 0, length_beats: 4, velocity: .8, expression: { vibrato } },
      { pitch: 67, start_beats: 0, length_beats: 2, velocity: .6 },
      { pitch: 60, start_beats: 0, length_beats: 3, velocity: .5 },
    ] }, { onBeginNoteEdit: begin });
    container.querySelectorAll<HTMLElement>("[data-note-index]").forEach((note, index) => {
      note.getBoundingClientRect = () => ({ left: 10, right: 210, top: 40 + index * 40, bottom: 50 + index * 40, width: 200, height: 10, x: 10, y: 40 + index * 40, toJSON() {} });
    });
    screen.getByRole("button", { name: "Carry vibrato from C5" }).dispatchEvent(pointerEvent("pointerdown", { clientX: 20, clientY: 35 }));
    window.dispatchEvent(pointerEvent("pointermove", { clientX: 20, clientY: 125 }));
    expect(clip().notes[1].expression).toBeUndefined();
    expect(screen.queryByRole("button", { name: "Carry vibrato from G4" })).toBeNull();
    expect(screen.getByRole("button", { name: "Carry vibrato from C4" })).toBeTruthy();
    window.dispatchEvent(pointerEvent("pointerup", { clientX: 20, clientY: 125 }));
    expect(begin).toHaveBeenCalledOnce();
    expect(clip().notes[1].expression).toBeUndefined();
    expect(clip().notes[2].expression?.vibrato).toEqual(vibrato);
    expect(clip().notes[1].length_beats).toBe(2);
    expect(clip().notes[1].velocity).toBe(.6);
    screen.getByRole("button", { name: "Carry vibrato from C5" }).dispatchEvent(pointerEvent("pointerdown", { clientX: 20, clientY: 35 }));
    window.dispatchEvent(pointerEvent("pointermove", { clientX: 20, clientY: 125 }));
    fireEvent.keyDown(window, { key: "Escape" });
    window.dispatchEvent(pointerEvent("pointerup", { clientX: 20, clientY: 125 }));
    expect(begin).toHaveBeenCalledOnce();
  });

  it("offers playback and a canvas return in phrase detail", () => {
    const audition = vi.fn();
    renderRoll({ id: -2, notes: [], start_bars: 0, length_bars: 1 }, { phraseMode: true, onAudition: audition });
    fireEvent.click(screen.getByRole("button", { name: "Play phrase" }));
    expect(audition).toHaveBeenCalledOnce();
    expect(screen.getByRole("button", { name: "Back to phrase canvas" })).toBeTruthy();
  });

  it("lets an independent phrase grow without placement controls", () => {
    const { clip } = renderRoll({ id: -2, notes: [], start_bars: 0, length_bars: 1 }, { phraseMode: true });
    const length = screen.getByLabelText("Phrase length in bars");
    fireEvent.input(length, { target: { value: "4" } });
    expect(clip().length_bars).toBe(4);
    expect(screen.queryByLabelText("Clip settings")).toBeNull();
    expect(screen.queryByLabelText("Loop clip")).toBeNull();
  });

  it("sets the phrase length from a clip that repeats its phrase", () => {
    const changePhraseLength = vi.fn();
    renderRoll({ id: 1, pattern_id: 3, loop_unit_beats: 4, notes: [], start_bars: 0, length_bars: 4 }, { onChangePhraseLength: changePhraseLength });
    const length = screen.getByLabelText("Phrase length in bars") as HTMLInputElement;
    expect(Number(length.value)).toBe(1);
    fireEvent.input(length, { target: { value: "4" } });
    expect(changePhraseLength).toHaveBeenCalledWith(4);
  });

  it("shows no phrase length for a clip that plays no phrase", () => {
    renderRoll({ id: 1, notes: [], start_bars: 0, length_bars: 4 }, { onChangePhraseLength: vi.fn() });
    expect(screen.queryByLabelText("Phrase length in bars")).toBeNull();
  });

  it("resizes all selected notes from their original lengths and leaves other notes alone", () => {
    const { container, clip } = renderRoll({
      id: 1,
      start_bars: 0,
      length_bars: 2,
      notes: [
        { pitch: 60, start_beats: 1, length_beats: 1, velocity: 0.8 },
        { pitch: 62, start_beats: 2, length_beats: 2, velocity: 0.7 },
        { pitch: 64, start_beats: 3, length_beats: 1, velocity: 0.6 },
      ],
    });
    for (const pitch of ["C4", "D4"]) {
      container.querySelector<HTMLElement>(`div[title^="${pitch} · vel"]`)!
        .dispatchEvent(pointerEvent("pointerdown", { clientX: 200, clientY: 200, shiftKey: true }));
    }
    const handle = container.querySelector<HTMLElement>('div[title^="D4 · vel"] .cursor-ew-resize');
    expect(handle).not.toBeNull();
    handle!.dispatchEvent(pointerEvent("pointerdown", { clientX: 400, clientY: 200 }));

    window.dispatchEvent(pointerEvent("pointermove", { clientX: 450, clientY: 200 }));
    expect(clip().notes.map((n) => n.length_beats)).toEqual([1.5, 2.5, 1]);
    window.dispatchEvent(pointerEvent("pointermove", { clientX: 500, clientY: 200 }));
    expect(clip().notes.map((n) => n.length_beats)).toEqual([2, 3, 1]);

    window.dispatchEvent(pointerEvent("pointermove", { clientX: 250, clientY: 200 }));
    expect(clip().notes.map((n) => n.length_beats)).toEqual([0.25, 0.5, 1]);
    window.dispatchEvent(pointerEvent("pointermove", { clientX: 400, clientY: 200 }));
    expect(clip().notes).toEqual([
      { pitch: 60, start_beats: 1, length_beats: 1, velocity: 0.8 },
      { pitch: 62, start_beats: 2, length_beats: 2, velocity: 0.7 },
      { pitch: 64, start_beats: 3, length_beats: 1, velocity: 0.6 },
    ]);
    window.dispatchEvent(pointerEvent("pointerup", { clientX: 400, clientY: 200 }));
  });

  it("opens an inline semantic zoom for the selected group and edits only that group", async () => {
    const { container, clip } = renderRoll({
      id: 1,
      start_bars: 0,
      length_bars: 2,
      notes: [
        { pitch: 60, start_beats: 1, length_beats: 1, velocity: 0.8 },
        { pitch: 62, start_beats: 2, length_beats: 2, velocity: 0.7 },
        { pitch: 64, start_beats: 3, length_beats: 1, velocity: 0.6 },
      ],
    });
    for (const pitch of ["C4", "D4"]) {
      container.querySelector<HTMLElement>(`div[title^="${pitch} · vel"]`)!
        .dispatchEvent(pointerEvent("pointerdown", { clientX: 200, clientY: 200, shiftKey: true }));
    }

    await fireEvent.click(screen.getByRole("button", { name: "Open motion controls" }));
    expect(screen.getByRole("region", { name: "Note expression" })).toBeTruthy();
    const drawer = screen.getByRole("region", { name: "Note expression" });
    await fireEvent.click(within(drawer).getByRole("tab", { name: "Pitch" }));
    await fireEvent.click(within(drawer).getByRole("button", { name: "Rise" }));

    expect(clip().notes.slice(0, 2).map((note) => note.expression?.bend?.to)).toEqual([7, 7]);
    expect(clip().notes[2]).toEqual({ pitch: 64, start_beats: 3, length_beats: 1, velocity: 0.6 });
  });

  it("applies a dock gesture to the selected group only when dropped on that group", () => {
    const { container, clip } = renderRoll({
      id: 1,
      start_bars: 0,
      length_bars: 2,
      notes: [
        { pitch: 60, start_beats: 1, length_beats: 1, velocity: 0.8 },
        { pitch: 62, start_beats: 2, length_beats: 1, velocity: 0.7 },
        { pitch: 64, start_beats: 3, length_beats: 1, velocity: 0.6 },
      ],
    });
    for (const pitch of ["C4", "D4"]) {
      container.querySelector<HTMLElement>(`div[title^="${pitch} · vel"]`)!
        .dispatchEvent(pointerEvent("pointerdown", { clientX: 200, clientY: 200, shiftKey: true }));
    }

    container.querySelector<HTMLElement>('div[title^="C4 · vel"]')!.dispatchEvent(gestureDrop("rise"));
    expect(clip().notes.slice(0, 2).map((note) => note.expression?.bend?.to)).toEqual([7, 7]);
    expect(clip().notes[2]?.expression).toBeUndefined();

    container.querySelector<HTMLElement>('div[title^="E4 · vel"]')!.dispatchEvent(gestureDrop("fall"));
    expect(clip().notes.slice(0, 2).map((note) => note.expression?.bend?.to)).toEqual([7, 7]);
    expect(clip().notes[2]?.expression?.bend?.to).toBe(-7);
  });

  it("uses pointer dragging from the dock when native HTML drag events are unavailable", () => {
    const { container, clip } = renderRoll({
      id: 1, start_bars: 0, length_bars: 1,
      notes: [{ pitch: 60, start_beats: 0, length_beats: 1, velocity: 0.8 }],
    });
    const note = container.querySelector<HTMLElement>('div[title^="C4 · vel"]')!;
    Object.defineProperty(document, "elementFromPoint", {
      configurable: true,
      value: () => note,
    });
    const vibrato = screen.getByRole("button", { name: "Vibrato" });

    vibrato.dispatchEvent(pointerEvent("pointerdown", { clientX: 10, clientY: 10 }));
    vibrato.dispatchEvent(pointerEvent("pointermove", { clientX: 24, clientY: 24 }));
    expect(note.style.outline).toContain("var(--color-accent-bright)");
    vibrato.dispatchEvent(pointerEvent("pointerup", { clientX: 24, clientY: 24 }));

    expect(clip().notes[0]?.expression?.vibrato?.depth.to).toBe(30);
  });

  it("uses the dock click for the selected notes and keeps unrelated notes untouched", async () => {
    const { container, clip } = renderRoll({
      id: 1, start_bars: 0, length_bars: 2,
      notes: [
        { pitch: 60, start_beats: 1, length_beats: 1, velocity: 0.8 },
        { pitch: 62, start_beats: 2, length_beats: 1, velocity: 0.7 },
        { pitch: 64, start_beats: 3, length_beats: 1, velocity: 0.6 },
      ],
    });
    for (const pitch of ["C4", "D4"]) {
      container.querySelector<HTMLElement>(`div[title^="${pitch} · vel"]`)!
        .dispatchEvent(pointerEvent("pointerdown", { clientX: 200, clientY: 200, shiftKey: true }));
    }
    await fireEvent.click(screen.getByRole("button", { name: "Vibrato" }));
    expect(clip().notes.slice(0, 2).map((note) => note.expression?.vibrato?.depth.to)).toEqual([30, 30]);
    expect(clip().notes[2]?.expression).toBeUndefined();
  });

  it("uses the whole phrase for a dock click when no note is selected and says so", async () => {
    const { clip } = renderRoll({
      id: 1, start_bars: 0, length_bars: 1,
      notes: [
        { pitch: 60, start_beats: 0, length_beats: 1, velocity: 0.8 },
        { pitch: 64, start_beats: 1, length_beats: 1, velocity: 0.7 },
      ],
    });
    expect(screen.getByText("All 2 notes")).toBeTruthy();
    await fireEvent.click(screen.getByRole("button", { name: "Tremolo" }));
    expect(clip().notes.map((note) => note.expression?.tremolo?.depth.to)).toEqual([0.65, 0.65]);
  });

  it("preserves a selected group when opening its expression inspector", () => {
    const { container } = renderRoll({ id: 1, start_bars: 0, length_bars: 2, notes: [
      { pitch: 60, start_beats: 0, length_beats: 1, velocity: .8 },
      { pitch: 62, start_beats: 1, length_beats: 1, velocity: .8 },
      { pitch: 64, start_beats: 2, length_beats: 1, velocity: .8 },
    ] });
    for (const pitch of ["C4", "D4"]) {
      container.querySelector<HTMLElement>(`div[title^="${pitch} · vel"]`)!
        .dispatchEvent(pointerEvent("pointerdown", { clientX: 200, clientY: 200, shiftKey: true }));
    }
    fireEvent.contextMenu(container.querySelector('[data-note-index="1"]')!);
    const edit = contextMenu()!.items.find((item) => item.type === "item" && item.label === "Edit expressions for 2 notes…");
    if (edit?.type !== "item") throw new Error("Missing group expression action");
    edit.onSelect();
    expect(container.querySelectorAll("[data-note-index].ring-2")).toHaveLength(2);
    expect(screen.getByRole("dialog", { name: "Edit D4 note expression" })).toBeTruthy();
  });

  it("accepts a browser instrument drop anywhere on the focused roll", () => {
    const onDropInstrument = vi.fn();
    renderRoll(
      { id: 1, start_bars: 0, length_bars: 1, notes: [] },
      { onDropInstrument },
    );
    screen.getByRole("dialog", { name: "Piano roll" }).dispatchEvent(
      assetDrop("application/x-lovelace-instrument", 'saw(0.4)'),
    );
    expect(onDropInstrument).toHaveBeenCalledWith('saw(0.4)');
  });

  it("opens the named instrument and separates sound effects from track effects", async () => {
    const onOpenSound = vi.fn(), onOpenSoundEffects = vi.fn(), onOpenLaneEffects = vi.fn();
    renderRoll({ id: 1, start_bars: 0, length_bars: 1, notes: [] }, {
      soundName: "Warm Saw", onOpenSound, onOpenSoundEffects, onOpenLaneEffects, onTweakInstrument: vi.fn(),
    });
    await fireEvent.click(screen.getByRole("button", { name: "Shape Warm Saw" }));
    await fireEvent.click(screen.getByRole("button", { name: "Open full sound editor" }));
    await fireEvent.click(screen.getByRole("button", { name: "Edit sound effects for Warm Saw" }));
    await fireEvent.click(screen.getByRole("button", { name: "Open track effects" }));
    expect(onOpenSound).toHaveBeenCalledOnce();
    expect(onOpenSoundEffects).toHaveBeenCalledOnce();
    expect(onOpenLaneEffects).toHaveBeenCalledOnce();
    expect(screen.getByRole("button", { name: "Shape Warm Saw" })).toBeTruthy();
  });

  it("shows shared sound identity before sculpting and offers a private variation", async () => {
    const makePrivate = vi.fn();
    renderRoll({ id: 1, start_bars: 0, length_bars: 1, notes: [] }, {
      instrument: "saw(@pitch)",
      soundName: "Warm Saw",
      soundUsageCount: 3,
      onTweakInstrument: vi.fn(),
      onMakeSoundPrivate: makePrivate,
    });
    expect(screen.getByText("Shared · 3")).toBeTruthy();
    await fireEvent.click(screen.getByRole("button", { name: "Shape Warm Saw" }));
    expect(screen.getAllByText("Warm Saw").length).toBeGreaterThan(0);
    expect(screen.getByText("Changes affect 3 phrases")).toBeTruthy();
    await fireEvent.click(screen.getByRole("button", { name: "Make private variation of Warm Saw" }));
    expect(makePrivate).toHaveBeenCalledOnce();
  });

  it("changes a bare saw to sine directly and offers envelope and filter shaping in the roll", async () => {
    const [instrument, setInstrument] = createSignal("saw(@pitch)");
    const tweak = vi.fn(setInstrument);
    renderRoll({ id: 1, start_bars: 0, length_bars: 1, notes: [] }, {
      instrument, soundName: "Custom sound", soundUsageCount: 2,
      onOpenSound: vi.fn(), onTweakInstrument: tweak,
    });
    expect(screen.getByText("Shared · 2")).toBeTruthy();
    await fireEvent.click(screen.getByRole("button", { name: "Use sine waveform" }));
    expect(tweak).toHaveBeenCalledWith("sine(@pitch)");
    expect(screen.getByRole("button", { name: "Use sine waveform" }).getAttribute("aria-pressed")).toBe("true");

    await fireEvent.click(screen.getByRole("button", { name: "Shape Custom sound" }));
    expect(screen.getByRole("button", { name: "Add envelope" })).toBeTruthy();
    expect(screen.getByRole("button", { name: "Add filter" })).toBeTruthy();
    await fireEvent.click(screen.getByRole("button", { name: "Add envelope" }));
    expect(tweak).toHaveBeenCalledWith("sine(@pitch) -> adsr(0.005, 0.1, 0.7, 0.2)");
    await fireEvent.click(screen.getByRole("button", { name: "Add filter" }));
    expect(tweak).toHaveBeenCalledWith("sine(@pitch) -> lpf(4000, 0.2) -> adsr(0.005, 0.1, 0.7, 0.2)");
    expect(screen.queryByRole("button", { name: "Add envelope" })).toBeNull();
    expect(screen.queryByRole("button", { name: "Add filter" })).toBeNull();
  });

  it("keeps direct wave controls in place while switching to FM and Morph", async () => {
    const [instrument, setInstrument] = createSignal("saw(@pitch)");
    renderRoll({ id: 1, start_bars: 0, length_bars: 1, notes: [] }, {
      instrument, soundName: "Custom sound", onTweakInstrument: setInstrument,
    });
    await fireEvent.click(screen.getByRole("button", { name: "Shape Custom sound" }));
    await fireEvent.click(screen.getByRole("button", { name: "Use FM synthesis" }));
    expect(screen.getByRole("group", { name: "Waveform" })).toBeTruthy();
    await fireEvent.click(screen.getAllByRole("button", { name: "Use square waveform" })[0]!);
    expect(instrument()).toContain("fm(square(@pitch)");
    await fireEvent.click(screen.getByRole("button", { name: "Use Morph synthesis" }));
    expect(screen.getByRole("group", { name: "Waveform" })).toBeTruthy();
    await fireEvent.click(screen.getAllByRole("button", { name: "Use triangle waveform" })[0]!);
    expect(instrument()).toBe("wavetable(@pitch, 0.333)");
  });

  it("dismisses sound shaping when moving to another part of the editor", async () => {
    renderRoll({ id: 1, start_bars: 0, length_bars: 1, notes: [] }, {
      instrument: "saw(@pitch)", soundName: "Bass", onTweakInstrument: vi.fn(),
    });
    await fireEvent.click(screen.getByRole("button", { name: "Shape Bass" }));
    expect(screen.getByRole("dialog", { name: "Shape Bass" })).toBeTruthy();
    await fireEvent.pointerDown(screen.getByRole("button", { name: "Clip settings" }));
    expect(screen.queryByRole("dialog", { name: "Shape Bass" })).toBeNull();
  });

  it("keeps managed effects when shaping a phrase sound in place", async () => {
    const tweak = vi.fn();
    renderRoll({ id: 1, start_bars: 0, length_bars: 1, notes: [] }, {
      instrument: "saw(@pitch) /* lovelace:sound-effects */ -> saturate(0.4)",
      soundName: "Bass", onOpenSound: vi.fn(), onTweakInstrument: tweak,
    });
    await fireEvent.click(screen.getByRole("button", { name: "Shape Bass" }));
    await fireEvent.click(screen.getByRole("button", { name: "Add filter" }));
    expect(tweak).toHaveBeenCalledWith("saw(@pitch) -> lpf(4000, 0.2) /* lovelace:sound-effects */ -> saturate(0.4)");
  });

  it("opens track motion from the header, apart from the note effects", async () => {
    const onOpenMotion = vi.fn();
    renderRoll({ id: 1, start_bars: 0, length_bars: 1, notes: [
      { pitch: 60, start_beats: 0, length_beats: 1, velocity: 0.8 },
    ] }, { onOpenMotion });
    const effects = screen.getByRole("navigation", { name: "Note effects" });
    expect(within(effects).queryByRole("button", { name: "Track motion" })).toBeNull();
    await fireEvent.click(screen.getByRole("button", { name: "Track motion" }));
    expect(onOpenMotion).toHaveBeenCalledTimes(1);
  });

  it("keeps moving a note through window events and ends on window release", () => {
    const initial: Clip = {
      id: 1,
      start_bars: 0,
      length_bars: 2,
      notes: [{ pitch: 60, start_beats: 1, length_beats: 1, velocity: 0.8 }],
    };
    const { container, clip } = renderRoll(initial);

    const noteBefore = container.querySelector<HTMLElement>('div[title^="C4 · vel"]');
    expect(noteBefore).not.toBeNull();
    noteBefore!.dispatchEvent(pointerEvent("pointerdown", { clientX: 200, clientY: 200 }));

    // The cursor is now left of the roll. The note update replaces its DOM
    // node, but the gesture continues because window owns active tracking.
    window.dispatchEvent(pointerEvent("pointermove", { clientX: -50, clientY: 200 }));
    expect(clip().notes[0]?.start_beats).toBe(0);
    expect(container.querySelector('div[title^="C4 · vel"]')).not.toBe(noteBefore);

    window.dispatchEvent(pointerEvent("pointermove", { clientX: 150, clientY: 200 }));
    expect(clip().notes[0]?.start_beats).toBe(0.5);

    window.dispatchEvent(pointerEvent("pointerup", { clientX: 150, clientY: 200 }));
    window.dispatchEvent(pointerEvent("pointermove", { clientX: 300, clientY: 200 }));
    expect(clip().notes[0]?.start_beats).toBe(0.5);
  });

  it("moves the note created by an empty-grid drag instead of painting more notes", () => {
    const { container, clip } = renderRoll({
      id: 1,
      start_bars: 0,
      length_bars: 2,
      notes: [],
    });
    const grid = container.querySelector<HTMLElement>("[data-grid]");
    expect(grid).not.toBeNull();

    grid!.dispatchEvent(pointerEvent("pointerdown", { clientX: 100, clientY: 180 }));
    expect(clip().notes).toHaveLength(1);
    expect(clip().notes[0]?.start_beats).toBe(1);

    window.dispatchEvent(pointerEvent("pointermove", { clientX: 200, clientY: 180 }));
    expect(clip().notes).toHaveLength(1);
    expect(clip().notes[0]?.start_beats).toBe(2);

    window.dispatchEvent(pointerEvent("pointerup", { clientX: 200, clientY: 180 }));
  });

  it("double-click expands the note's row, keeps its note body, and collapses cleanly", async () => {
    const { container, clip } = renderRoll({
      id: 1,
      start_bars: 0,
      length_bars: 2,
      notes: [
        { pitch: 60, start_beats: 1, length_beats: 2, velocity: 0.8 },
        { pitch: 59, start_beats: 2, length_beats: 1, velocity: 0.7 },
      ],
    });
    const note = container.querySelector<HTMLElement>('div[title^="C4 · vel"]');
    const lower = container.querySelector<HTMLElement>('div[title^="B3 · vel"]');
    expect(note).not.toBeNull();
    expect(lower?.style.top).toBe("883px");

    await fireEvent.dblClick(note!, { clientX: 220, clientY: 180 });

    expect(clip().notes).toHaveLength(2);
    expect(screen.getByRole("region", { name: "Note expression" })).toBeTruthy();
    expect(container.querySelector<HTMLElement>("[data-note-detail]")?.style.height).toBe("154px");
    // C4's own short note body stays put; only the row below it moves down.
    expect(note!.style.top).toBe("865px");
    expect(lower?.style.top).toBe("1045px");

    const drawer = screen.getByRole("region", { name: "Note expression" });
    await fireEvent.click(within(drawer).getByRole("tab", { name: "Pitch" }));
    await fireEvent.click(within(drawer).getByRole("button", { name: "Rise" }));
    expect(clip().notes[0]?.expression?.bend?.to).toBe(7);
    await fireEvent.click(screen.getByRole("button", { name: "Zoom out of note" }));
    expect(container.querySelector("[data-note-detail]")).toBeNull();
    expect(lower?.style.top).toBe("883px");
  });

  it("moves a focused note through several rows without the expanded row changing its drag delta", async () => {
    const { container, clip } = renderRoll({
      id: 1,
      start_bars: 0,
      length_bars: 2,
      notes: [{ pitch: 60, start_beats: 1, length_beats: 1, velocity: 0.8 }],
    });
    const note = container.querySelector<HTMLElement>('div[title^="C4 · vel"]')!;

    await fireEvent.dblClick(note, { clientX: 200, clientY: 198 });
    expect(container.querySelector("[data-note-detail]")).not.toBeNull();

    // The expanded row moves with the note after each commit. A drag must keep
    // the row metric captured at press, so every 18px remains one semitone.
    note.dispatchEvent(pointerEvent("pointerdown", { clientX: 200, clientY: 198 }));
    for (const [clientY, expectedPitch] of [[216, 59], [234, 58], [252, 57], [270, 56]]) {
      window.dispatchEvent(pointerEvent("pointermove", { clientX: 200, clientY }));
      expect(clip().notes[0]?.pitch).toBe(expectedPitch);
    }
    window.dispatchEvent(pointerEvent("pointerup", { clientX: 200, clientY: 270 }));
  });

  it("zooms time in and out with Ctrl-wheel over a note", () => {
    const onZoomBy = vi.fn();
    const { container } = renderRoll({
      id: 1, start_bars: 0, length_bars: 1,
      notes: [{ pitch: 60, start_beats: 0, length_beats: 1, velocity: 0.8 }],
    }, { onZoomBy });
    const note = container.querySelector<HTMLElement>('div[title^="C4 · vel"]')!;

    note.dispatchEvent(new WheelEvent("wheel", {
      bubbles: true, cancelable: true, ctrlKey: true, deltaY: -100,
    }));
    note.dispatchEvent(new WheelEvent("wheel", {
      bubbles: true, cancelable: true, metaKey: true, deltaY: 100,
    }));

    expect(onZoomBy).toHaveBeenCalledTimes(2);
    expect(onZoomBy.mock.calls[0]![0]).toBeGreaterThan(1);
    expect(onZoomBy.mock.calls[1]![0]).toBeLessThan(1);
    expect(screen.queryByRole("region", { name: "Note expression" })).toBeNull();
  });

  it("zooms time with a WKWebView pinch over a note", () => {
    const onZoomBy = vi.fn();
    const { container } = renderRoll({
      id: 1, start_bars: 0, length_bars: 1,
      notes: [{ pitch: 60, start_beats: 0, length_beats: 1, velocity: 0.8 }],
    }, { onZoomBy });
    const note = container.querySelector<HTMLElement>('div[title^="C4 · vel"]')!;
    const scrollSurface = container.querySelector<HTMLElement>("[data-grid]")!.parentElement!;
    Object.defineProperty(document, "elementFromPoint", {
      configurable: true,
      value: () => note,
    });
    const gesture = (type: "gesturestart" | "gesturechange", scale: number) => {
      const event = new Event(type, { bubbles: true, cancelable: true });
      Object.defineProperties(event, {
        clientX: { value: 120 },
        clientY: { value: 180 },
        scale: { value: scale },
      });
      return event;
    };

    scrollSurface.dispatchEvent(gesture("gesturestart", 1));
    scrollSurface.dispatchEvent(gesture("gesturechange", 1.2));

    expect(onZoomBy).toHaveBeenCalledWith(1.2);
    expect(screen.queryByRole("region", { name: "Note expression" })).toBeNull();
  });

  it("keeps the legacy velocity lane hidden until its toolbar toggle is used", async () => {
    const { container } = renderRoll({
      id: 1, start_bars: 0, length_bars: 1,
      notes: [{ pitch: 60, start_beats: 0, length_beats: 1, velocity: 0.8 }],
    });
    expect(container.querySelector("[data-velocity-strip]")).toBeNull();
    await fireEvent.click(screen.getByRole("button", { name: "Velocity lane" }));
    expect(container.querySelector("[data-velocity-strip]")).not.toBeNull();
  });

  it("lights the ghost-notes toggle only while ghost notes are shown", async () => {
    renderRoll({ id: 1, start_bars: 0, length_bars: 1, notes: [] });
    await fireEvent.click(screen.getByRole("button", { name: "Piano roll settings" }));
    await fireEvent.click(screen.getByRole("button", { name: "View" }));
    const ghosts = screen.getByRole("button", { name: "Ghost notes" });
    expect(ghosts.getAttribute("aria-pressed")).toBe("false");
    await fireEvent.click(ghosts);
    expect(ghosts.getAttribute("aria-pressed")).toBe("true");
  });
});


it("plays from the clicked ruler beat without inserting a note", () => {
  const onSeekBeat = vi.fn();
  const initial = { id: 1, start_bars: 2, length_bars: 4, notes: [] } as Clip;
  const { clip } = renderRoll(initial, { onSeekBeat });
  fireEvent(screen.getByLabelText("Playback timeline"), pointerEvent("pointerdown", { clientX: 250, clientY: 10 }));
  expect(onSeekBeat).toHaveBeenCalledWith(10.5);
  expect(clip().notes).toHaveLength(0);
});


it("shows tremolo as volume pulses without a pitch-motion line", () => {
  const { container } = renderRoll({ id: 1, start_bars: 0, length_bars: 1, notes: [
    { pitch: 60, start_beats: 0, length_beats: 4, velocity: .8, expression: {
      tremolo: { rate: { kind: "beats", value: .5 }, depth: { from: .7, to: .7, curve: "linear" } },
    } },
  ] });
  expect(container.querySelectorAll("[data-tremolo-pulse]").length).toBeGreaterThan(8);
  expect(container.querySelector("[data-pitch-motion]")).toBeNull();
});


const press = (target: EventTarget, x: number, y: number, extra: { shiftKey?: boolean; button?: number } = {}) => {
  target.dispatchEvent(pointerEvent("pointerdown", { clientX: x, clientY: y, ...extra }));
};
const release = (x: number, y: number) => {
  window.dispatchEvent(pointerEvent("pointerup", { clientX: x, clientY: y }));
};
const moveTo = (x: number, y: number) => {
  window.dispatchEvent(pointerEvent("pointermove", { clientX: x, clientY: y }));
};
const noteAt = (container: HTMLElement, index: number) =>
  container.querySelector<HTMLElement>(`[data-note-index="${index}"]`)!;
const key = (init: KeyboardEventInit) => fireEvent.keyDown(window, init);

describe("PianoRoll selection follows the edited notes", () => {
  afterEach(cleanup);

  it("clears the selection when the roll switches to another clip", () => {
    const { container, clip, setClip } = renderRoll({ id: 1, start_bars: 0, length_bars: 1, notes: [
      { pitch: 60, start_beats: 0, length_beats: 1, velocity: 0.8 },
      { pitch: 64, start_beats: 1, length_beats: 1, velocity: 0.8 },
    ] });
    press(noteAt(container, 1), 150, 200);
    release(150, 200);

    setClip({ id: 2, start_bars: 1, length_bars: 1, notes: [
      { pitch: 67, start_beats: 0, length_beats: 1, velocity: 0.8 },
      { pitch: 69, start_beats: 1, length_beats: 1, velocity: 0.8 },
    ] });
    key({ key: "Backspace" });

    expect(clip().notes).toHaveLength(2);
  });

  it("clears the selection when the notes change outside the roll, as on undo", () => {
    const { container, clip, setClip } = renderRoll({ id: 1, start_bars: 0, length_bars: 1, notes: [
      { pitch: 60, start_beats: 0, length_beats: 1, velocity: 0.8 },
      { pitch: 64, start_beats: 1, length_beats: 1, velocity: 0.8 },
    ] });
    press(noteAt(container, 1), 150, 200);
    release(150, 200);

    setClip((prev) => ({ ...prev, notes: [
      { pitch: 62, start_beats: 0, length_beats: 1, velocity: 0.8 },
      { pitch: 65, start_beats: 2, length_beats: 1, velocity: 0.8 },
    ] }));
    key({ key: "Backspace" });

    expect(clip().notes.map((n) => n.pitch)).toEqual([62, 65]);
  });

  it("keeps the selection on the notes the roll itself edited", () => {
    const { container, clip } = renderRoll({ id: 1, start_bars: 0, length_bars: 1, notes: [
      { pitch: 60, start_beats: 0, length_beats: 1, velocity: 0.8 },
      { pitch: 64, start_beats: 1, length_beats: 1, velocity: 0.8 },
    ] });
    press(noteAt(container, 1), 150, 200);
    release(150, 200);
    key({ key: "ArrowRight" });
    key({ key: "Backspace" });

    expect(clip().notes.map((n) => n.pitch)).toEqual([60]);
  });
});

describe("PianoRoll time-only drags", () => {
  afterEach(cleanup);

  it("keeps an off-scale pitch when a note moves only in time", () => {
    const { container, clip } = renderRoll({ id: 1, start_bars: 0, length_bars: 2, notes: [
      { pitch: 61, start_beats: 1, length_beats: 1, velocity: 0.8 },
    ] }, { scaleName: "Major (Ionian)" });
    press(noteAt(container, 0), 150, 200);
    moveTo(250, 200);
    release(250, 200);

    expect(clip().notes[0]).toMatchObject({ pitch: 61, start_beats: 2 });
  });

  it("keeps an out-of-range pitch when a note moves only in time", () => {
    const { container, clip } = renderRoll({ id: 1, start_bars: 0, length_bars: 2, notes: [
      { pitch: 8, start_beats: 1, length_beats: 1, velocity: 0.8 },
    ] });
    press(noteAt(container, 0), 150, 200);
    moveTo(250, 200);
    release(250, 200);

    expect(clip().notes[0]).toMatchObject({ pitch: 8, start_beats: 2 });
  });
});

describe("PianoRoll keeps notes inside the clip", () => {
  afterEach(() => {
    cleanup();
    for (const toast of toastList()) dismissToast(toast.id);
  });

  const oneBar = (notes: Clip["notes"]): Clip => ({ id: 1, start_bars: 0, length_bars: 1, notes });

  it("stops a dragged note at the last grid cell of the clip", () => {
    const { container, clip } = renderRoll(oneBar([
      { pitch: 60, start_beats: 3, length_beats: 1, velocity: 0.8 },
    ]));
    press(noteAt(container, 0), 300, 200);
    moveTo(600, 200);
    release(600, 200);

    expect(clip().notes[0]?.start_beats).toBe(3.75);
  });

  it("keeps a dragged group in shape when it reaches the clip end", () => {
    const { container, clip } = renderRoll(oneBar([
      { pitch: 60, start_beats: 1, length_beats: 1, velocity: 0.8 },
      { pitch: 64, start_beats: 3, length_beats: 1, velocity: 0.8 },
    ]));
    key({ key: "a", metaKey: true });
    press(noteAt(container, 0), 100, 200);
    moveTo(600, 200);
    release(600, 200);

    expect(clip().notes.map((n) => n.start_beats)).toEqual([1.75, 3.75]);
  });

  it("places a note drawn in the last cell inside the clip", () => {
    const { container, clip } = renderRoll(oneBar([]));
    press(container.querySelector("[data-grid]")!, 395, 180);
    release(395, 180);

    expect(clip().notes[0]?.start_beats).toBe(3.75);
  });

  it("quantizes a note near the clip end onto the last cell, not the end", () => {
    const { clip } = renderRoll(oneBar([
      { pitch: 60, start_beats: 3.9, length_beats: 0.1, velocity: 0.8 },
    ]));
    key({ key: "q" });

    expect(clip().notes[0]?.start_beats).toBe(3.75);
  });

  it("does not nudge notes past the clip end", () => {
    const { container, clip } = renderRoll(oneBar([
      { pitch: 60, start_beats: 3.75, length_beats: 0.25, velocity: 0.8 },
    ]));
    press(noteAt(container, 0), 380, 200);
    release(380, 200);
    key({ key: "ArrowRight" });

    expect(clip().notes[0]?.start_beats).toBe(3.75);
  });

  it("pastes only the notes that fit before the clip end and says so", () => {
    const { clip } = renderRoll(oneBar([
      { pitch: 60, start_beats: 0, length_beats: 1, velocity: 0.8 },
      { pitch: 64, start_beats: 2, length_beats: 1, velocity: 0.8 },
    ]), { playheadBeats: 3 });
    key({ key: "a", metaKey: true });
    key({ key: "c", metaKey: true });
    key({ key: "v", metaKey: true });

    expect(clip().notes.map((n) => n.start_beats)).toEqual([0, 2, 3]);
    expect(toastList().map((t) => t.message)).toEqual(["1 note did not fit before the clip end."]);
  });

  it("duplicates only the notes that fit before the clip end and says so", () => {
    const { clip } = renderRoll(oneBar([
      { pitch: 60, start_beats: 0, length_beats: 1, velocity: 0.8 },
      { pitch: 64, start_beats: 0.5, length_beats: 1, velocity: 0.8 },
      { pitch: 67, start_beats: 2.5, length_beats: 1, velocity: 0.8 },
    ]));
    key({ key: "a", metaKey: true });
    key({ key: "d", metaKey: true });

    expect(clip().notes.map((n) => n.start_beats)).toEqual([0, 0.5, 2.5, 3.5]);
    expect(toastList().map((t) => t.message)).toEqual(["2 notes did not fit before the clip end."]);
  });
});

describe("PianoRoll undo steps", () => {
  let now = 0;
  beforeEach(() => {
    now = 1000;
    vi.spyOn(performance, "now").mockImplementation(() => now);
  });
  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
  });

  /** The roll wired to an undo history the way App wires it. */
  function renderWithHistory(initial: Clip) {
    const history = createDocumentHistory<Clip>(initial);
    const rendered = render(() => (
      <PianoRoll
        clip={history.session()!}
        beatsPerBar={4}
        pixelsPerBeat={100}
        trackColor="#d99a5e"
        ghostNotes={[]}
        gridSubdivisions={4}
        scaleRootPc={0}
        scaleName="Chromatic"
        chordName="—"
        playheadBeats={0}
        isPlaying={false}
        onChangeGrid={() => {}}
        onChangeScale={() => {}}
        onChangeChord={() => {}}
        onChange={(next) => history.setSession((prev) => (typeof next === "function" ? next(prev!) : next))}
        onBeginNoteEdit={() => history.beginTransaction()}
        onOpenUndoStep={() => history.openStep()}
        onCloseUndoStep={() => history.closeStep()}
        onSeekBeat={() => {}}
        onClose={() => {}}
      />
    ));
    return { ...rendered, history };
  }

  it("undoes two quickly drawn notes one at a time", () => {
    const { container, history } = renderWithHistory({ id: 1, start_bars: 0, length_bars: 1, notes: [] });
    const grid = container.querySelector("[data-grid]")!;
    press(grid, 100, 180);
    release(100, 180);
    now += 50;
    press(grid, 200, 180);
    release(200, 180);

    history.undo();
    expect(history.session()!.notes.map((n) => n.start_beats)).toEqual([1]);
    history.undo();
    expect(history.session()!.notes).toEqual([]);
  });

  it("undoes a drag with a pause in one step", () => {
    const { container, history } = renderWithHistory({ id: 1, start_bars: 0, length_bars: 2, notes: [
      { pitch: 60, start_beats: 1, length_beats: 1, velocity: 0.8 },
    ] });
    press(noteAt(container, 0), 150, 200);
    moveTo(250, 200);
    now += 1000;
    moveTo(350, 200);
    release(350, 200);
    expect(history.session()!.notes[0]?.start_beats).toBe(3);

    history.undo();
    expect(history.session()!.notes[0]?.start_beats).toBe(1);
  });

  it("undoes an erase drag with a pause in one step", () => {
    const { container, history } = renderWithHistory({ id: 1, start_bars: 0, length_bars: 2, notes: [
      { pitch: 60, start_beats: 0, length_beats: 1, velocity: 0.8 },
      { pitch: 60, start_beats: 2, length_beats: 1, velocity: 0.8 },
    ] });
    const y = Number(noteAt(container, 0).style.top.replace("px", "")) + 5;
    press(container.querySelector("[data-grid]")!, 150, y, { button: 2 });
    moveTo(50, y);
    now += 1000;
    moveTo(250, y);
    release(250, y);
    expect(history.session()!.notes).toEqual([]);

    history.undo();
    expect(history.session()!.notes).toHaveLength(2);
  });

  it("undoes each quick arrow nudge as its own step", () => {
    const { container, history } = renderWithHistory({ id: 1, start_bars: 0, length_bars: 2, notes: [
      { pitch: 60, start_beats: 1, length_beats: 1, velocity: 0.8 },
    ] });
    press(noteAt(container, 0), 150, 200);
    release(150, 200);
    key({ key: "ArrowRight" });
    now += 50;
    key({ key: "ArrowRight" });
    expect(history.session()!.notes[0]?.start_beats).toBe(1.5);

    history.undo();
    expect(history.session()!.notes[0]?.start_beats).toBe(1.25);
    history.undo();
    expect(history.session()!.notes[0]?.start_beats).toBe(1);
  });

  it("undoes a held arrow key's repeats in one step", () => {
    const { container, history } = renderWithHistory({ id: 1, start_bars: 0, length_bars: 2, notes: [
      { pitch: 60, start_beats: 1, length_beats: 1, velocity: 0.8 },
    ] });
    press(noteAt(container, 0), 150, 200);
    release(150, 200);
    key({ key: "ArrowRight" });
    for (let i = 0; i < 3; i++) {
      now += 30;
      key({ key: "ArrowRight", repeat: true });
    }
    expect(history.session()!.notes[0]?.start_beats).toBe(2);

    history.undo();
    expect(history.session()!.notes[0]?.start_beats).toBe(1);
  });

  it("undoes each quick Cmd+D as its own step", () => {
    const { history } = renderWithHistory({ id: 1, start_bars: 0, length_bars: 2, notes: [
      { pitch: 60, start_beats: 0, length_beats: 1, velocity: 0.8 },
    ] });
    key({ key: "a", metaKey: true });
    key({ key: "d", metaKey: true });
    now += 50;
    key({ key: "d", metaKey: true });
    expect(history.session()!.notes).toHaveLength(3);

    history.undo();
    expect(history.session()!.notes).toHaveLength(2);
  });

  it("undoes each quick click of a note tool as its own step", async () => {
    const { history } = renderWithHistory({ id: 1, start_bars: 0, length_bars: 2, notes: [
      { pitch: 48, start_beats: 0, length_beats: 1, velocity: 0.8 },
    ] });
    await fireEvent.click(screen.getByRole("button", { name: "Piano roll settings" }));
    await fireEvent.click(screen.getByRole("button", { name: "Note tools" }));
    await fireEvent.click(screen.getByRole("button", { name: "−10%" }));
    now += 50;
    await fireEvent.click(screen.getByRole("button", { name: "−10%" }));
    expect(history.session()!.notes[0]?.velocity).toBeCloseTo(0.648);

    history.undo();
    expect(history.session()!.notes[0]?.velocity).toBeCloseTo(0.72);
  });

  it("stops a note drag when undo changes the notes under it", () => {
    const initial: Clip = { id: 1, start_bars: 0, length_bars: 2, notes: [
      { pitch: 60, start_beats: 1, length_beats: 1, velocity: 0.8 },
    ] };
    const { container, history } = renderWithHistory(initial);
    press(noteAt(container, 0), 150, 200);
    moveTo(250, 200);
    expect(history.session()!.notes[0]?.start_beats).toBe(2);

    history.undo();
    moveTo(350, 200);
    release(350, 200);

    expect(history.session()!.notes).toEqual(initial.notes);
  });
});

describe("PianoRoll shows the modes that change a click", () => {
  afterEach(cleanup);
  const twoNotes = (): Clip => ({ id: 1, start_bars: 0, length_bars: 1, notes: [
    { pitch: 36, start_beats: 0, length_beats: 1, velocity: 0.8 },
    { pitch: 38, start_beats: 1, length_beats: 1, velocity: 0.8 },
  ] });
  const modes = () => screen.getByRole("group", { name: "Active modes" });
  /** The chip for a mode that is on: a pressed toggle that turns it off. */
  const chip = (name: string | RegExp) => {
    const button = within(modes()).getByRole("button", { name });
    expect(button.getAttribute("aria-pressed")).toBe("true");
    return button;
  };

  it("shows no mode chips while every mode is off", () => {
    renderRoll(twoNotes());
    expect(within(modes()).queryAllByRole("button")).toHaveLength(0);
  });

  it("shows step mode that drum view turned on and turns it off in one click", async () => {
    const { container, clip } = renderRoll(twoNotes(), { drumView: true });
    await fireEvent.click(chip("Step mode"));

    expect(within(modes()).queryByRole("button", { name: "Step mode" })).toBeNull();
    press(noteAt(container, 0), 50, 200);
    release(50, 200);
    expect(clip().notes).toHaveLength(2);
  });

  it("shows the chord stamp and turns it off", async () => {
    const onChangeChord = vi.fn();
    renderRoll(twoNotes(), { chordName: "Major", onChangeChord });
    await fireEvent.click(chip("Chord: Major"));
    expect(onChangeChord).toHaveBeenCalledWith("—");
  });

  it("shows the scale that snaps clicks and turns it off", async () => {
    const onChangeScale = vi.fn();
    renderRoll(twoNotes(), { scaleName: "Major (Ionian)", onChangeScale });
    await fireEvent.click(chip("Scale: C Major (Ionian)"));
    expect(onChangeScale).toHaveBeenCalledWith(0, "Chromatic");
  });

  it("shows musical typing while it is on and turns it off", async () => {
    renderRoll(twoNotes());
    await fireEvent.click(screen.getByRole("button", { name: "Piano roll settings" }));
    await fireEvent.click(screen.getByRole("button", { name: "Entry" }));
    await fireEvent.click(screen.getByRole("button", { name: /Typing/ }));
    await fireEvent.click(chip("Typing"));
    expect(within(modes()).queryByRole("button", { name: "Typing" })).toBeNull();
  });

  it("shows step input while it is on and turns it off", async () => {
    renderRoll(twoNotes());
    await fireEvent.click(screen.getByRole("button", { name: "Piano roll settings" }));
    await fireEvent.click(screen.getByRole("button", { name: "Entry" }));
    await fireEvent.click(screen.getByRole("button", { name: "Step In" }));
    await fireEvent.click(chip("Step input"));
    expect(within(modes()).queryByRole("button", { name: "Step input" })).toBeNull();
  });
});

describe("PianoRoll note effects dock", () => {
  afterEach(() => {
    cleanup();
    Reflect.deleteProperty(document, "elementFromPoint");
  });

  it("says what the effect buttons count", async () => {
    const { container } = renderRoll({ id: 1, start_bars: 0, length_bars: 1, notes: [
      { pitch: 60, start_beats: 0, length_beats: 1, velocity: 0.8 },
      { pitch: 64, start_beats: 1, length_beats: 1, velocity: 0.8 },
    ] });
    expect(screen.getByText("All 2 notes")).toBeTruthy();
    press(noteAt(container, 0), 50, 200);
    release(50, 200);
    expect(screen.getByText("1 note selected")).toBeTruthy();
  });

  it("states the amount each effect adds", () => {
    renderRoll({ id: 1, start_bars: 0, length_bars: 1, notes: [
      { pitch: 60, start_beats: 0, length_beats: 1, velocity: 0.8 },
    ] });
    expect(screen.getByRole("button", { name: "Rise" }).title).toContain("+7 st");
    expect(screen.getByRole("button", { name: "Fall" }).title).toContain("−7 st");
    expect(screen.getByRole("button", { name: "Vibrato" }).title).toContain("30 cents");
    expect(screen.getByRole("button", { name: "Tremolo" }).title).toContain("65%");
  });

  it("adds an effect only where it is missing, keeps tuned values and opens nothing", async () => {
    const tuned = { rate: { kind: "hz" as const, value: 5.7 }, depth: { from: 3, to: 42, curve: "linear" as const } };
    const { clip } = renderRoll({ id: 1, start_bars: 0, length_bars: 1, notes: [
      { pitch: 60, start_beats: 0, length_beats: 1, velocity: 0.8, expression: { vibrato: tuned } },
      { pitch: 64, start_beats: 1, length_beats: 1, velocity: 0.8 },
    ] });
    const vibrato = screen.getByRole("button", { name: "Vibrato" });
    expect(vibrato.getAttribute("aria-pressed")).toBe("false");

    await fireEvent.click(vibrato);
    expect(clip().notes[0]?.expression?.vibrato).toEqual(tuned);
    expect(clip().notes[1]?.expression?.vibrato?.depth.to).toBe(30);
    expect(vibrato.getAttribute("aria-pressed")).toBe("true");
    expect(screen.queryByRole("region", { name: "Note expression" })).toBeNull();
    expect(screen.getByText("All 2 notes")).toBeTruthy();

    await fireEvent.click(vibrato);
    expect(clip().notes.map((note) => note.expression)).toEqual([undefined, undefined]);
    expect(vibrato.getAttribute("aria-pressed")).toBe("false");
  });

  it("does not open the note drawer when an effect is dropped on a note", () => {
    const { container, clip } = renderRoll({ id: 1, start_bars: 0, length_bars: 1, notes: [
      { pitch: 60, start_beats: 0, length_beats: 1, velocity: 0.8 },
    ] });
    noteAt(container, 0).dispatchEvent(gestureDrop("rise"));
    expect(clip().notes[0]?.expression?.bend?.to).toBe(7);
    expect(screen.queryByRole("region", { name: "Note expression" })).toBeNull();
  });

  it("says where to drop an effect while it is dragged", () => {
    renderRoll({ id: 1, start_bars: 0, length_bars: 1, notes: [
      { pitch: 60, start_beats: 0, length_beats: 1, velocity: 0.8 },
    ] });
    Object.defineProperty(document, "elementFromPoint", { configurable: true, value: () => null });
    const vibrato = screen.getByRole("button", { name: "Vibrato" });
    vibrato.dispatchEvent(pointerEvent("pointerdown", { clientX: 10, clientY: 10 }));
    vibrato.dispatchEvent(pointerEvent("pointermove", { clientX: 40, clientY: 40 }));
    expect(screen.getByText("Drop on a note")).toBeTruthy();
    vibrato.dispatchEvent(pointerEvent("pointerup", { clientX: 40, clientY: 40 }));
    expect(screen.queryByText("Drop on a note")).toBeNull();
  });
});

describe("PianoRoll pitch range", () => {
  afterEach(() => {
    cleanup();
    for (const toast of toastList()) dismissToast(toast.id);
  });
  /** Content Y inside the row of `pitch` with the C0..C8 range at 18 px rows. */
  const rowY = (pitch: number) => (108 - pitch) * 18 + 5;

  it("lets a note be drawn on C0 for sub-bass", () => {
    const { container, clip } = renderRoll({ id: 1, start_bars: 0, length_bars: 1, notes: [] });
    press(container.querySelector("[data-grid]")!, 50, rowY(12));
    release(50, rowY(12));
    expect(clip().notes[0]?.pitch).toBe(12);
  });

  it("lets a note be drawn on C8", () => {
    const { container, clip } = renderRoll({ id: 1, start_bars: 0, length_bars: 1, notes: [] });
    press(container.querySelector("[data-grid]")!, 50, rowY(108));
    release(50, rowY(108));
    expect(clip().notes[0]?.pitch).toBe(108);
  });

  it("says so when a stamped chord does not fit below C8", () => {
    const { container, clip } = renderRoll({ id: 1, start_bars: 0, length_bars: 1, notes: [] }, { chordName: "Major" });
    press(container.querySelector("[data-grid]")!, 50, rowY(108));
    release(50, rowY(108));
    expect(clip().notes.map((n) => n.pitch)).toEqual([108]);
    expect(toastList().map((t) => t.message)).toEqual(["2 notes did not fit between C0 and C8."]);
  });

  it("does not write a played note above C8 in step input and says so", async () => {
    let midi: ((ev: MidiEvent) => void) | null = null;
    const { clip } = renderRoll({ id: 1, start_bars: 0, length_bars: 1, notes: [] }, {
      onRegisterMidi: (handler) => { midi = handler; },
    });
    await fireEvent.click(screen.getByRole("button", { name: "Piano roll settings" }));
    await fireEvent.click(screen.getByRole("button", { name: "Entry" }));
    await fireEvent.click(screen.getByRole("button", { name: "Step In" }));
    const noteOn = (note: number): MidiEvent => ({ kind: "on", note, velocity: 100, channel: 0, controller: 0, value: 0, bend: 8192 });
    midi!(noteOn(120));
    midi!(noteOn(60));
    expect(clip().notes.map((n) => n.pitch)).toEqual([60]);
    expect(toastList().map((t) => t.message)).toEqual(["1 note did not fit between C0 and C8."]);
  });

  it("selects the originals and their octave copies so doubling can be repeated", async () => {
    const { clip } = renderRoll({ id: 1, start_bars: 0, length_bars: 1, notes: [
      { pitch: 60, start_beats: 0, length_beats: 1, velocity: 0.8 },
    ] });
    await fireEvent.click(screen.getByRole("button", { name: "Piano roll settings" }));
    await fireEvent.click(screen.getByRole("button", { name: "Note tools" }));
    await fireEvent.click(screen.getByRole("button", { name: "Double ↑oct" }));
    expect(clip().notes.map((n) => n.pitch)).toEqual([60, 72]);
    expect(screen.getByText("2 notes selected")).toBeTruthy();
  });

  it("does not add octave copies above C8 and says so", async () => {
    const { clip } = renderRoll({ id: 1, start_bars: 0, length_bars: 1, notes: [
      { pitch: 100, start_beats: 0, length_beats: 1, velocity: 0.8 },
      { pitch: 60, start_beats: 1, length_beats: 1, velocity: 0.8 },
    ] });
    await fireEvent.click(screen.getByRole("button", { name: "Piano roll settings" }));
    await fireEvent.click(screen.getByRole("button", { name: "Note tools" }));
    await fireEvent.click(screen.getByRole("button", { name: "Double ↑oct" }));
    expect(clip().notes.map((n) => n.pitch)).toEqual([100, 60, 72]);
    expect(toastList().map((t) => t.message)).toEqual(["1 note did not fit between C0 and C8."]);
  });
});

describe("PianoRoll audition follows the clip transpose", () => {
  afterEach(cleanup);
  const transposed = (transpose: number | undefined): Clip => ({
    id: 1, start_bars: 0, length_bars: 1, transpose,
    notes: [{ pitch: 60, start_beats: 0, length_beats: 1, velocity: 0.8 }],
  });

  it("plays a drawn note at the pitch playback uses", () => {
    const { container, clip } = renderRoll(transposed(4));
    press(container.querySelector("[data-grid]")!, 250, (108 - 62) * 18 + 5);
    expect(clip().notes[clip().notes.length - 1]?.pitch).toBe(62);
    expect(lastSoundedPitches()).toEqual([66]);
    release(250, 0);
  });

  it("plays a dragged note at the pitch playback uses", () => {
    const { container } = renderRoll(transposed(-3));
    press(noteAt(container, 0), 50, (108 - 60) * 18 + 5);
    moveTo(50, (108 - 61) * 18 + 5);
    expect(lastSoundedPitches()).toEqual([58]);
    release(50, 0);
  });

  it("shows the transpose next to the keys", () => {
    renderRoll(transposed(4));
    expect(screen.getByLabelText("Clip transpose").textContent).toBe("+4 st");
  });

  it("shows no transpose badge at 0", () => {
    renderRoll(transposed(undefined));
    expect(screen.queryByLabelText("Clip transpose")).toBeNull();
  });
});
