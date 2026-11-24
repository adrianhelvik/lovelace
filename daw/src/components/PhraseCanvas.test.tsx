// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from "@solidjs/testing-library";
import { batch, createSignal, mergeProps } from "solid-js";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { ProjectDocument, Session } from "../types";
import { closeContextMenu, contextMenu, type MenuItem } from "../contextMenu";
import { choiceDialog, closeChoiceDialog } from "../choiceDialog";
import ChoiceDialogHost from "./ChoiceDialogHost";
import PhraseCanvas, { type PhraseCanvasProps } from "./PhraseCanvas";
import UiIcon from "./UiIcon";
import { render as renderIcon } from "solid-js/web";
import { songRegionSize } from "./songRegionGeometry";

const INSTRUMENT_MIME = "application/x-lovelace-instrument";

class Transfer {
  data = new Map<string, string>();
  effectAllowed = "none";
  get types() { return [...this.data.keys()]; }
  getData(type: string) { return this.data.get(type) ?? ""; }
  setData(type: string, value: string) { this.data.set(type, value); }
}
function pointer(type: string, x: number, y: number, options: MouseEventInit = {}) {
  const event = new MouseEvent(type, { bubbles: true, cancelable: true, button: 0, clientX: x, clientY: y, ...options });
  Object.defineProperty(event, "pointerId", { value: 4 });
  return event;
}
function dragEvent(type: string, transfer: Transfer, x: number, y: number) {
  const event = new MouseEvent(type, { bubbles: true, cancelable: true, clientX: x, clientY: y });
  Object.defineProperty(event, "dataTransfer", { value: transfer });
  return event;
}
function fixture() {
  // The fixture's sound sits on the shelf as a library sound.
  const instruments = [{ id: 2, name: "Soft Pulse", expression: "sine(0.4)", kind: "melodic" as const, library: true }];
  const patterns = [{ id: 7, name: "Night Figure", notes: [{ pitch: 60, start_beats: 0, length_beats: 1, velocity: .8 }], length_beats: 4, instrument_id: 2, canvas_position: { x: 20, y: 30 } }];
  const song = { id: 1, name: "First Light", canvas_position: { x: 300, y: 40 }, bpm: 120, time_signature: [4, 4] as [number, number], tracks: [{ id: 11, name: "Lead", instrument: "sine()", clips: [{ id: 31, start_bars: 1, length_bars: 2, notes: [], pattern_id: 7 }] }] };
  const session: Session = { bpm: 120, time_signature: [4, 4], instruments, patterns, tracks: song.tracks };
  const project: ProjectDocument = { schema_version: 2, patterns, instruments, imports: [], graph_synths: [], next_song_id: 2, songs: [song], loose_placements: [{ id: 9, canvas_position: { x: 20, y: 30 }, beats_per_bar: 4, clip: { id: 9, start_bars: 0, length_bars: 1, notes: patterns[0]!.notes, pattern_id: 7, loop_unit_beats: 4, name: "Night Figure" } }] };
  return { session, project };
}
function setup(overrides: Partial<PhraseCanvasProps> = {}) {
  const { session, project } = fixture();
  const calls = { create: vi.fn(), edit: vi.fn(), editSong: vi.fn(), audition: vi.fn(), transfer: vi.fn(), rename: vi.fn(), moveSong: vi.fn(), openSong: vi.fn(), focusSong: vi.fn(), dropInstrument: vi.fn(), assign: vi.fn(), choose: vi.fn(), place: vi.fn(), seek: vi.fn(),
    select: vi.fn(), duplicate: vi.fn(), usage: vi.fn(), makePrivate: vi.fn(), deletePhrase: vi.fn(), removeCard: vi.fn(),
    deleteSong: vi.fn(), duplicateSong: vi.fn(), playSong: vi.fn(), editInstrument: vi.fn(), renameInstrument: vi.fn(), duplicateInstrument: vi.fn(), deleteInstrument: vi.fn(),
    dropExpression: vi.fn(), assignExpression: vi.fn() };
  const props: PhraseCanvasProps = {
    session, project, onCreatePhrase: calls.create, onEditPhrase: calls.edit,
    onAuditionPlacement: calls.audition, onAssignInstrument: calls.assign,
    onDuplicatePhrase: calls.duplicate, onMakeInstrumentPrivate: calls.makePrivate, onAddInstrument: vi.fn(), onEditInstrument: calls.editInstrument,
    onSelectPhrase: calls.select, onShowPhraseUsage: calls.usage, onDeletePhrase: calls.deletePhrase, onRemovePhraseCard: calls.removeCard,
    onDeleteSong: calls.deleteSong, onDuplicateSong: calls.duplicateSong, onAuditionSong: calls.playSong,
    onRenameInstrument: calls.renameInstrument, onDuplicateInstrument: calls.duplicateInstrument, onDeleteInstrument: calls.deleteInstrument,
    onDropInstrumentExpression: calls.dropExpression, onAssignInstrumentExpression: calls.assignExpression,
    onTransferPlacement: calls.transfer, onRenamePhrase: calls.rename, onRenameSong: vi.fn(), onMoveSong: calls.moveSong, onOpenSong: calls.openSong,
    onEditSongPlacement: calls.editSong,
    onFocusSong: calls.focusSong, onDropInstrumentInSong: calls.dropInstrument, onChoosePhraseSound: calls.choose,
    onPlacePhraseInSong: calls.place, onSeekSong: calls.seek,
  };
  const merged = mergeProps(props, overrides);
  const result = render(() => <PhraseCanvas {...merged} />);
  const canvas = result.getByLabelText<HTMLDivElement>("Open phrase workspace");
  vi.spyOn(canvas, "getBoundingClientRect").mockReturnValue({ left: 196, top: 0, right: 996, bottom: 500, width: 800, height: 500, x: 196, y: 0, toJSON: () => ({}) });
  return { ...result, calls, canvas };
}
afterEach(() => { cleanup(); closeContextMenu(); closeChoiceDialog(); vi.restoreAllMocks(); vi.useRealTimers(); });
function menuLabels() {
  return contextMenu()!.items.filter((item): item is Extract<MenuItem, { type: "item" }> => item.type === "item").map((item) => item.label);
}
function menuEntry(label: string) {
  const item = contextMenu()!.items.find((entry) => entry.type === "item" && entry.label === label);
  if (item?.type !== "item") throw new Error(`Menu item ${label} missing`);
  return item;
}

