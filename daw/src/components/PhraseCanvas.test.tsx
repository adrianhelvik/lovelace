// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from "@solidjs/testing-library";
import { batch, createSignal } from "solid-js";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { ProjectDocument, Session } from "../types";
import { closeContextMenu, contextMenu } from "../contextMenu";
import PhraseCanvas, { INSTRUMENT_ID_MIME, type PhraseCanvasProps } from "./PhraseCanvas";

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
  const instruments = [{ id: 2, name: "Soft Pulse", expression: "sine(0.4)", kind: "melodic" as const }];
  const patterns = [{ id: 7, name: "Night Figure", notes: [{ pitch: 60, start_beats: 0, length_beats: 1, velocity: .8 }], length_beats: 4, instrument_id: 2, canvas_position: { x: 20, y: 30 } }];
  const song = { id: 1, name: "First Light", canvas_position: { x: 300, y: 40 }, bpm: 120, time_signature: [4, 4] as [number, number], tracks: [{ id: 11, name: "Lead", instrument: "sine()", clips: [{ id: 31, start_bars: 1, length_bars: 2, notes: [], pattern_id: 7 }] }] };
  const session: Session = { bpm: 120, time_signature: [4, 4], instruments, patterns, tracks: song.tracks };
  const project: ProjectDocument = { schema_version: 2, patterns, instruments, imports: [], graph_synths: [], next_song_id: 2, songs: [song], loose_placements: [{ id: 9, canvas_position: { x: 20, y: 30 }, beats_per_bar: 4, clip: { id: 9, start_bars: 0, length_bars: 1, notes: patterns[0].notes, pattern_id: 7, loop_unit_beats: 4, name: "Night Figure" } }] };
  return { session, project };
}
function setup(overrides: Partial<PhraseCanvasProps> = {}) {
  const { session, project } = fixture();
  const calls = { create: vi.fn(), edit: vi.fn(), editSong: vi.fn(), audition: vi.fn(), transfer: vi.fn(), rename: vi.fn(), moveSong: vi.fn(), openSong: vi.fn(), focusSong: vi.fn(), dropInstrument: vi.fn(), assign: vi.fn(), choose: vi.fn(), place: vi.fn(), seek: vi.fn() };
  const props: PhraseCanvasProps = {
    session, project, onCreatePhrase: calls.create, onMovePhrase: vi.fn(), onEditPhrase: calls.edit,
    onAuditionPhrase: vi.fn(), onAuditionPlacement: calls.audition, onAssignInstrument: calls.assign,
    onPlacePhrase: vi.fn(), onDuplicatePhrase: vi.fn(), onMakeInstrumentPrivate: vi.fn(), onAddInstrument: vi.fn(), onEditInstrument: vi.fn(),
    onTransferPlacement: calls.transfer, onRenamePhrase: calls.rename, onMoveSong: calls.moveSong, onOpenSong: calls.openSong,
    onEditSongPlacement: calls.editSong,
    onFocusSong: calls.focusSong, onDropInstrumentInSong: calls.dropInstrument, onChoosePhraseSound: calls.choose,
    onPlacePhraseInSong: calls.place, onSeekSong: calls.seek, ...overrides,
  };
  const result = render(() => <PhraseCanvas {...props} />);
  const canvas = result.getByLabelText("Open phrase workspace") as HTMLDivElement;
  vi.spyOn(canvas, "getBoundingClientRect").mockReturnValue({ left: 196, top: 0, right: 996, bottom: 500, width: 800, height: 500, x: 196, y: 0, toJSON: () => ({}) });
  return { ...result, calls, canvas };
}
afterEach(() => { cleanup(); closeContextMenu(); vi.restoreAllMocks(); vi.useRealTimers(); });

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
      onCreatePhrase={() => {}} onMovePhrase={() => {}} onEditPhrase={() => {}}
      onAuditionPhrase={() => {}} onAssignInstrument={() => {}} onPlacePhrase={() => {}}
      onDuplicatePhrase={() => {}} onMakeInstrumentPrivate={() => {}} onAddInstrument={() => {}}
      onEditInstrument={() => {}} />);
    const canvas = result.getByLabelText("Open phrase workspace") as HTMLDivElement;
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
      onCreatePhrase={() => {}} onMovePhrase={() => {}} onEditPhrase={() => {}}
      onAuditionPhrase={() => {}} onAssignInstrument={() => {}} onPlacePhrase={() => {}}
      onDuplicatePhrase={() => {}} onMakeInstrumentPrivate={() => {}} onAddInstrument={() => {}}
      onEditInstrument={() => {}} />);
    const canvas = result.getByLabelText("Open phrase workspace") as HTMLDivElement;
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

  it("renders one loose occurrence and a full song region without a definition card", () => {
    const { canvas } = setup();
    expect(canvas.querySelectorAll("[data-loose-placement]")).toHaveLength(1);
    expect(canvas.querySelectorAll("[data-song-drop]")).toHaveLength(1);
    expect(canvas.querySelectorAll("[data-song-placement]")).toHaveLength(1);
    expect(canvas.querySelectorAll(".canvas-song-preview")).toHaveLength(0);
    expect(canvas.querySelectorAll("[data-phrase-id]")).toHaveLength(1);
  });

  it("opens loose and placed occurrences with a single click", () => {
    const { canvas, calls } = setup();
    fireEvent.click(canvas.querySelector("[data-loose-placement]")!);
    fireEvent.click(canvas.querySelector("[data-song-placement]")!);
    expect(calls.edit).toHaveBeenCalledWith(7);
    expect(calls.editSong).toHaveBeenCalledWith(1, 11, 31);
    expect(calls.openSong).not.toHaveBeenCalled();
  });

  it("keeps song focus on canvas and opens the explicit advanced editor", () => {
    const { getByLabelText, calls } = setup();
    fireEvent.click(getByLabelText("Focus First Light"));
    expect(calls.focusSong).toHaveBeenCalledWith(1);
    expect(calls.openSong).not.toHaveBeenCalled();
    fireEvent.click(getByLabelText("Open advanced editor for First Light"));
    expect(calls.openSong).toHaveBeenCalledWith(1, expect.any(Object));
  });

  it("renames a loose melody from F2 and leaves spaces to the input", async () => {
    const { canvas, getByLabelText, calls } = setup();
    const loose = canvas.querySelector<HTMLElement>("[data-loose-placement]")!;
    fireEvent.keyDown(loose, { key: "F2" });
    const input = getByLabelText("Rename Night Figure", { selector: "input" }) as HTMLInputElement;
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

  it("creates a melody from an instrument drop on empty canvas", () => {
    const { canvas, calls } = setup();
    const transfer = new Transfer(); transfer.setData(INSTRUMENT_ID_MIME, "2");
    canvas.dispatchEvent(dragEvent("drop", transfer, 296, 80));
    expect(calls.create).toHaveBeenCalledWith(2, { x: 100, y: 80 });
  });

  it("searches placed melodies by name and focuses their actual region", async () => {
    const { canvas, getByLabelText, calls } = setup({ project: { ...fixture().project, loose_placements: [] } });
    fireEvent.click(getByLabelText("Find a phrase or song"));
    const input = getByLabelText("Search phrases and songs");
    await fireEvent.input(input, { target: { value: "Night Figure" } });
    fireEvent.keyDown(input, { key: "Enter" });
    expect(document.activeElement).toBe(canvas.querySelector("[data-song-placement]"));
    expect(calls.edit).not.toHaveBeenCalled();
  });

  it("fits a distant region while keeping negative positions visible", () => {
    const project = fixture().project;
    project.songs[0]!.canvas_position = { x: 2000, y: -300 };
    const { canvas, getByLabelText } = setup({ project });
    fireEvent.click(getByLabelText("Fit all phrases"));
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
    const { getByLabelText, calls } = setup();
    const repeat = getByLabelText("Repeat Night Figure");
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
    const { canvas, calls, getByLabelText } = setup();
    const loose = canvas.querySelector<HTMLElement>("[data-loose-placement]")!;
    Object.defineProperty(document, "elementFromPoint", { configurable: true, value: () => loose });
    getByLabelText("Project instruments").querySelector<HTMLElement>("[data-instrument-id]")!.dispatchEvent(pointer("pointerdown", 100, 50));
    window.dispatchEvent(pointer("pointermove", 300, 100));
    window.dispatchEvent(pointer("pointerup", 300, 100));
    expect(calls.assign).toHaveBeenCalledWith(7, 2);
    expect(calls.create).not.toHaveBeenCalled();
  });

  it("assigns a native instrument drop to the melody under the pointer", () => {
    const { canvas, calls } = setup();
    const loose = canvas.querySelector<HTMLElement>("[data-loose-placement]")!;
    Object.defineProperty(document, "elementFromPoint", { configurable: true, value: () => loose });
    const transfer = new Transfer(); transfer.setData(INSTRUMENT_ID_MIME, "2");
    canvas.dispatchEvent(dragEvent("drop", transfer, 296, 80));
    expect(calls.assign).toHaveBeenCalledWith(7, 2);
    expect(calls.create).not.toHaveBeenCalled();
  });

  it("offers New phrase and New song at empty canvas context, using the clicked position", () => {
    const createSong = vi.fn();
    const { canvas, calls, getByLabelText } = setup({ onCreateSong: createSong });
    fireEvent.contextMenu(canvas, { clientX: 296, clientY: 80 });
    const items = contextMenu()!.items.filter(item => item.type === "item");
    expect(items.map(item => item.label)).toEqual(["New phrase…", "New song"]);
    items.find(item => item.label === "New phrase…")!.onSelect();
    fireEvent.click(getByLabelText("Create phrase with Soft Pulse here"));
    expect(calls.create).toHaveBeenCalledWith(2, { x: 100, y: 80 });
    fireEvent.contextMenu(canvas, { clientX: 396, clientY: 180 });
    const newSong = contextMenu()!.items.find(item => item.type === "item" && item.label === "New song");
    if (newSong?.type !== "item") throw new Error("New song command missing");
    newSong.onSelect();
    expect(createSong).toHaveBeenCalledWith({ x: 200, y: 180 });
  });

  it("moves a song from its blank header but leaves explicit controls independent", () => {
    const { canvas, getByLabelText, calls } = setup();
    const header = canvas.querySelector<HTMLElement>("[data-song-drop] header")!;
    header.dispatchEvent(pointer("pointerdown", 500, 60));
    window.dispatchEvent(pointer("pointermove", 550, 90));
    window.dispatchEvent(pointer("pointerup", 550, 90));
    expect(calls.moveSong).toHaveBeenCalledWith(1, { x: 350, y: 70 });
    expect(calls.openSong).not.toHaveBeenCalled();
    const advanced = getByLabelText("Open advanced editor for First Light");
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
