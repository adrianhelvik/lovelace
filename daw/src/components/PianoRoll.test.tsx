// @vitest-environment jsdom
import { createSignal, type ComponentProps } from "solid-js";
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
  onSetZoom?: (pixelsPerBeat: number) => void;
  drumView?: boolean;
  onRegisterMidi?: (handler: ((ev: MidiEvent) => void) | null) => void;
  playheadBeats?: number;
  onDropInstrument?: (expression: string) => void;
  onOpenMotion?: () => void;
  onOpenSound?: () => void;
  onOpenEffects?: () => void;
  instrument?: string | (() => string);
  soundName?: string;
  soundUsageCount?: number;
  /** Props set last, so a test can hand the roll a getter that changes. */
  extra?: Partial<ComponentProps<typeof PianoRoll>>;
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
      onSetZoom={options.onSetZoom}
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
      onOpenEffects={options.onOpenEffects}
      instrument={typeof options.instrument === "function" ? options.instrument() : options.instrument}
      soundName={options.soundName}
      soundUsageCount={options.soundUsageCount}
      {...options.extra}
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
    expect(clip().notes[1]!.expression).toBeUndefined();
    expect(screen.queryByRole("button", { name: "Carry vibrato from G4" })).toBeNull();
    expect(screen.getByRole("button", { name: "Carry vibrato from C4" })).toBeTruthy();
    window.dispatchEvent(pointerEvent("pointerup", { clientX: 20, clientY: 125 }));
    expect(begin).toHaveBeenCalledOnce();
    expect(clip().notes[1]!.expression).toBeUndefined();
    expect(clip().notes[2]!.expression?.vibrato).toEqual(vibrato);
    expect(clip().notes[1]?.length_beats).toBe(2);
    expect(clip().notes[1]?.velocity).toBe(.6);
    screen.getByRole("button", { name: "Carry vibrato from C5" }).dispatchEvent(pointerEvent("pointerdown", { clientX: 20, clientY: 35 }));
    window.dispatchEvent(pointerEvent("pointermove", { clientX: 20, clientY: 125 }));
    fireEvent.keyDown(window, { key: "Escape" });
    window.dispatchEvent(pointerEvent("pointerup", { clientX: 20, clientY: 125 }));
    expect(begin).toHaveBeenCalledOnce();
  });

  it("closes through the onClose the parent passes now, not the one it passed first", () => {
    const first = vi.fn();
    const second = vi.fn();
    const [close, setClose] = createSignal<() => void>(first);
    renderRoll({ id: 1, start_bars: 0, length_bars: 1, notes: [] }, { extra: { get onClose() { return close(); } } });
    setClose(() => second);
    fireEvent.click(screen.getByRole("button", { name: "Close piano roll" }));
    expect(first).not.toHaveBeenCalled();
    expect(second).toHaveBeenCalledOnce();
  });

  it("opens the undo step of a motion drag through the onBeginNoteEdit the parent passes now", () => {
    const first = vi.fn();
    const second = vi.fn();
    const [begin, setBegin] = createSignal<() => void>(first);
    const vibrato = { rate: { kind: "hz" as const, value: 5.7 }, depth: { from: 3, to: 42, curve: "linear" as const } };
    const { container } = renderRoll({ id: 1, start_bars: 0, length_bars: 4, notes: [
      { pitch: 72, start_beats: 0, length_beats: 4, velocity: .8, expression: { vibrato } },
      { pitch: 67, start_beats: 0, length_beats: 2, velocity: .6 },
    ] }, { extra: { get onBeginNoteEdit() { return begin(); } } });
    setBegin(() => second);
    container.querySelectorAll<HTMLElement>("[data-note-index]").forEach((note, index) => {
      note.getBoundingClientRect = () => ({ left: 10, right: 210, top: 40 + index * 40, bottom: 50 + index * 40, width: 200, height: 10, x: 10, y: 40 + index * 40, toJSON() {} });
    });
    screen.getByRole("button", { name: "Carry vibrato from C5" }).dispatchEvent(pointerEvent("pointerdown", { clientX: 20, clientY: 35 }));
    window.dispatchEvent(pointerEvent("pointermove", { clientX: 20, clientY: 85 }));
    window.dispatchEvent(pointerEvent("pointerup", { clientX: 20, clientY: 85 }));
    expect(first).not.toHaveBeenCalled();
    expect(second).toHaveBeenCalledOnce();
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
    const length = screen.getByLabelText<HTMLInputElement>("Phrase length in bars");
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

  it("opens an inline semantic zoom for the selected group and edits only that group", () => {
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

    fireEvent.click(screen.getByRole("button", { name: "Open motion controls" }));
    expect(screen.getByRole("region", { name: "Note expression" })).toBeTruthy();
    const drawer = screen.getByRole("region", { name: "Note expression" });
    fireEvent.click(within(drawer).getByRole("tab", { name: "Pitch" }));
    fireEvent.click(within(drawer).getByRole("button", { name: "Rise" }));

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

  it("uses the dock click for the selected notes and keeps unrelated notes untouched", () => {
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
    fireEvent.click(screen.getByRole("button", { name: "Vibrato" }));
    expect(clip().notes.slice(0, 2).map((note) => note.expression?.vibrato?.depth.to)).toEqual([30, 30]);
    expect(clip().notes[2]?.expression).toBeUndefined();
  });

  it("uses the whole phrase for a dock click when no note is selected and says so", () => {
    const { clip } = renderRoll({
      id: 1, start_bars: 0, length_bars: 1,
      notes: [
        { pitch: 60, start_beats: 0, length_beats: 1, velocity: 0.8 },
        { pitch: 64, start_beats: 1, length_beats: 1, velocity: 0.7 },
      ],
    });
    expect(screen.getByText("All 2 notes")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Tremolo" }));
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

  it("opens the Track panel at the sound from the sound's button, and at the effects from the effects button", () => {
    const onOpenSound = vi.fn(), onOpenEffects = vi.fn();
    renderRoll({ id: 1, start_bars: 0, length_bars: 1, notes: [] }, { soundName: "Warm Saw", soundUsageCount: 3, onOpenSound, onOpenEffects });
    expect(screen.getByText("Shared · 3")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Open sound Warm Saw" }));
    expect(onOpenSound).toHaveBeenCalledOnce();
    expect(onOpenEffects).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: "Open effects" }));
    expect(onOpenEffects).toHaveBeenCalledOnce();
  });

  it("keeps no copy of the sound controls in the roll", () => {
    renderRoll({ id: 1, start_bars: 0, length_bars: 1, notes: [] }, { instrument: "saw(@pitch)", soundName: "Bass", onOpenSound: vi.fn() });
    fireEvent.click(screen.getByRole("button", { name: "Open sound Bass" }));
    expect(screen.queryByRole("dialog", { name: /Bass/ })).toBeNull();
    expect(screen.queryByRole("button", { name: "Add envelope" })).toBeNull();
    expect(screen.queryByRole("button", { name: "Use sine waveform" })).toBeNull();
  });

  it("shows no note effects on a drum kit", () => {
    renderRoll({ id: 1, start_bars: 0, length_bars: 1, notes: [{ pitch: 36, start_beats: 0, length_beats: 0.25, velocity: 0.8 }] },
      { instrument: 'kit {\n  C2: pad("Kick", kick(0.72)),\n}', soundName: "Drums" });
    expect(screen.queryByRole("navigation", { name: "Note effects" })).toBeNull();
  });

  it("keeps the note effects below the grid, where they cover no note", () => {
    const { container } = renderRoll({ id: 1, start_bars: 0, length_bars: 1, notes: [{ pitch: 60, start_beats: 0, length_beats: 1, velocity: 0.8 }] });
    const effects = screen.getByRole("navigation", { name: "Note effects" });
    expect(effects.className).not.toMatch(/\babsolute\b/);
    const grid = container.querySelector('[aria-label="Piano roll"] .overflow-auto')!;
    expect(grid.compareDocumentPosition(effects) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(grid.contains(effects)).toBe(false);
  });

  it("opens track motion from the header, apart from the note effects", () => {
    const onOpenMotion = vi.fn();
    renderRoll({ id: 1, start_bars: 0, length_bars: 1, notes: [
      { pitch: 60, start_beats: 0, length_beats: 1, velocity: 0.8 },
    ] }, { onOpenMotion });
    const effects = screen.getByRole("navigation", { name: "Note effects" });
    expect(within(effects).queryByRole("button", { name: "Track motion" })).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Track motion" }));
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

  it("draws a note from the pressed cell to the cell under the pointer on an empty-grid drag", () => {
    const { container, clip } = renderRoll({ id: 1, start_bars: 0, length_bars: 2, notes: [] });
    const grid = container.querySelector<HTMLElement>("[data-grid]")!;

    grid.dispatchEvent(pointerEvent("pointerdown", { clientX: 110, clientY: 180 }));
    window.dispatchEvent(pointerEvent("pointermove", { clientX: 160, clientY: 180 }));
    window.dispatchEvent(pointerEvent("pointermove", { clientX: 190, clientY: 180 }));
    window.dispatchEvent(pointerEvent("pointerup", { clientX: 190, clientY: 180 }));

    expect(clip().notes).toHaveLength(1);
    expect(clip().notes[0]).toMatchObject({ start_beats: 1, length_beats: 1 });
  });

  it("moves a just-placed note to another row when the drag starts up or down, and keeps its length", () => {
    const { container, clip } = renderRoll({ id: 1, start_bars: 0, length_bars: 2, notes: [] });
    const grid = container.querySelector<HTMLElement>("[data-grid]")!;
    grid.dispatchEvent(pointerEvent("pointerdown", { clientX: 110, clientY: 180 }));
    const placed = clip().notes[0]!;
    // A note is drawn 4 px shorter than its row.
    const row = Number(noteAt(container, 0).style.height.replace("px", "")) + 4;

    // Down three rows, drifting a little to the right on the way.
    window.dispatchEvent(pointerEvent("pointermove", { clientX: 112, clientY: 180 + row }));
    window.dispatchEvent(pointerEvent("pointermove", { clientX: 160, clientY: 180 + 3 * row }));
    window.dispatchEvent(pointerEvent("pointerup", { clientX: 160, clientY: 180 + 3 * row }));

    expect(clip().notes).toHaveLength(1);
    expect(clip().notes[0]).toMatchObject({ pitch: placed.pitch - 3, start_beats: placed.start_beats, length_beats: placed.length_beats });
    expect(lastSoundedPitches()).toEqual([placed.pitch - 3]);
  });

  it("keeps lengthening a note whose drag started sideways, even when it then goes up or down", () => {
    const { container, clip } = renderRoll({ id: 1, start_bars: 0, length_bars: 2, notes: [] });
    const grid = container.querySelector<HTMLElement>("[data-grid]")!;
    grid.dispatchEvent(pointerEvent("pointerdown", { clientX: 110, clientY: 180 }));
    const pitch = clip().notes[0]!.pitch;
    window.dispatchEvent(pointerEvent("pointermove", { clientX: 160, clientY: 180 }));
    window.dispatchEvent(pointerEvent("pointermove", { clientX: 190, clientY: 260 }));
    window.dispatchEvent(pointerEvent("pointerup", { clientX: 190, clientY: 260 }));

    expect(clip().notes[0]).toMatchObject({ pitch, start_beats: 1, length_beats: 1 });
  });

  it("keeps the drawn note one grid step long when the drag goes left of the pressed cell", () => {
    const { container, clip } = renderRoll({ id: 1, start_bars: 0, length_bars: 2, notes: [] });
    const grid = container.querySelector<HTMLElement>("[data-grid]")!;

    grid.dispatchEvent(pointerEvent("pointerdown", { clientX: 110, clientY: 180 }));
    window.dispatchEvent(pointerEvent("pointermove", { clientX: 160, clientY: 180 }));
    window.dispatchEvent(pointerEvent("pointermove", { clientX: 40, clientY: 180 }));
    window.dispatchEvent(pointerEvent("pointerup", { clientX: 40, clientY: 180 }));

    expect(clip().notes[0]).toMatchObject({ start_beats: 1, length_beats: 0.25 });
  });

  it("makes a clicked note as long as the last note drawn by a drag", () => {
    const { container, clip } = renderRoll({ id: 1, start_bars: 0, length_bars: 2, notes: [] });
    const grid = container.querySelector<HTMLElement>("[data-grid]")!;
    grid.dispatchEvent(pointerEvent("pointerdown", { clientX: 10, clientY: 180 }));
    window.dispatchEvent(pointerEvent("pointermove", { clientX: 60, clientY: 180 }));
    window.dispatchEvent(pointerEvent("pointerup", { clientX: 60, clientY: 180 }));

    grid.dispatchEvent(pointerEvent("pointerdown", { clientX: 210, clientY: 180 }));
    window.dispatchEvent(pointerEvent("pointerup", { clientX: 210, clientY: 180 }));

    expect(clip().notes.map((n) => [n.start_beats, n.length_beats])).toEqual([[0, 0.75], [2, 0.75]]);
  });

  it("stops a drawn note at the clip end", () => {
    const { container, clip } = renderRoll({ id: 1, start_bars: 0, length_bars: 1, notes: [] });
    const grid = container.querySelector<HTMLElement>("[data-grid]")!;
    grid.dispatchEvent(pointerEvent("pointerdown", { clientX: 310, clientY: 180 }));
    window.dispatchEvent(pointerEvent("pointermove", { clientX: 900, clientY: 180 }));
    window.dispatchEvent(pointerEvent("pointerup", { clientX: 900, clientY: 180 }));

    expect(clip().notes[0]).toMatchObject({ start_beats: 3, length_beats: 1 });
  });

  it("resizes a one-step note from its right edge", () => {
    const { container, clip } = renderRoll({ id: 1, start_bars: 0, length_bars: 1, notes: [
      { pitch: 60, start_beats: 1, length_beats: 0.25, velocity: 0.8 },
    ] });
    const handle = noteAt(container, 0).querySelector<HTMLElement>("[data-note-resize]");
    expect(handle).not.toBeNull();
    expect(handle!.className).toContain("cursor-ew-resize");
    handle!.dispatchEvent(pointerEvent("pointerdown", { clientX: 123, clientY: 200 }));
    window.dispatchEvent(pointerEvent("pointermove", { clientX: 173, clientY: 200 }));
    window.dispatchEvent(pointerEvent("pointerup", { clientX: 173, clientY: 200 }));

    expect(clip().notes[0]?.length_beats).toBe(0.75);
  });

  it("double-click expands the note's row, keeps its note body, and collapses cleanly", () => {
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

    fireEvent.dblClick(note!, { clientX: 220, clientY: 180 });

    expect(clip().notes).toHaveLength(2);
    expect(screen.getByRole("region", { name: "Note expression" })).toBeTruthy();
    expect(container.querySelector<HTMLElement>("[data-note-detail]")?.style.height).toBe("154px");
    // C4's own short note body stays put; only the row below it moves down.
    expect(note!.style.top).toBe("865px");
    expect(lower?.style.top).toBe("1045px");

    const drawer = screen.getByRole("region", { name: "Note expression" });
    fireEvent.click(within(drawer).getByRole("tab", { name: "Pitch" }));
    fireEvent.click(within(drawer).getByRole("button", { name: "Rise" }));
    expect(clip().notes[0]?.expression?.bend?.to).toBe(7);
    fireEvent.click(screen.getByRole("button", { name: "Zoom out of note" }));
    expect(container.querySelector("[data-note-detail]")).toBeNull();
    expect(lower?.style.top).toBe("883px");
  });

  it("moves a focused note through several rows without the expanded row changing its drag delta", () => {
    const { container, clip } = renderRoll({
      id: 1,
      start_bars: 0,
      length_bars: 2,
      notes: [{ pitch: 60, start_beats: 1, length_beats: 1, velocity: 0.8 }],
    });
    const note = container.querySelector<HTMLElement>('div[title^="C4 · vel"]')!;

    fireEvent.dblClick(note, { clientX: 200, clientY: 198 });
    expect(container.querySelector("[data-note-detail]")).not.toBeNull();

    // The expanded row moves with the note after each commit. A drag must keep
    // the row metric captured at press, so every 18px remains one semitone.
    note.dispatchEvent(pointerEvent("pointerdown", { clientX: 200, clientY: 198 }));
    for (const [clientY, expectedPitch] of [[216, 59], [234, 58], [252, 57], [270, 56]] as const) {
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

  it("shows the velocity lane by default and hides it with its toolbar toggle", () => {
    const { container } = renderRoll({
      id: 1, start_bars: 0, length_bars: 1,
      notes: [{ pitch: 60, start_beats: 0, length_beats: 1, velocity: 0.8 }],
    });
    const toggle = screen.getByRole("button", { name: "Velocity lane" });
    expect(container.querySelector("[data-velocity-strip]")).not.toBeNull();
    expect(toggle.getAttribute("aria-pressed")).toBe("true");
    fireEvent.click(toggle);
    expect(container.querySelector("[data-velocity-strip]")).toBeNull();
    expect(toggle.getAttribute("aria-pressed")).toBe("false");
  });

  it("moves a velocity bar by the drag distance and never jumps on press", () => {
    const { container, clip } = renderRoll({
      id: 1, start_bars: 0, length_bars: 1,
      notes: [
        { pitch: 60, start_beats: 0, length_beats: 1, velocity: 0.6 },
        { pitch: 62, start_beats: 1, length_beats: 1, velocity: 0.3 },
      ],
    });
    const bars = container.querySelectorAll<HTMLElement>("[data-velocity-strip] > div.absolute.bottom-0");
    expect(bars.length).toBe(2);
    // Pressed far below the strip's top: an absolute mapping would read 0 here.
    fireEvent.pointerDown(bars[0]!, { button: 0, clientY: 500, pointerId: 1 });
    expect(clip().notes[0]!.velocity).toBeCloseTo(0.6);
    // The strip is 96px tall, so 24px up is +0.25.
    window.dispatchEvent(new PointerEvent("pointermove", { clientY: 476, pointerId: 1 }));
    expect(clip().notes[0]!.velocity).toBeCloseTo(0.85);
    expect(clip().notes[1]!.velocity).toBeCloseTo(0.3);
    window.dispatchEvent(new PointerEvent("pointermove", { clientY: 900, pointerId: 1 }));
    expect(clip().notes[0]!.velocity).toBe(0);
    window.dispatchEvent(new PointerEvent("pointerup", { clientY: 900, pointerId: 1 }));
  });

  it("keeps the note footer in place whether or not a note is selected", () => {
    const { container } = renderRoll({
      id: 1, start_bars: 0, length_bars: 1,
      notes: [{ pitch: 60, start_beats: 0, length_beats: 1, velocity: 0.8 }],
    });
    const footer = container.querySelector("[data-note-footer]");
    expect(footer).not.toBeNull();
    const bar = container.querySelector<HTMLElement>("[data-velocity-strip] > div.absolute.bottom-0")!;
    fireEvent.pointerDown(bar, { button: 0, clientY: 50, pointerId: 1 });
    window.dispatchEvent(new PointerEvent("pointerup", { clientY: 50, pointerId: 1 }));
    expect(container.querySelector("[data-note-footer]")).toBe(footer);
    expect(footer!.textContent).toContain("pitch");
  });

  it("lights the ghost-notes toggle only while ghost notes are shown", () => {
    renderRoll({ id: 1, start_bars: 0, length_bars: 1, notes: [] });
    fireEvent.click(screen.getByRole("button", { name: "Piano roll settings" }));
    fireEvent.click(screen.getByRole("button", { name: "View" }));
    const ghosts = screen.getByRole("button", { name: "Ghost notes" });
    expect(ghosts.getAttribute("aria-pressed")).toBe("false");
    fireEvent.click(ghosts);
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
      { pitch: 60, start_beats: 1, length_beats: 0.5, velocity: 0.8 },
      { pitch: 67, start_beats: 2.5, length_beats: 0.5, velocity: 0.8 },
    ]));
    key({ key: "a", metaKey: true });
    key({ key: "d", metaKey: true });

    expect(clip().notes.map((n) => n.start_beats)).toEqual([1, 2.5, 3]);
    expect(toastList().map((t) => t.message)).toEqual(["1 note did not fit before the clip end."]);
  });
});

describe("PianoRoll duplicates a selection one pattern length later", () => {
  afterEach(cleanup);
  const hit = (start: number, length: number) => ({ pitch: 42, start_beats: start, length_beats: length, velocity: 0.8 });

  it("keeps offbeat hats offbeat in the next bar", () => {
    const { clip } = renderRoll({ id: 1, start_bars: 0, length_bars: 2, notes: [
      hit(0.5, 0.5), hit(1.5, 0.5), hit(2.5, 0.5), hit(3.5, 0.5),
    ] });
    key({ key: "a", metaKey: true });
    key({ key: "d", metaKey: true });

    expect(clip().notes.map((n) => n.start_beats)).toEqual([0.5, 1.5, 2.5, 3.5, 4.5, 5.5, 6.5, 7.5]);
  });

  it("repeats a short kick on the next beat, press after press", () => {
    const { clip } = renderRoll({ id: 1, start_bars: 0, length_bars: 1, notes: [hit(0, 0.25)] });
    key({ key: "a", metaKey: true });
    key({ key: "d", metaKey: true });
    key({ key: "d", metaKey: true });
    key({ key: "d", metaKey: true });

    expect(clip().notes.map((n) => n.start_beats)).toEqual([0, 1, 2, 3]);
  });

  it("fills four bars with kicks from one bar of kicks in two presses", () => {
    const { clip } = renderRoll({ id: 1, start_bars: 0, length_bars: 4, notes: [
      hit(0, 1), hit(1, 1), hit(2, 1), hit(3, 1),
    ] });
    key({ key: "a", metaKey: true });
    key({ key: "d", metaKey: true });
    key({ key: "a", metaKey: true });
    key({ key: "d", metaKey: true });

    expect(clip().notes.map((n) => n.start_beats).sort((a, b) => a - b)).toEqual(
      Array.from({ length: 16 }, (_, i) => i),
    );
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

  it("deselects the notes when the right button presses empty grid, and erases nothing", () => {
    const { container, history } = renderWithHistory({ id: 1, start_bars: 0, length_bars: 2, notes: [
      { pitch: 60, start_beats: 0, length_beats: 1, velocity: 0.8 },
      { pitch: 64, start_beats: 1, length_beats: 1, velocity: 0.8 },
    ] });
    press(noteAt(container, 0), 150, 200);
    release(150, 200);
    press(noteAt(container, 1), 150, 200, { shiftKey: true });
    release(150, 200);
    expect(screen.getByText("2 notes selected")).toBeTruthy();

    // A row well above both notes, late in the clip.
    const y = Number(noteAt(container, 1).style.top.replace("px", "")) - 100;
    press(container.querySelector("[data-grid]")!, 400, y, { button: 2 });
    release(400, y);
    expect(screen.queryByText(/notes? selected/)).toBeNull();
    expect(history.session()!.notes).toHaveLength(2);
  });

  for (const button of [2, 0]) {
    it(`plays what sounds at the pointer on a ⌥ press with the ${button === 2 ? "right" : "left"} button, and adds no note`, () => {
      const { container, history } = renderWithHistory({ id: 1, start_bars: 0, length_bars: 2, notes: [
        { pitch: 60, start_beats: 0, length_beats: 2, velocity: 0.8 },
      ] });
      // An empty row well above the note, at a time the note sounds.
      const y = Number(noteAt(container, 0).style.top.replace("px", "")) - 100;
      container.querySelector("[data-grid]")!.dispatchEvent(pointerEvent("pointerdown", { clientX: 150, clientY: y, button, altKey: true }));
      expect(lastSoundedPitches()).toEqual([60]);
      release(150, y);
      expect(history.session()!.notes).toHaveLength(1);
    });
  }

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

  it("plays a note moved with the arrow keys where it lands, also when only its time changes", () => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    try {
      const { container } = renderWithHistory({ id: 1, start_bars: 0, length_bars: 2, notes: [
        { pitch: 60, start_beats: 1, length_beats: 1, velocity: 0.8 },
      ] });
      press(noteAt(container, 0), 150, 200);
      release(150, 200);
      const preview = previews[previews.length - 1]!;
      vi.advanceTimersByTime(1000);
      preview.setSounding.mockClear();

      key({ key: "ArrowUp", altKey: true });
      expect(lastSoundedPitches()).toEqual([61]);

      // The same pitch again: released, then started again.
      now += 50;
      key({ key: "ArrowRight" });
      expect((preview as unknown as { stopAll: ReturnType<typeof vi.fn> }).stopAll).toHaveBeenCalled();
      preview.setSounding.mockClear();
      vi.advanceTimersByTime(20);
      expect(lastSoundedPitches()).toEqual([61]);

      // It stops a moment later.
      const stopAll = (preview as unknown as { stopAll: ReturnType<typeof vi.fn> }).stopAll;
      stopAll.mockClear();
      vi.advanceTimersByTime(300);
      expect(stopAll).toHaveBeenCalled();
    } finally {
      vi.useRealTimers();
    }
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

  it("undoes each quick click of a note tool as its own step", () => {
    const { history } = renderWithHistory({ id: 1, start_bars: 0, length_bars: 2, notes: [
      { pitch: 48, start_beats: 0, length_beats: 1, velocity: 0.8 },
    ] });
    fireEvent.click(screen.getByRole("button", { name: "Piano roll settings" }));
    fireEvent.click(screen.getByRole("button", { name: "Note tools" }));
    fireEvent.click(screen.getByRole("button", { name: "−10%" }));
    now += 50;
    fireEvent.click(screen.getByRole("button", { name: "−10%" }));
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

  it("shows step mode that drum view turned on and turns it off in one click", () => {
    const { container, clip } = renderRoll(twoNotes(), { drumView: true });
    fireEvent.click(chip("Step mode"));

    expect(within(modes()).queryByRole("button", { name: "Step mode" })).toBeNull();
    press(noteAt(container, 0), 50, 200);
    release(50, 200);
    expect(clip().notes).toHaveLength(2);
  });

  it("shows the chord stamp and turns it off", () => {
    const onChangeChord = vi.fn();
    renderRoll(twoNotes(), { chordName: "Major", onChangeChord });
    fireEvent.click(chip("Chord: Major"));
    expect(onChangeChord).toHaveBeenCalledWith("—");
  });

  it("shows the scale that snaps clicks and turns it off", () => {
    const onChangeScale = vi.fn();
    renderRoll(twoNotes(), { scaleName: "Major (Ionian)", onChangeScale });
    fireEvent.click(chip("Scale: C Major (Ionian)"));
    expect(onChangeScale).toHaveBeenCalledWith(0, "Chromatic");
  });

  it("shows musical typing while it is on and turns it off", () => {
    renderRoll(twoNotes());
    fireEvent.click(screen.getByRole("button", { name: "Piano roll settings" }));
    fireEvent.click(screen.getByRole("button", { name: "Entry" }));
    fireEvent.click(screen.getByRole("button", { name: /Typing/ }));
    fireEvent.click(chip("Typing"));
    expect(within(modes()).queryByRole("button", { name: "Typing" })).toBeNull();
  });

  it("shows step input while it is on and turns it off", () => {
    renderRoll(twoNotes());
    fireEvent.click(screen.getByRole("button", { name: "Piano roll settings" }));
    fireEvent.click(screen.getByRole("button", { name: "Entry" }));
    fireEvent.click(screen.getByRole("button", { name: "Step In" }));
    fireEvent.click(chip("Step input"));
    expect(within(modes()).queryByRole("button", { name: "Step input" })).toBeNull();
  });
});

describe("PianoRoll note effects dock", () => {
  afterEach(() => {
    cleanup();
    Reflect.deleteProperty(document, "elementFromPoint");
  });

  it("says what the effect buttons count", () => {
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

  it("adds an effect only where it is missing, keeps tuned values and opens nothing", () => {
    const tuned = { rate: { kind: "hz" as const, value: 5.7 }, depth: { from: 3, to: 42, curve: "linear" as const } };
    const { clip } = renderRoll({ id: 1, start_bars: 0, length_bars: 1, notes: [
      { pitch: 60, start_beats: 0, length_beats: 1, velocity: 0.8, expression: { vibrato: tuned } },
      { pitch: 64, start_beats: 1, length_beats: 1, velocity: 0.8 },
    ] });
    const vibrato = screen.getByRole("button", { name: "Vibrato" });
    expect(vibrato.getAttribute("aria-pressed")).toBe("false");

    fireEvent.click(vibrato);
    expect(clip().notes[0]?.expression?.vibrato).toEqual(tuned);
    expect(clip().notes[1]?.expression?.vibrato?.depth.to).toBe(30);
    expect(vibrato.getAttribute("aria-pressed")).toBe("true");
    expect(screen.queryByRole("region", { name: "Note expression" })).toBeNull();
    expect(screen.getByText("All 2 notes")).toBeTruthy();

    fireEvent.click(vibrato);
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

  it("does not write a played note above C8 in step input and says so", () => {
    let midi: ((ev: MidiEvent) => void) | null = null;
    const { clip } = renderRoll({ id: 1, start_bars: 0, length_bars: 1, notes: [] }, {
      onRegisterMidi: (handler) => { midi = handler; },
    });
    fireEvent.click(screen.getByRole("button", { name: "Piano roll settings" }));
    fireEvent.click(screen.getByRole("button", { name: "Entry" }));
    fireEvent.click(screen.getByRole("button", { name: "Step In" }));
    const noteOn = (note: number): MidiEvent => ({ kind: "on", note, velocity: 100, channel: 0, controller: 0, value: 0, bend: 8192 });
    midi!(noteOn(120));
    midi!(noteOn(60));
    expect(clip().notes.map((n) => n.pitch)).toEqual([60]);
    expect(toastList().map((t) => t.message)).toEqual(["1 note did not fit between C0 and C8."]);
  });

  it("selects the originals and their octave copies so doubling can be repeated", () => {
    const { clip } = renderRoll({ id: 1, start_bars: 0, length_bars: 1, notes: [
      { pitch: 60, start_beats: 0, length_beats: 1, velocity: 0.8 },
    ] });
    fireEvent.click(screen.getByRole("button", { name: "Piano roll settings" }));
    fireEvent.click(screen.getByRole("button", { name: "Note tools" }));
    fireEvent.click(screen.getByRole("button", { name: "Double ↑oct" }));
    expect(clip().notes.map((n) => n.pitch)).toEqual([60, 72]);
    expect(screen.getByText("2 notes selected")).toBeTruthy();
  });

  it("does not add octave copies above C8 and says so", () => {
    const { clip } = renderRoll({ id: 1, start_bars: 0, length_bars: 1, notes: [
      { pitch: 100, start_beats: 0, length_beats: 1, velocity: 0.8 },
      { pitch: 60, start_beats: 1, length_beats: 1, velocity: 0.8 },
    ] });
    fireEvent.click(screen.getByRole("button", { name: "Piano roll settings" }));
    fireEvent.click(screen.getByRole("button", { name: "Note tools" }));
    fireEvent.click(screen.getByRole("button", { name: "Double ↑oct" }));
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

describe("PianoRoll opens at the rows that suit the sound", () => {
  beforeEach(() => {
    vi.stubGlobal("requestAnimationFrame", (callback: FrameRequestCallback) => {
      callback(0);
      return 1;
    });
  });
  afterEach(() => {
    cleanup();
    vi.unstubAllGlobals();
  });
  const SAW_BASS = "saw(@pitch) -> lpf(700, 0.45) -> adsr(0.003, 0.3, 0.6, 0.12)";
  const SYNTH_KICK = "sine(@pitch) -> drive(0.3) -> amp(2.0) -> adsr(0.001, 0.3, 0.0, 0.05)";
  /** The pitch of the row at the middle of the note grid's view. */
  const middlePitch = (container: HTMLElement) => {
    const scroller = container.querySelector<HTMLElement>("[data-grid]")!.parentElement!;
    return 108 - Math.floor((scroller.scrollTop + scroller.clientHeight / 2) / 18);
  };
  const empty = (): Clip => ({ id: 1, start_bars: 0, length_bars: 1, notes: [] });

  it("opens an empty bass phrase around C2", () => {
    const { container } = renderRoll(empty(), { soundName: "Saw Bass", instrument: SAW_BASS });
    expect(middlePitch(container)).toBe(36);
  });

  it("opens a phrase with notes on its notes", () => {
    const { container } = renderRoll(
      { id: 1, start_bars: 0, length_bars: 1, notes: [{ pitch: 72, start_beats: 0, length_beats: 1, velocity: 0.8 }] },
      { soundName: "Saw Bass", instrument: SAW_BASS },
    );
    expect(middlePitch(container)).toBe(72);
  });

  it("shows a kick as one row of steps that toggle hits on C2", () => {
    const { clip } = renderRoll(empty(), { soundName: "Synth Kick", instrument: SYNTH_KICK });
    const row = screen.getByRole("group", { name: "Synth Kick steps" });
    const steps = within(row).getAllByRole("button", { name: /^Step / });
    expect(steps).toHaveLength(16);

    fireEvent.click(steps[4]!);
    expect(clip().notes).toEqual([{ pitch: 36, start_beats: 1, length_beats: 0.25, velocity: 0.8 }]);
    expect(steps[4]!.getAttribute("aria-pressed")).toBe("true");

    fireEvent.click(steps[4]!);
    expect(clip().notes).toEqual([]);
  });

  it("switches a kick phrase from steps to keys and back", () => {
    const { container } = renderRoll(empty(), { soundName: "Synth Kick", instrument: SYNTH_KICK });
    fireEvent.click(screen.getByRole("button", { name: "Show keys" }));
    expect(screen.queryByRole("group", { name: "Synth Kick steps" })).toBeNull();
    expect(middlePitch(container)).toBe(36);

    fireEvent.click(screen.getByRole("button", { name: "Show steps" }));
    expect(screen.getByRole("group", { name: "Synth Kick steps" })).not.toBeNull();
  });

  const KIT = `kit {
  C2: pad("Kick", kick(0.72)),
  D2: pad("Snare", snare(0.58)),
  F#2: pad("Closed hat", hat(0.035)),
}`;

  it("shows a kit as one row of steps per pad, named after the pad", () => {
    renderRoll(empty(), { soundName: "Drum kit", instrument: KIT, drumView: true });
    for (const name of ["Kick", "Snare", "Closed hat"]) {
      expect(within(screen.getByRole("group", { name: `${name} steps` })).getAllByRole("button", { name: /^Step / })).toHaveLength(16);
    }
  });

  it("writes a click on a kit row as a hit on that pad's pitch", () => {
    const { clip } = renderRoll(empty(), { soundName: "Drum kit", instrument: KIT, drumView: true });
    const step = (pad: string, index: number) =>
      within(screen.getByRole("group", { name: `${pad} steps` })).getAllByRole("button", { name: /^Step / })[index]!;
    fireEvent.click(step("Kick", 0));
    fireEvent.click(step("Closed hat", 2));
    fireEvent.click(step("Snare", 4));
    expect(clip().notes.map((n) => [n.pitch, n.start_beats])).toEqual([[36, 0], [42, 0.5], [38, 1]]);
    fireEvent.click(step("Closed hat", 2));
    expect(clip().notes.map((n) => n.pitch)).toEqual([36, 38]);
  });

  it("sets a hit's velocity by dragging it up or down, as one undo step", () => {
    const opened = vi.fn();
    const closed = vi.fn();
    const { clip } = renderRoll(
      { id: 1, start_bars: 0, length_bars: 1, notes: [{ pitch: 36, start_beats: 0, length_beats: 0.25, velocity: 0.5 }] },
      { soundName: "Drum kit", instrument: KIT, onOpenUndoStep: opened, onCloseUndoStep: closed },
    );
    const hit = within(screen.getByRole("group", { name: "Kick steps" })).getAllByRole("button", { name: /^Step / })[0]!;
    fireEvent.pointerDown(hit, { button: 0, clientY: 100, pointerId: 1 });
    fireEvent.pointerMove(hit, { clientY: 70, pointerId: 1 });
    fireEvent.pointerUp(hit, { clientY: 70, pointerId: 1 });
    fireEvent.click(hit);
    expect(clip().notes).toHaveLength(1);
    expect(clip().notes[0]!.velocity).toBeCloseTo(0.75);
    expect(opened).toHaveBeenCalledTimes(1);
    expect(closed).toHaveBeenCalledTimes(1);
    fireEvent.keyDown(hit, { key: "ArrowDown" });
    expect(clip().notes[0]!.velocity).toBeCloseTo(0.7);
  });

  it("shows keys for a kit phrase with a note on a row without a pad", () => {
    renderRoll(
      { id: 1, start_bars: 0, length_bars: 1, notes: [{ pitch: 40, start_beats: 0, length_beats: 1, velocity: 0.8 }] },
      { soundName: "Drum kit", instrument: KIT },
    );
    expect(screen.queryByRole("group", { name: "Kick steps" })).toBeNull();
    expect(screen.getByRole<HTMLButtonElement>("button", { name: "Show steps" }).disabled).toBe(true);
  });

  it("shows keys for a kick phrase with notes on other rows, so none are hidden", () => {
    renderRoll(
      { id: 1, start_bars: 0, length_bars: 1, notes: [{ pitch: 60, start_beats: 0, length_beats: 1, velocity: 0.8 }] },
      { soundName: "Synth Kick", instrument: SYNTH_KICK },
    );
    expect(screen.queryByRole("group", { name: "Synth Kick steps" })).toBeNull();
  });
});

describe("the piano roll's width", () => {
  const width = Object.getOwnPropertyDescriptor(HTMLElement.prototype, "clientWidth");
  beforeEach(() => {
    Object.defineProperty(HTMLElement.prototype, "clientWidth", { configurable: true, get() { return (this as HTMLElement).classList.contains("overflow-auto") ? 1000 : 0; } });
  });
  afterEach(() => { if (width) Object.defineProperty(HTMLElement.prototype, "clientWidth", width); });

  it("fits a phrase to the roll when it opens and when its length changes", async () => {
    const onSetZoom = vi.fn();
    const { setClip } = renderRoll({ id: 1, start_bars: 0, length_bars: 1, notes: [] }, { onSetZoom });
    await Promise.resolve();
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(onSetZoom).toHaveBeenLastCalledWith(expect.closeTo((1000 - 8) / 4, 0));
    setClip((c) => ({ ...c, length_bars: 2 }));
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(onSetZoom).toHaveBeenLastCalledWith(expect.closeTo((1000 - 8) / 8, 0));
  });

  it("keeps a zoom the person made after the phrase opened", async () => {
    const onSetZoom = vi.fn();
    const { container, setClip } = renderRoll({ id: 1, start_bars: 0, length_bars: 1, notes: [] }, { onSetZoom, onZoomBy: vi.fn() });
    await new Promise((resolve) => setTimeout(resolve, 0));
    const calls = onSetZoom.mock.calls.length;
    fireEvent.wheel(container.querySelector(".overflow-auto")!, { deltaY: -50, ctrlKey: true, clientX: 100 });
    setClip((c) => ({ ...c, length_bars: 2 }));
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(onSetZoom.mock.calls.length).toBe(calls);
  });

  it("gives the grid the keyboard after a press in it", () => {
    const { container } = renderRoll({ id: 1, start_bars: 0, length_bars: 1, notes: [] }, { phraseMode: true, onChangePhraseLength: vi.fn() });
    const bars = screen.getByLabelText("Phrase length in bars");
    bars.focus();
    const grid = container.querySelector<HTMLElement>(".overflow-auto")!;
    fireEvent.pointerDown(grid, { button: 0, clientX: 50, clientY: 50, pointerId: 1 });
    expect(document.activeElement).toBe(grid);
  });
});