describe("PhraseCanvas point resolver", () => {
  it("maps a point outside the canvas to the nearest edge only when asked to clamp", () => {
    let resolve: Parameters<NonNullable<PhraseCanvasProps["onRegisterCanvasPointResolver"]>>[0] = null;
    setup({ active: true, onRegisterCanvasPointResolver: (resolver) => { resolve = resolver; } });
    // The canvas spans 196 to 996 across and 0 to 500 down.
    expect(resolve!(1100, 250)).toBeNull();
    expect(resolve!(1100, 250, { clamp: true })).toEqual(resolve!(996, 250));
    expect(resolve!(20, 900, { clamp: true })).toEqual(resolve!(196, 500));
    expect(resolve!(400, 250, { clamp: true })).toEqual(resolve!(400, 250));
  });
});

describe("PhraseCanvas occurrences and regions", () => {
  it("bounds a saved view against the newly opened project after the hidden canvas becomes visible", async () => {
    const { session, project: first } = fixture();
    const second: ProjectDocument = { ...first,
      loose_placements: [{ ...first.loose_placements![0]!, canvas_position: { x: -800, y: -400 } }],
      songs: [],
    };
    const [project, setProject] = createSignal(first);
    const [active, setActive] = createSignal(false);
    const [view, setView] = createSignal({ x: 0, y: 0, zoom: 1 });
    const [resetKey, setResetKey] = createSignal(0);
    const onViewChange = vi.fn();
    const result = render(() => <PhraseCanvas session={session} project={project()} active={active()}
      initialView={view()} viewResetKey={resetKey()} boundInitialView onViewChange={onViewChange}
      onCreatePhrase={() => {}} onEditPhrase={() => {}}
      onAssignInstrument={() => {}}
      onDuplicatePhrase={() => {}} onMakeInstrumentPrivate={() => {}} onAddInstrument={() => {}}
      onEditInstrument={() => {}} />);
    const canvas = result.getByLabelText<HTMLDivElement>("Open phrase workspace");
    let visible = false;
    vi.spyOn(canvas, "getBoundingClientRect").mockImplementation(() => ({ left: 0, top: 0,
      right: visible ? 800 : 0, bottom: visible ? 500 : 0, width: visible ? 800 : 0,
      height: visible ? 500 : 0, x: 0, y: 0, toJSON: () => ({}) }));

    batch(() => {
      setProject(second);
      setView({ x: 5000, y: 3000, zoom: 1 });
      setResetKey(1);
    });
    visible = true;
    setActive(true);
    await waitFor(() => expect(onViewChange).toHaveBeenLastCalledWith({ x: 1098, y: 587, zoom: 1 }));
  });
  it("returns to the nearest item when reopening a canvas panned into empty space", async () => {
    const { session, project } = fixture();
    const [active, setActive] = createSignal(true);
    const onViewChange = vi.fn();
    const result = render(() => <PhraseCanvas session={session} project={{ ...project, songs: [] }} active={active()}
      initialView={{ x: 5000, y: 3000, zoom: 1 }} onViewChange={onViewChange}
      onCreatePhrase={() => {}} onEditPhrase={() => {}}
      onAssignInstrument={() => {}}
      onDuplicatePhrase={() => {}} onMakeInstrumentPrivate={() => {}} onAddInstrument={() => {}}
      onEditInstrument={() => {}} />);
    const canvas = result.getByLabelText<HTMLDivElement>("Open phrase workspace");
    vi.spyOn(canvas, "getBoundingClientRect").mockReturnValue({ left: 0, top: 0, right: 800,
      bottom: 500, width: 800, height: 500, x: 0, y: 0, toJSON: () => ({}) });

    setActive(false);
    setActive(true);
    await waitFor(() => expect(onViewChange).toHaveBeenLastCalledWith({ x: 278, y: 157, zoom: 1 }));
  });
  it("places the first sound in a song and opens the created melody", () => {
    const { session, project } = fixture();
    session.patterns = [];
    project.patterns = [];
    project.loose_placements = [];
    project.songs[0]!.tracks = [];
    const drop = vi.fn(() => ({ trackId: 12, clipId: 44 }));
    const edit = vi.fn();
    setup({ session, project, onDropInstrumentInSong: drop, onEditSongPlacement: edit });

    fireEvent.click(screen.getByRole("button", { name: "Start a phrase with Soft Pulse" }));
    expect(drop).toHaveBeenCalledWith({ id: 2 }, 1);
    expect(edit).toHaveBeenCalledWith(1, 12, 44);
  });

  it("puts a phrase made with a sound's plus button into the only song, at bar 1, and opens it", () => {
    const drop = vi.fn(() => ({ trackId: 12, clipId: 44 }));
    const edit = vi.fn();
    const { calls } = setup({ onDropInstrumentInSong: drop, onEditSongPlacement: edit });

    fireEvent.click(screen.getByRole("button", { name: "Create phrase with Soft Pulse" }));
    expect(drop).toHaveBeenCalledWith({ id: 2 }, 1);
    expect(edit).toHaveBeenCalledWith(1, 12, 44);
    expect(calls.create).not.toHaveBeenCalled();
  });

  it("keeps a phrase made with the plus button loose when the canvas holds two songs", () => {
    const { session, project } = fixture();
    project.songs = [...project.songs, { ...project.songs[0]!, id: 2, name: "Second", canvas_position: { x: 300, y: 400 } }];
    const drop = vi.fn();
    const { calls } = setup({ session, project, onDropInstrumentInSong: drop });

    fireEvent.click(screen.getByRole("button", { name: "Create phrase with Soft Pulse" }));
    expect(drop).not.toHaveBeenCalled();
    expect(calls.create).toHaveBeenCalledWith(2, expect.any(Object));
  });

  it("renders one loose occurrence and a full song region without a definition card", () => {
    const { canvas } = setup();
    expect(canvas.querySelectorAll("[data-loose-placement]")).toHaveLength(1);
    expect(canvas.querySelectorAll("[data-song-drop]")).toHaveLength(1);
    expect(canvas.querySelectorAll("[data-song-placement]")).toHaveLength(1);
    expect(canvas.querySelectorAll(".canvas-song-preview")).toHaveLength(0);
    expect(canvas.querySelectorAll("[data-phrase-id]")).toHaveLength(1);
  });

  it("selects a card or a clip in a song with a click, and opens it with a double-click or Enter", () => {
    const { canvas, calls } = setup();
    const card = canvas.querySelector<HTMLElement>("[data-loose-placement]")!;
    const placement = canvas.querySelector<HTMLElement>("[data-song-placement]")!;
    fireEvent.click(card);
    fireEvent.click(placement);
    expect(calls.select).toHaveBeenNthCalledWith(1, 7);
    expect(calls.select).toHaveBeenNthCalledWith(2, 7);
    expect(calls.edit).not.toHaveBeenCalled();
    expect(calls.editSong).not.toHaveBeenCalled();
    fireEvent.dblClick(card);
    fireEvent.dblClick(placement);
    expect(calls.edit).toHaveBeenCalledWith(7);
    expect(calls.editSong).toHaveBeenCalledWith(1, 11, 31);
    fireEvent.keyDown(card, { key: "Enter" });
    expect(calls.edit).toHaveBeenCalledTimes(2);
    expect(calls.openSong).not.toHaveBeenCalled();
  });

  it("shows which card is selected", () => {
    const [selected, setSelected] = createSignal<number | null>(null);
    const { canvas } = setup({ get selectedPhraseId() { return selected(); } });
    const card = canvas.querySelector<HTMLElement>("[data-loose-placement]")!;
    expect(card.dataset.selected).toBeUndefined();
    setSelected(7);
    expect(card.dataset.selected).toBe("true");
  });

  it("selects a song from its title without changing the active song, and opens it explicitly", () => {
    const { canvas, calls } = setup();
    const song = canvas.querySelector<HTMLElement>("[data-song-drop]")!;
    fireEvent.click(song.querySelector("[data-song-title]")!);
    expect(song.dataset.selected).toBe("true");
    expect(document.activeElement).toBe(song);
    expect(calls.focusSong).not.toHaveBeenCalled();
    expect(calls.openSong).not.toHaveBeenCalled();
    expect(calls.select).toHaveBeenLastCalledWith(null);
    fireEvent.dblClick(song.querySelector("header")!);
    expect(calls.openSong).toHaveBeenCalledTimes(1);
    fireEvent.keyDown(song, { key: "Enter" });
    expect(calls.openSong).toHaveBeenCalledTimes(2);
    fireEvent.click(screen.getByLabelText("Open advanced editor for First Light"));
    expect(calls.openSong).toHaveBeenCalledWith(1, expect.any(Object));
  });

  it("selects a song from its empty area without zooming or changing the active song", () => {
    const { canvas, calls } = setup();
    const before = canvas.querySelector<HTMLElement>(".canvas-world")!.style.transform;
    fireEvent.click(canvas.querySelector("[data-song-miniature]")!);
    expect(canvas.querySelector<HTMLElement>("[data-song-drop]")!.dataset.selected).toBe("true");
    expect(canvas.querySelector<HTMLElement>(".canvas-world")!.style.transform).toBe(before);
    expect(calls.focusSong).not.toHaveBeenCalled();
  });

  it("drags a song by its title, and a click on the title after the drag does not select it", () => {
    const { canvas, calls } = setup();
    const title = canvas.querySelector<HTMLElement>("[data-song-drop] [data-song-title]")!;
    title.dispatchEvent(pointer("pointerdown", 500, 60));
    window.dispatchEvent(pointer("pointermove", 550, 90));
    window.dispatchEvent(pointer("pointerup", 550, 90));
    fireEvent.click(title);
    expect(calls.moveSong).toHaveBeenCalledWith(1, { x: 350, y: 70 });
    expect(canvas.querySelector<HTMLElement>("[data-song-drop]")!.dataset.selected).toBeUndefined();
  });

  it("renames a loose melody from F2 and leaves spaces to the input", async () => {
    const { canvas, calls } = setup();
    const loose = canvas.querySelector<HTMLElement>("[data-loose-placement]")!;
    fireEvent.keyDown(loose, { key: "F2" });
    const input = screen.getByLabelText<HTMLInputElement>("Rename Night Figure", { selector: "input" });
    await Promise.resolve();
    expect(document.activeElement).toBe(input);
    fireEvent.input(input, { target: { value: "Night Figure II" } });
    fireEvent.keyDown(input, { key: " " });
    fireEvent.keyDown(input, { key: "Enter" });
    expect(calls.rename).toHaveBeenCalledTimes(1);
    expect(calls.rename).toHaveBeenCalledWith(7, "Night Figure II");
    expect(calls.audition).not.toHaveBeenCalled();
  });

  it("auditions the exact loose or placed occurrence from keyboard", () => {
    const { canvas, calls } = setup();
    fireEvent.keyDown(canvas.querySelector("[data-loose-placement]")!, { key: " " });
    fireEvent.keyDown(canvas.querySelector("[data-song-placement]")!, { key: " " });
    expect(calls.audition).toHaveBeenNthCalledWith(1, { kind: "loose", id: 9 });
    expect(calls.audition).toHaveBeenNthCalledWith(2, { kind: "song", songId: 1, trackId: 11, clipId: 31 });
  });

  it("keeps Space on a focused card or clip to the audition, so it does not also start the song", () => {
    const { canvas } = setup();
    const songPlayback = vi.fn();
    window.addEventListener("keydown", songPlayback);
    fireEvent.keyDown(canvas.querySelector("[data-loose-placement]")!, { key: " ", code: "Space" });
    fireEvent.keyDown(canvas.querySelector("[data-song-placement]")!, { key: " ", code: "Space" });
    window.removeEventListener("keydown", songPlayback);
    expect(songPlayback).not.toHaveBeenCalled();
  });

  it("shows Stop on the card or clip that is playing", () => {
    const [playing, setPlaying] = createSignal<PhraseCanvasProps["auditioningPlacement"]>(null);
    const { canvas, calls } = setup({ get auditioningPlacement() { return playing(); } });
    const card = canvas.querySelector<HTMLElement>("[data-loose-placement]")!;
    const placement = canvas.querySelector<HTMLElement>("[data-song-placement]")!;
    expect(card.querySelector("[aria-label='Play Night Figure']")).toBeTruthy();
    setPlaying({ kind: "loose", id: 9 });
    fireEvent.click(card.querySelector("[aria-label='Stop Night Figure']")!);
    expect(calls.audition).toHaveBeenCalledWith({ kind: "loose", id: 9 });
    expect(placement.querySelector("[aria-label='Play Night Figure']")).toBeTruthy();
    setPlaying({ kind: "song", songId: 1, trackId: 11, clipId: 31 });
    expect(placement.querySelector("[aria-label='Stop Night Figure']")).toBeTruthy();
    expect(card.querySelector("[aria-label='Play Night Figure']")).toBeTruthy();
  });

  it("moves a loose occurrence into negative canvas coordinates at zoom", () => {
    const { canvas, calls } = setup({ initialView: { x: 400, y: 200, zoom: 2 } });
    const loose = canvas.querySelector("[data-loose-placement]")!;
    loose.dispatchEvent(pointer("pointerdown", 650, 270));
    window.dispatchEvent(pointer("pointermove", 450, 150));
    window.dispatchEvent(pointer("pointerup", 450, 150));
    expect(calls.transfer).toHaveBeenCalledWith({ kind: "loose", id: 9 }, { kind: "loose", position: { x: -80, y: -30 } }, "move");
  });

  it("shows a free-space ghost and cancels an Escape drag without opening", () => {
    const { canvas, calls } = setup();
    const loose = canvas.querySelector("[data-loose-placement]")!;
    loose.dispatchEvent(pointer("pointerdown", 216, 30));
    window.dispatchEvent(pointer("pointermove", 300, 90));
    expect(canvas.querySelector("[data-loose-drag-preview]")).toBeTruthy();
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    fireEvent.click(loose);
    expect(calls.transfer).not.toHaveBeenCalled();
    expect(calls.edit).not.toHaveBeenCalled();
    expect(canvas.querySelector("[data-loose-drag-preview]")).toBeNull();
  });

  it("places a grabbed occurrence at its origin inside a song", () => {
    const { canvas, calls } = setup();
    const region = canvas.querySelector("[data-song-drop]")!;
    Object.defineProperty(document, "elementFromPoint", { configurable: true, value: () => region });
    const loose = canvas.querySelector("[data-loose-placement]")!;
    loose.dispatchEvent(pointer("pointerdown", 226, 40)); // 10px inside the occurrence
    window.dispatchEvent(pointer("pointermove", 620, 154));
    window.dispatchEvent(pointer("pointerup", 620, 154));
    expect(calls.transfer).toHaveBeenCalledWith({ kind: "loose", id: 9 }, { kind: "song", songId: 1, startBeats: 8, y: 40 }, "move");
  });

  it("creates a phrase from a sound dropped from the browser on empty canvas", () => {
    const { canvas, calls } = setup();
    const transfer = new Transfer(); transfer.setData(INSTRUMENT_MIME, "saw(@pitch)"); transfer.setData("application/x-lovelace-instrument-name", "Saw Lead");
    canvas.dispatchEvent(dragEvent("drop", transfer, 296, 80));
    expect(calls.dropExpression).toHaveBeenCalledWith("saw(@pitch)", { x: 100, y: 80 }, "Saw Lead");
  });

  it("searches placed melodies by name and focuses their actual region", () => {
    const { canvas, calls } = setup({ project: { ...fixture().project, loose_placements: [] } });
    fireEvent.click(screen.getByLabelText("Find a phrase or song"));
    const input = screen.getByLabelText("Search phrases and songs");
    fireEvent.input(input, { target: { value: "Night Figure" } });
    fireEvent.keyDown(input, { key: "Enter" });
    expect(document.activeElement).toBe(canvas.querySelector("[data-song-placement]"));
    expect(calls.edit).not.toHaveBeenCalled();
  });

  it("fits all content with its own button and shows the zoom separately", () => {
    setup();
    expect(screen.getByLabelText("Fit all phrases").textContent).toBe("");
    expect(screen.getByText("100%")).toBeTruthy();
  });

  it("fits a distant region while keeping negative positions visible", () => {
    const project = fixture().project;
    project.songs[0]!.canvas_position = { x: 2000, y: -300 };
    const { canvas } = setup({ project });
    fireEvent.click(screen.getByLabelText("Fit all phrases"));
    const transform = canvas.querySelector<HTMLElement>(".canvas-world")!.style.transform;
    expect(transform).toContain("scale(");
    expect(transform).not.toBe("translate(0px, 0px) scale(1)");
  });

  it("Alt-drags a loose occurrence as a copy without opening its editor", () => {
    const { canvas, calls } = setup();
    const loose = canvas.querySelector<HTMLElement>("[data-loose-placement]")!;
    Object.defineProperty(document, "elementFromPoint", { configurable: true, value: () => canvas.querySelector("[data-song-drop]") });
    loose.dispatchEvent(pointer("pointerdown", 226, 40, { altKey: true }));
    window.dispatchEvent(pointer("pointermove", 620, 154, { altKey: true }));
    window.dispatchEvent(pointer("pointerup", 620, 154, { altKey: true }));
    fireEvent.click(loose);
    expect(calls.transfer).toHaveBeenCalledWith({ kind: "loose", id: 9 }, expect.objectContaining({ kind: "song", songId: 1 }), "copy");
    expect(calls.edit).not.toHaveBeenCalled();
    expect(calls.editSong).not.toHaveBeenCalled();
  });

  it("repeats a placed occurrence from its nested button without dragging or editing", () => {
    const { calls } = setup();
    const repeat = screen.getByLabelText("Repeat Night Figure");
    repeat.dispatchEvent(pointer("pointerdown", 600, 110));
    window.dispatchEvent(pointer("pointerup", 600, 110));
    fireEvent.click(repeat);
    expect(calls.transfer).toHaveBeenCalledWith({ kind: "song", songId: 1, trackId: 11, clipId: 31 },
      { kind: "song", songId: 1, startBeats: 12, y: 0 }, "repeat");
    expect(calls.editSong).not.toHaveBeenCalled();
    expect(calls.moveSong).not.toHaveBeenCalled();
  });

  it("cancels occurrence drags on pointercancel, blur, and unmount", () => {
    const { canvas, calls, unmount } = setup();
    const loose = canvas.querySelector<HTMLElement>("[data-loose-placement]")!;
    for (const cancel of [() => window.dispatchEvent(pointer("pointercancel", 300, 90)), () => window.dispatchEvent(new Event("blur"))]) {
      loose.dispatchEvent(pointer("pointerdown", 216, 30));
      window.dispatchEvent(pointer("pointermove", 300, 90));
      cancel();
      window.dispatchEvent(pointer("pointerup", 300, 90));
    }
    loose.dispatchEvent(pointer("pointerdown", 216, 30));
    window.dispatchEvent(pointer("pointermove", 300, 90));
    unmount();
    window.dispatchEvent(pointer("pointerup", 300, 90));
    expect(calls.transfer).not.toHaveBeenCalled();
  });

  it("assigns a shelf sound to a melody under a pointer drop", () => {
    const { canvas, calls } = setup();
    const loose = canvas.querySelector<HTMLElement>("[data-loose-placement]")!;
    Object.defineProperty(document, "elementFromPoint", { configurable: true, value: () => loose });
    screen.getByLabelText("Project instruments").querySelector<HTMLElement>("[data-instrument-id]")!.dispatchEvent(pointer("pointerdown", 100, 50));
    window.dispatchEvent(pointer("pointermove", 300, 100));
    window.dispatchEvent(pointer("pointerup", 300, 100));
    expect(calls.assign).toHaveBeenCalledWith(7, 2);
    expect(calls.create).not.toHaveBeenCalled();
  });

  it("assigns a sound dropped from the browser to the phrase under the pointer", () => {
    const { canvas, calls } = setup();
    const loose = canvas.querySelector<HTMLElement>("[data-loose-placement]")!;
    Object.defineProperty(document, "elementFromPoint", { configurable: true, value: () => loose });
    const transfer = new Transfer(); transfer.setData(INSTRUMENT_MIME, "saw(@pitch)"); transfer.setData("application/x-lovelace-instrument-name", "Saw Lead");
    canvas.dispatchEvent(dragEvent("drop", transfer, 296, 80));
    expect(calls.assignExpression).toHaveBeenCalledWith(7, "saw(@pitch)", "Saw Lead");
    expect(calls.dropExpression).not.toHaveBeenCalled();
  });

  it("offers New phrase and New song at empty canvas context, using the clicked position", () => {
    const createSong = vi.fn();
    const { canvas, calls } = setup({ onCreateSong: createSong });
    fireEvent.contextMenu(canvas, { clientX: 296, clientY: 80 });
    const items = contextMenu()!.items.filter(item => item.type === "item");
    expect(items.map(item => item.label)).toEqual(["New phrase…", "New song"]);
    items.find(item => item.label === "New phrase…")!.onSelect();
    fireEvent.click(screen.getByLabelText("Create phrase with Soft Pulse here"));
    expect(calls.create).toHaveBeenCalledWith(2, { x: 100, y: 80 });
    fireEvent.contextMenu(canvas, { clientX: 396, clientY: 180 });
    const newSong = contextMenu()!.items.find(item => item.type === "item" && item.label === "New song");
    if (newSong?.type !== "item") throw new Error("New song command missing");
    newSong.onSelect();
    expect(createSong).toHaveBeenCalledWith({ x: 200, y: 180 });
  });

  it("moves a song from its blank header but leaves explicit controls independent", () => {
    const { canvas, calls } = setup();
    const header = canvas.querySelector<HTMLElement>("[data-song-drop] header")!;
    header.dispatchEvent(pointer("pointerdown", 500, 60));
    window.dispatchEvent(pointer("pointermove", 550, 90));
    window.dispatchEvent(pointer("pointerup", 550, 90));
    expect(calls.moveSong).toHaveBeenCalledWith(1, { x: 350, y: 70 });
    expect(calls.openSong).not.toHaveBeenCalled();
    const advanced = screen.getByLabelText("Open advanced editor for First Light");
    advanced.dispatchEvent(pointer("pointerdown", 500, 60));
    window.dispatchEvent(pointer("pointerup", 500, 60));
    fireEvent.click(advanced);
    expect(calls.moveSong).toHaveBeenCalledTimes(1);
    expect(calls.openSong).toHaveBeenCalledTimes(1);
  });

  it("drags blank song content without focusing or activating nested controls", () => {
    const { canvas, calls } = setup();
    const body = canvas.querySelector<HTMLElement>("[data-song-miniature]")!;
    body.dispatchEvent(pointer("pointerdown", 500, 200));
    window.dispatchEvent(pointer("pointermove", 550, 230));
    window.dispatchEvent(pointer("pointerup", 550, 230));
    fireEvent.click(body);
    expect(calls.moveSong).toHaveBeenCalledWith(1, { x: 350, y: 70 });
    expect(calls.focusSong).not.toHaveBeenCalled();
    expect(calls.openSong).not.toHaveBeenCalled();
  });

  it("wheel zoom over a song focuses that region without opening the advanced editor", () => {
    const { canvas, calls } = setup({ initialView: { x: 0, y: 0, zoom: 1 } });
    const region = canvas.querySelector<HTMLElement>("[data-song-drop]")!;
    const wheel = new WheelEvent("wheel", { bubbles: true, cancelable: true, ctrlKey: true, deltaY: -500, clientX: 500, clientY: 100 });
    region.dispatchEvent(wheel);
    expect(wheel.defaultPrevented).toBe(true);
    expect(calls.focusSong).toHaveBeenCalledWith(1);
    expect(calls.openSong).not.toHaveBeenCalled();
    expect(canvas.querySelector<HTMLElement>(".canvas-world")!.style.transform).not.toBe("translate(0px, 0px) scale(1)");
  });
});

describe("PhraseCanvas menus and deleting", () => {
  it("offers phrase actions on a right-click, and each one reaches the app", () => {
    const { canvas, calls } = setup();
    const card = canvas.querySelector<HTMLElement>("[data-loose-placement]")!;
    fireEvent.contextMenu(card);
    expect(menuLabels()).toEqual(["Open", "Play", "Rename", "Duplicate", "Add to First Light", "Show where it's used", "Delete"]);
    menuEntry("Duplicate").onSelect();
    expect(calls.duplicate).toHaveBeenCalledWith(7);
    menuEntry("Add to First Light").onSelect();
    expect(calls.place).toHaveBeenCalledWith(7, 1);
    menuEntry("Show where it's used").onSelect();
    expect(calls.usage).toHaveBeenCalledWith(7);
    menuEntry("Open").onSelect();
    expect(calls.edit).toHaveBeenCalledWith(7);
    menuEntry("Play").onSelect();
    expect(calls.audition).toHaveBeenCalledWith({ kind: "loose", id: 9 });
  });

  it("renames a card from its menu", () => {
    const { canvas, calls } = setup();
    fireEvent.contextMenu(canvas.querySelector("[data-loose-placement]")!);
    menuEntry("Rename").onSelect();
    const input = screen.getByLabelText<HTMLInputElement>("Rename Night Figure", { selector: "input" });
    fireEvent.input(input, { target: { value: "Dawn" } });
    fireEvent.keyDown(input, { key: "Enter" });
    expect(calls.rename).toHaveBeenCalledWith(7, "Dawn");
  });

  it("offers its own sound only when the phrase shares one", () => {
    const { session, project } = fixture();
    const second = { ...session.patterns![0]!, id: 8, name: "Echo" };
    session.patterns = [...session.patterns!, second];
    project.patterns = [...project.patterns, second];
    const { canvas, calls } = setup({ session, project });
    fireEvent.contextMenu(canvas.querySelector("[data-loose-placement]")!);
    menuEntry("Make a private copy").onSelect();
    expect(calls.makePrivate).toHaveBeenCalledWith(7);
  });

  it("says what else goes before deleting a phrase that is used in a song", async () => {
    const { canvas, calls } = setup();
    const card = canvas.querySelector<HTMLElement>("[data-loose-placement]")!;
    const songShortcut = vi.fn();
    window.addEventListener("keydown", songShortcut);
    fireEvent.keyDown(card, { key: "Delete" });
    window.removeEventListener("keydown", songShortcut);
    expect(songShortcut).not.toHaveBeenCalled();
    const request = choiceDialog()!.request;
    expect(request.title).toBe("Delete Night Figure?");
    expect(request.message).toBe("Night Figure is used in 1 clip in First Light.");
    expect(request.kind === "choice" && request.options.map((option) => option.label)).toEqual(["Remove this card only", "Delete phrase and its clip"]);
    closeChoiceDialog("phrase");
    await waitFor(() => expect(calls.deletePhrase).toHaveBeenCalledWith(7));
    expect(calls.removeCard).not.toHaveBeenCalled();
  });

  it("can remove only the card and keep the phrase in the song", async () => {
    const { canvas, calls } = setup();
    fireEvent.contextMenu(canvas.querySelector("[data-loose-placement]")!);
    menuEntry("Delete").onSelect();
    closeChoiceDialog("card");
    await waitFor(() => expect(calls.removeCard).toHaveBeenCalledWith(9));
    expect(calls.deletePhrase).not.toHaveBeenCalled();
  });

  it("deletes a phrase used nowhere else without asking", () => {
    const { project } = fixture();
    project.songs[0]!.tracks[0]!.clips = [];
    const { canvas, calls } = setup({ project });
    fireEvent.keyDown(canvas.querySelector("[data-loose-placement]")!, { key: "Backspace" });
    expect(choiceDialog()).toBeNull();
    expect(calls.deletePhrase).toHaveBeenCalledWith(7);
  });

  it("offers song actions on a right-click and confirms before deleting a song with clips", async () => {
    const { project } = fixture();
    project.songs = [...project.songs, { ...project.songs[0]!, id: 2, name: "Second", canvas_position: { x: 300, y: 600 } }];
    const { canvas, calls } = setup({ project });
    render(() => <ChoiceDialogHost />);
    const song = canvas.querySelector<HTMLElement>("[data-song-drop='1']")!;
    fireEvent.contextMenu(song.querySelector("[data-song-miniature]")!);
    expect(menuLabels()).toEqual(["Open", "Play", "Rename", "Duplicate", "Delete"]);
    menuEntry("Duplicate").onSelect();
    expect(calls.duplicateSong).toHaveBeenCalledWith(1);
    menuEntry("Play").onSelect();
    expect(calls.playSong).toHaveBeenCalledWith(1);
    fireEvent.keyDown(song, { key: "Delete" });
    const dialog = await screen.findByRole("dialog", { name: "Delete First Light?" });
    expect(dialog.textContent).toContain("Its 1 clip goes with it.");
    fireEvent.click(screen.getByRole("button", { name: "Delete song" }));
    await waitFor(() => expect(calls.deleteSong).toHaveBeenCalledWith(1));
  });

  it("does not offer to delete the only song", () => {
    const { canvas, calls } = setup();
    fireEvent.contextMenu(canvas.querySelector("[data-song-miniature]")!);
    expect(menuEntry("Delete").disabled).toBe(true);
    fireEvent.keyDown(canvas.querySelector("[data-song-drop]")!, { key: "Delete" });
    expect(choiceDialog()).toBeNull();
    expect(calls.deleteSong).not.toHaveBeenCalled();
  });

  it("lists only library sounds on the shelf, each one deletable", () => {
    const { session, project } = fixture();
    session.instruments = [...session.instruments!,
      { id: 3, name: "Spare", expression: "square(@pitch)", kind: "melodic", library: true },
      { id: 4, name: "A track's sound", expression: "saw(@pitch)", kind: "melodic" }];
    const { calls } = setup({ session, project });
    const rows = screen.getByLabelText("Project instruments").querySelectorAll<HTMLElement>("[data-instrument-id]");
    expect([...rows].map((row) => row.getAttribute("data-instrument-id"))).toEqual(["2", "3"]);
    fireEvent.contextMenu(rows[0]!);
    expect(menuLabels()).toEqual(["Edit sound", "Rename", "Duplicate", "Delete"]);
    menuEntry("Duplicate").onSelect();
    expect(calls.duplicateInstrument).toHaveBeenCalledWith(2);
    fireEvent.contextMenu(rows[1]!);
    menuEntry("Delete").onSelect();
    expect(calls.deleteInstrument).toHaveBeenCalledWith(3);
  });

  it("renames an instrument from its menu", () => {
    const { calls } = setup();
    fireEvent.contextMenu(screen.getByLabelText("Project instruments").querySelector("[data-instrument-id]")!);
    menuEntry("Rename").onSelect();
    const input = screen.getByLabelText<HTMLInputElement>("Rename Soft Pulse", { selector: "input" });
    fireEvent.input(input, { target: { value: "Glass" } });
    fireEvent.keyDown(input, { key: "Enter" });
    expect(calls.renameInstrument).toHaveBeenCalledWith(2, "Glass");
  });

  it("shows Audio on an audio phrase and offers no sound choice", () => {
    const { session, project } = fixture();
    session.patterns = [{ ...session.patterns![0]!, notes: [], audio: "sample(\"take.wav\")", instrument_id: undefined }];
    project.patterns = session.patterns;
    project.loose_placements![0]!.clip = { ...project.loose_placements![0]!.clip, notes: [], audio: "sample(\"take.wav\")" };
    const { canvas } = setup({ session, project });
    const card = canvas.querySelector<HTMLElement>("[data-loose-placement]")!;
    expect(card.querySelector("footer")!.textContent).toContain("Audio");
    expect(screen.queryByLabelText("Choose sound for Night Figure")).toBeNull();
  });

  it("gives new cards a place that no song covers", () => {
    const { project } = fixture();
    (project.songs[0]!.tracks[0]!.clips[0] as { canvas_y?: number }).canvas_y = 1400;
    project.songs[0]!.canvas_position = { x: -200, y: -200 };
    let resolve: (() => { x: number; y: number }) | null = null;
    setup({ project, onRegisterCreationPosition: (resolver) => { resolve = resolver; } });
    const position = resolve!();
    const song = { x: -200, y: -200, ...songRegionSize(project.songs[0]!) };
    const overlaps = position.x < song.x + song.width && position.x + 204 > song.x && position.y < song.y + song.height && position.y + 126 > song.y;
    expect(overlaps).toBe(false);
  });
});

describe("PhraseCanvas audio card", () => {
  it("marks an audio phrase with the audio icon and writes its length in words", () => {
    const { project, session } = fixture();
    const audio = 'file("/takes/voice.wav")';
    const voice = { id: 8, name: "voice", notes: [], length_beats: 1, audio, canvas_position: { x: 300, y: 300 } };
    const withAudio: ProjectDocument = { ...project, patterns: [...project.patterns, voice], loose_placements: [
      ...project.loose_placements!,
      { id: 10, canvas_position: { x: 300, y: 300 }, beats_per_bar: 4, clip: { id: 10, start_bars: 0, length_bars: 0.25, notes: [], pattern_id: 8, loop_unit_beats: 1, name: "voice", audio } },
    ] };
    setup({ project: withAudio, session: { ...session, patterns: withAudio.patterns } });
    const card = screen.getByLabelText(/^voice, /);
    const icon = document.createElement("div");
    const dispose = renderIcon(() => <UiIcon name="audio" />, icon);
    const audioPath = icon.querySelector("path")!.getAttribute("d");
    dispose();
    const fileMark = card.querySelector("[data-audio-file]")!.parentElement!.querySelector("svg path")!.getAttribute("d");
    expect(fileMark).toBe(audioPath);
    expect(card.textContent).toContain("1 beat");
    expect(card.textContent).not.toContain("1 beats");
  });
});

describe("PhraseCanvas first view", () => {
  const renderCanvas = (props: { fitInitialView?: boolean; project?: ProjectDocument }) => {
    const { session, project } = fixture();
    const [active, setActive] = createSignal(false);
    const onViewChange = vi.fn();
    const result = render(() => <PhraseCanvas session={session} project={props.project ?? project} active={active()}
      initialView={{ x: 0, y: 0, zoom: 1 }} fitInitialView={props.fitInitialView} onViewChange={onViewChange}
      onCreatePhrase={() => {}} onEditPhrase={() => {}}
      onAssignInstrument={() => {}}
      onDuplicatePhrase={() => {}} onMakeInstrumentPrivate={() => {}} onAddInstrument={() => {}}
      onEditInstrument={() => {}} />);
    const canvas = result.getByLabelText<HTMLDivElement>("Open phrase workspace");
    vi.spyOn(canvas, "getBoundingClientRect").mockReturnValue({ left: 0, top: 0, right: 400,
      bottom: 300, width: 400, height: 300, x: 0, y: 0, toJSON: () => ({}) });
    setActive(true);
    return { onViewChange };
  };

  it("frames every phrase and song when the project has no saved view", async () => {
    const { project } = fixture();
    const { onViewChange } = renderCanvas({ fitInitialView: true });
    const song = project.songs[0]!;
    const size = songRegionSize(song);
    const items = [{ x: 20, y: 30, width: 204, height: 126 }, { ...song.canvas_position, ...size }];
    const left = Math.min(...items.map((item) => item.x));
    const right = Math.max(...items.map((item) => item.x + item.width));
    await waitFor(() => {
      const view = onViewChange.mock.calls[onViewChange.mock.calls.length - 1]![0] as { x: number; y: number; zoom: number };
      expect(view.zoom).toBeLessThan(1);
      // Both edges of the content are inside the 400 px wide viewport.
      expect(left * view.zoom + view.x).toBeGreaterThanOrEqual(0);
      expect(right * view.zoom + view.x).toBeLessThanOrEqual(400);
    });
  });

  it("keeps the saved view of a project that has one", async () => {
    const { onViewChange } = renderCanvas({});
    await Promise.resolve();
    expect(onViewChange).toHaveBeenLastCalledWith({ x: 0, y: 0, zoom: 1 });
  });

  it("leaves an empty project at its start view", async () => {
    const { project } = fixture();
    const { onViewChange } = renderCanvas({ fitInitialView: true, project: { ...project, songs: [], loose_placements: [] } });
    await Promise.resolve();
    expect(onViewChange).toHaveBeenLastCalledWith({ x: 0, y: 0, zoom: 1 });
  });
});

describe("PhraseCanvas props that change", () => {
  it("adds a sound through the onAddInstrument the parent passes now, not the one it passed first", () => {
    const first = vi.fn();
    const second = vi.fn();
    const [add, setAdd] = createSignal<() => void>(first);
    setup({ get onAddInstrument() { return add(); } });
    setAdd(() => second);
    fireEvent.click(screen.getByRole("button", { name: "Add sound" }));
    expect(first).not.toHaveBeenCalled();
    expect(second).toHaveBeenCalledOnce();
  });
});
