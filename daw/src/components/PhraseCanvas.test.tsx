import { closeContextMenu, contextMenu } from "../contextMenu";
// @vitest-environment jsdom
import { cleanup, fireEvent, render } from "@solidjs/testing-library";
import { createSignal } from "solid-js";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { ProjectDocument, Session } from "../types";
import PhraseCanvas, { INSTRUMENT_ID_MIME, PHRASE_MIME, type PhraseCanvasProps } from "./PhraseCanvas";

afterEach(() => { cleanup(); closeContextMenu(); vi.useRealTimers(); });

class Transfer {
  data = new Map<string, string>();
  effectAllowed = "none";
  dropEffect = "none";
  get types() { return [...this.data.keys()]; }
  getData(type: string) { return this.data.get(type) ?? ""; }
  setData(type: string, value: string) { this.data.set(type, value); }
}

function dragEvent(type: string, transfer: Transfer, clientX = 0, clientY = 0) {
  const event = new MouseEvent(type, { bubbles: true, cancelable: true, clientX, clientY });
  Object.defineProperty(event, "dataTransfer", { value: transfer });
  return event;
}

function pointer(type: string, x: number, y: number) {
  const event = new MouseEvent(type, { bubbles: true, cancelable: true, button: 0, clientX: x, clientY: y });
  Object.defineProperty(event, "pointerId", { value: 4 });
  return event;
}

function setup(overrides: Partial<PhraseCanvasProps> = {}, active?: () => boolean, viewResetKey?: () => string | number) {
  const session = {
    bpm: 120,
    time_signature: [4, 4],
    tracks: [{ id: 4, name: "Track", instrument: "sine(0.4)", clips: [{ id: 8, start_bars: 0, length_bars: 1, notes: [], pattern_id: 7 }] }],
    instruments: [{ id: 2, name: "Soft Pulse", expression: "sine(0.4)", kind: "melodic" as const }],
    patterns: [{ id: 7, name: "Night Figure", notes: [{ pitch: 60, start_beats: 0, length_beats: 1, velocity: .8 }], length_beats: 4, instrument_id: 2, canvas_position: { x: 20, y: 30 } }],
  } satisfies Session & Record<string, unknown>;
  const calls = {
    create: vi.fn(), move: vi.fn(), edit: vi.fn(), audition: vi.fn(), assign: vi.fn(), place: vi.fn(), duplicate: vi.fn(), outside: vi.fn(), instrumentOutside: vi.fn(), instrumentEdit: vi.fn(), select: vi.fn(), rename: vi.fn(),
  };
  const props: PhraseCanvasProps = {
    session,
    onCreatePhrase: calls.create,
    onSelectPhrase: calls.select,
    onRenamePhrase: calls.rename,
    onMovePhrase: calls.move,
    onEditPhrase: calls.edit,
    onAuditionPhrase: calls.audition,
    onAssignInstrument: calls.assign,
    onPlacePhrase: calls.place,
    onDuplicatePhrase: calls.duplicate,
    onMakeInstrumentPrivate: vi.fn(),
    onAddInstrument: vi.fn(),
    onEditInstrument: calls.instrumentEdit,
    onDropPhraseAt: calls.outside,
    onDropInstrumentAt: calls.instrumentOutside,
    ...overrides,
    get active() { return active?.() ?? overrides.active; },
    get viewResetKey() { return viewResetKey?.() ?? overrides.viewResetKey; },
  };
  const result = render(() => <PhraseCanvas {...props} />);
  const canvas = result.getByLabelText("Open phrase workspace") as HTMLDivElement;
  vi.spyOn(canvas, "getBoundingClientRect").mockReturnValue({ left: 196, top: 0, right: 796, bottom: 400, width: 600, height: 400, x: 196, y: 0, toJSON: () => ({}) });
  return { ...result, calls, canvas };
}

function projectWithSongs(): ProjectDocument {
  return {
    schema_version: 2,
    patterns: [], instruments: [], imports: [], graph_synths: [], next_song_id: 3,
    songs: [
      { id: 1, name: "First Light", canvas_position: { x: 300, y: 40 }, bpm: 120, time_signature: [4, 4], tracks: [{ id: 11, name: "Lead", instrument: "sine()", clips: [{ id: 31, start_bars: 1, length_bars: 2, notes: [], pattern_id: 7 }] }] },
      { id: 2, name: "After Dark", canvas_position: { x: 580, y: 190 }, bpm: 96, time_signature: [4, 4], tracks: [{ id: 12, name: "Bass", instrument: "sine()", clips: [{ id: 32, start_bars: 0, length_bars: 1, notes: [], pattern_id: 7 }] }] },
    ],
  };
}

describe("PhraseCanvas", () => {
  it("creates a phrase at the canvas-space instrument drop point", () => {
    const { canvas, calls } = setup();
    const transfer = new Transfer();
    transfer.setData(INSTRUMENT_ID_MIME, "2");
    canvas.dispatchEvent(dragEvent("dragover", transfer, 296, 80));
    canvas.dispatchEvent(dragEvent("drop", transfer, 296, 80));
    expect(calls.create).toHaveBeenCalledWith(2, { x: 100, y: 80 });
  });

  it("creates or assigns from a shelf-row pointer drag and ignores clicks", () => {
    const { canvas, getByLabelText, calls } = setup();
    const row = getByLabelText("Project instruments").querySelector<HTMLElement>("[data-instrument-id]")!;
    const name = row.querySelector<HTMLButtonElement>("button[title='Edit Soft Pulse']")!;
    name.dispatchEvent(pointer("pointerdown", 80, 40));
    window.dispatchEvent(pointer("pointerup", 80, 40));
    fireEvent.click(name);
    expect(calls.instrumentEdit).toHaveBeenCalledWith(2);
    expect(calls.create).not.toHaveBeenCalled();

    calls.instrumentEdit.mockClear();
    name.dispatchEvent(pointer("pointerdown", 80, 40));
    window.dispatchEvent(pointer("pointermove", 600, 300));
    window.dispatchEvent(pointer("pointerup", 600, 300));
    fireEvent.click(name);
    expect(calls.create).toHaveBeenCalledWith(2, { x: 404, y: 300 });
    expect(calls.instrumentEdit).not.toHaveBeenCalled();

    const card = getByLabelText("Night Figure, 1 notes") as HTMLElement;
    vi.spyOn(card, "getBoundingClientRect").mockReturnValue({ left: 216, top: 30, right: 420, bottom: 156, width: 204, height: 126, x: 216, y: 30, toJSON: () => ({}) });
    name.dispatchEvent(pointer("pointerdown", 80, 40));
    window.dispatchEvent(pointer("pointermove", 250, 70));
    window.dispatchEvent(pointer("pointerup", 250, 70));
    expect(calls.assign).toHaveBeenCalledWith(7, 2);
    expect(canvas).toBeTruthy();
  });

  it("hands shelf pointer releases outside the canvas to the parent and cancels on blur", () => {
    const { getByLabelText, calls } = setup();
    const row = getByLabelText("Project instruments").querySelector<HTMLElement>("[data-instrument-id]")!;
    row.dispatchEvent(pointer("pointerdown", 80, 40));
    window.dispatchEvent(pointer("pointermove", 900, 430));
    window.dispatchEvent(pointer("pointerup", 900, 430));
    expect(calls.instrumentOutside).toHaveBeenCalledWith(2, 900, 430);

    row.dispatchEvent(pointer("pointerdown", 80, 40));
    window.dispatchEvent(pointer("pointermove", 500, 200));
    fireEvent.blur(window);
    window.dispatchEvent(pointer("pointerup", 500, 200));
    expect(calls.create).not.toHaveBeenCalled();
  });

  it("accepts instrument ID zero through native drop", () => {
    const base = setup();
    const transfer = new Transfer();
    transfer.setData(INSTRUMENT_ID_MIME, "0");
    base.canvas.dispatchEvent(dragEvent("drop", transfer, 296, 80));
    expect(base.calls.create).toHaveBeenCalledWith(0, { x: 100, y: 80 });
  });

  it("registers library expression drops for cards and empty canvas space", () => {
    const drop = { handler: null as ((expression: string, x: number, y: number) => boolean) | null };
    const assignExpression = vi.fn();
    const createExpression = vi.fn();
    const registered = setup({
      onAssignInstrumentExpression: assignExpression,
      onDropInstrumentExpression: createExpression,
      onRegisterInstrumentDrop: (next) => { drop.handler = next; },
    });
    const card = registered.getByLabelText("Night Figure, 1 notes") as HTMLElement;
    vi.spyOn(card, "getBoundingClientRect").mockReturnValue({ left: 216, top: 30, right: 420, bottom: 156, width: 204, height: 126, x: 216, y: 30, toJSON: () => ({}) });
    expect(drop.handler?.("saw(@pitch)", 250, 70)).toBe(true);
    expect(assignExpression).toHaveBeenCalledWith(7, "saw(@pitch)");
    expect(drop.handler?.("noise()", 600, 300)).toBe(true);
    expect(createExpression).toHaveBeenCalledWith("noise()", { x: 404, y: 300 });
    expect(drop.handler?.("noise()", 900, 300)).toBe(false);
    registered.unmount();
    expect(drop.handler).toBe(null);
  });

  it("assigns an instrument dropped on a phrase and exposes phrase MIME", () => {
    const { getByLabelText, calls } = setup();
    const card = getByLabelText("Night Figure, 1 notes");
    const sound = new Transfer(); sound.setData(INSTRUMENT_ID_MIME, "2");
    card.dispatchEvent(dragEvent("dragover", sound));
    card.dispatchEvent(dragEvent("drop", sound));
    expect(calls.assign).toHaveBeenCalledWith(7, 2);

    const grip = card.querySelector("[title='Drag phrase']")!;
    const phrase = new Transfer();
    grip.dispatchEvent(dragEvent("dragstart", phrase));
    expect(phrase.getData(PHRASE_MIME)).toBe("7");
  });

  it("commits one spatial move on release and hands outside releases to the arrangement", () => {
    const first = setup();
    const card = first.getByLabelText("Night Figure, 1 notes");
    card.dispatchEvent(pointer("pointerdown", 230, 40));
    window.dispatchEvent(pointer("pointermove", 250, 70));
    window.dispatchEvent(pointer("pointermove", 260, 80));
    window.dispatchEvent(pointer("pointerup", 260, 80));
    expect(first.calls.move).toHaveBeenCalledTimes(1);
    expect(first.calls.move).toHaveBeenCalledWith(7, { x: 50, y: 70 });
    first.unmount();

    const second = setup();
    second.getByLabelText("Night Figure, 1 notes").dispatchEvent(pointer("pointerdown", 230, 40));
    window.dispatchEvent(pointer("pointermove", 300, 430));
    window.dispatchEvent(pointer("pointerup", 300, 430));
    expect(second.calls.move).not.toHaveBeenCalled();
    expect(second.calls.outside).toHaveBeenCalledWith(7, 300, 430);
  });

  it("selects and focuses on tap, while Escape cancels a move without selecting", () => {
    const { getByLabelText, calls } = setup();
    const card = getByLabelText("Night Figure, 1 notes") as HTMLElement;
    card.dispatchEvent(pointer("pointerdown", 230, 40));
    window.dispatchEvent(pointer("pointerup", 230, 40));
    expect(calls.select).toHaveBeenCalledWith(7);
    expect(document.activeElement).toBe(card);

    calls.select.mockClear();
    card.dispatchEvent(pointer("pointerdown", 230, 40));
    window.dispatchEvent(pointer("pointermove", 280, 90));
    fireEvent.keyDown(window, { key: "Escape" });
    window.dispatchEvent(pointer("pointerup", 280, 90));
    expect(calls.select).not.toHaveBeenCalled();
    expect(calls.move).not.toHaveBeenCalled();
  });

  it("uses the visible phrase grip for pointer movement", () => {
    const { getByLabelText, calls } = setup();
    const card = getByLabelText("Night Figure, 1 notes");
    const grip = card.querySelector<HTMLElement>("[title='Drag phrase']")!;
    grip.dispatchEvent(pointer("pointerdown", 230, 40));
    window.dispatchEvent(pointer("pointermove", 270, 80));
    window.dispatchEvent(pointer("pointerup", 270, 80));
    expect(calls.move).toHaveBeenCalledWith(7, { x: 60, y: 70 });
    expect(calls.select).not.toHaveBeenCalled();
  });

  it("raises selected, focused, and actively moved cards above their neighbors", () => {
    const { getByLabelText } = setup({ selectedPhraseId: 7 });
    const card = getByLabelText("Night Figure, 1 notes") as HTMLElement;
    expect(card.style.zIndex).toBe("20");
    expect(card.className).toContain("focus-within:z-30");
    card.dispatchEvent(pointer("pointerdown", 230, 40));
    window.dispatchEvent(pointer("pointermove", 260, 70));
    expect(card.style.zIndex).toBe("40");
    window.dispatchEvent(pointer("pointerup", 260, 70));
    expect(card.style.zIndex).toBe("20");
  });

  it("previews exactly the live card assignment or empty-canvas insertion target", () => {
    const { container, getByLabelText } = setup();
    const row = getByLabelText("Project instruments").querySelector<HTMLElement>("[data-instrument-id]")!;
    const name = row.querySelector<HTMLButtonElement>("button[title='Edit Soft Pulse']")!;
    const card = getByLabelText("Night Figure, 1 notes") as HTMLElement;
    vi.spyOn(card, "getBoundingClientRect").mockReturnValue({ left: 216, top: 30, right: 420, bottom: 156, width: 204, height: 126, x: 216, y: 30, toJSON: () => ({}) });

    name.dispatchEvent(pointer("pointerdown", 80, 40));
    window.dispatchEvent(pointer("pointermove", 600, 300));
    expect(container.querySelector("[data-instrument-drop-preview='canvas']")).toBeTruthy();
    expect(card.className).not.toContain("border-[#66d9b4]");

    window.dispatchEvent(pointer("pointermove", 250, 70));
    expect(container.querySelector("[data-instrument-drop-preview='canvas']")).toBeNull();
    expect(card.className).toContain("border-[#66d9b4]");

    window.dispatchEvent(pointer("pointermove", 900, 430));
    expect(container.querySelector("[data-instrument-drop-preview='canvas']")).toBeNull();
    expect(card.className).not.toContain("border-[#66d9b4]");
    window.dispatchEvent(new Event("pointercancel"));
  });

  it("does not preview or accept an unrelated control as empty canvas", () => {
    const { container, getByLabelText, calls } = setup();
    const row = getByLabelText("Project instruments").querySelector<HTMLElement>("[data-instrument-id]")!;
    const name = row.querySelector<HTMLButtonElement>("button[title='Edit Soft Pulse']")!;
    const fit = getByLabelText("Fit all phrases");
    const originalElementFromPoint = document.elementFromPoint;
    Object.defineProperty(document, "elementFromPoint", { configurable: true, value: () => fit });
    name.dispatchEvent(pointer("pointerdown", 80, 40));
    window.dispatchEvent(pointer("pointermove", 700, 350));
    expect(container.querySelector("[data-instrument-drop-preview='canvas']")).toBeNull();
    window.dispatchEvent(pointer("pointerup", 700, 350));
    expect(calls.create).not.toHaveBeenCalled();
    Object.defineProperty(document, "elementFromPoint", { configurable: true, value: originalElementFromPoint });
  });

  it("creates from the shelf plus in the visible viewport and avoids the occupied center", () => {
    const { canvas, getByLabelText, calls } = setup();
    canvas.dispatchEvent(new WheelEvent("wheel", { bubbles: true, cancelable: true, deltaX: 100, deltaY: 50 }));
    fireEvent.click(getByLabelText("Create phrase with Soft Pulse"));
    expect(calls.create).toHaveBeenCalledWith(2, { x: 298, y: 187 });
  });

  it("hands a phrase to an overlaid song target even when it is inside canvas bounds", () => {
    const { canvas, getByLabelText, calls } = setup();
    const song = document.createElement("div");
    song.dataset.songDrop = "";
    canvas.appendChild(song);
    const originalElementFromPoint = document.elementFromPoint;
    Object.defineProperty(document, "elementFromPoint", { configurable: true, value: () => song });
    getByLabelText("Night Figure, 1 notes").dispatchEvent(pointer("pointerdown", 230, 40));
    window.dispatchEvent(pointer("pointermove", 500, 300));
    window.dispatchEvent(pointer("pointerup", 500, 300));
    expect(calls.outside).toHaveBeenCalledWith(7, 500, 300);
    expect(calls.move).not.toHaveBeenCalled();
    Object.defineProperty(document, "elementFromPoint", { configurable: true, value: originalElementFromPoint });
  });

  it("moves phrases and songs freely across the canvas origin at non-default zoom", () => {
    const moveSong = vi.fn();
    const { getByLabelText, calls } = setup({ project: projectWithSongs(), initialView: { x: 400, y: 200, zoom: 2 }, onMoveSong: moveSong });
    const phrase = getByLabelText("Night Figure, 1 notes");
    phrase.dispatchEvent(pointer("pointerdown", 650, 270));
    window.dispatchEvent(pointer("pointermove", 450, 150));
    window.dispatchEvent(pointer("pointerup", 450, 150));
    expect(calls.move).toHaveBeenLastCalledWith(7, { x: -80, y: -30 });
    const song = getByLabelText("Open First Light");
    song.dispatchEvent(pointer("pointerdown", 750, 270));
    window.dispatchEvent(pointer("pointermove", 50, 150));
    window.dispatchEvent(pointer("pointerup", 50, 150));
    expect(moveSong).toHaveBeenLastCalledWith(1, { x: -50, y: -20 });

  });

  it("supports direct keyboard audition, editing, and precise movement", () => {
    const { getByLabelText, calls } = setup();
    const card = getByLabelText("Night Figure, 1 notes");
    fireEvent.keyDown(card, { key: " " });
    fireEvent.keyDown(card, { key: "Enter" });
    fireEvent.keyDown(card, { key: "ArrowRight", shiftKey: true });
    expect(calls.audition).toHaveBeenCalledWith(7);
    expect(calls.edit).toHaveBeenCalledWith(7);
    expect(calls.move).toHaveBeenCalledWith(7, { x: 40, y: 30 });
  });

  it("leaves spaces and arrow keys to the phrase rename field", () => {
    const { getByLabelText, calls } = setup();
    fireEvent.keyDown(getByLabelText("Night Figure, 1 notes"), { key: "F2" });
    const input = getByLabelText("Rename Night Figure");
    for (const key of [" ", "ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown"]) {
      const event = new KeyboardEvent("keydown", { key, code: key === " " ? "Space" : key, bubbles: true, cancelable: true });
      input.dispatchEvent(event);
      expect(event.defaultPrevented).toBe(false);
    }
    expect(calls.audition).not.toHaveBeenCalled();
    expect(calls.move).not.toHaveBeenCalled();
    expect(calls.edit).not.toHaveBeenCalled();
    fireEvent.input(input, { target: { value: "Night Figure Two" } });
    fireEvent.keyDown(input, { key: "Enter" });
    expect(calls.rename).toHaveBeenCalledWith(7, "Night Figure Two");
  });

  it("renames directly with F2 and commits once on Enter", async () => {
    const { getByLabelText, calls } = setup();
    const card = getByLabelText("Night Figure, 1 notes");
    fireEvent.keyDown(card, { key: "F2" });
    const input = getByLabelText("Rename Night Figure") as HTMLInputElement;
    await fireEvent.input(input, { target: { value: "  Glass Orbit  " } });
    await fireEvent.keyDown(input, { key: "Enter" });
    expect(calls.rename).toHaveBeenCalledOnce();
    expect(calls.rename).toHaveBeenCalledWith(7, "Glass Orbit");
    expect(document.activeElement).toBe(card);
  });

  it("cancels inline naming on Escape and commits from the quiet action on blur", async () => {
    const zoomInto = vi.fn();
    const { getByLabelText, calls } = setup({ onZoomIntoPhrase: zoomInto });
    await fireEvent.click(getByLabelText("Rename Night Figure"));
    const cancelled = getByLabelText("Rename Night Figure") as HTMLInputElement;
    await fireEvent.input(cancelled, { target: { value: "Discarded" } });
    await fireEvent.keyDown(cancelled, { key: "Escape" });
    expect(calls.rename).not.toHaveBeenCalled();

    await fireEvent.click(getByLabelText("Rename Night Figure"));
    const committed = getByLabelText("Rename Night Figure") as HTMLInputElement;
    await fireEvent.input(committed, { target: { value: "Pulse Garden" } });
    await fireEvent.blur(committed);
    expect(calls.rename).toHaveBeenCalledWith(7, "Pulse Garden");
    expect(zoomInto).not.toHaveBeenCalled();
  });

  it.each(["wheel", "gesture"])("zooms into songs from their child controls with %s", (kind) => {
    const open = vi.fn(); const phrase = vi.fn();
    const { getByLabelText } = setup({ project: projectWithSongs(), onOpenSong: open, onZoomIntoPhrase: phrase });
    const target = getByLabelText("Open First Light");
    if (kind === "wheel") {
      target.dispatchEvent(new WheelEvent("wheel", { bubbles: true, cancelable: true, ctrlKey: true, deltaY: -300 }));
      target.dispatchEvent(new WheelEvent("wheel", { bubbles: true, cancelable: true, ctrlKey: true, deltaY: -300 }));
    } else {
      for (const [type, scale] of [["gesturestart", 1], ["gesturechange", 1.7], ["gesturechange", 1.8]] as const) {
        const event = new Event(type, { bubbles: true, cancelable: true });
        Object.defineProperties(event, { scale: { value: scale }, clientX: { value: 500 }, clientY: { value: 200 } });
        target.dispatchEvent(event);
      }
    }
    expect(open).toHaveBeenCalledExactlyOnceWith(1, { intent: "zoom", canvasView: { x: 0, y: 0, zoom: 1 } });
    expect(phrase).not.toHaveBeenCalled();
  });

  it("enters a phrase when pinch zoom crosses the semantic threshold over its card", () => {
    const zoomInto = vi.fn();
    const { canvas, getByLabelText } = setup({ onZoomIntoPhrase: zoomInto });
    const card = getByLabelText("Night Figure, 1 notes") as HTMLElement;
    vi.spyOn(card, "getBoundingClientRect").mockReturnValue({ left: 216, top: 30, right: 420, bottom: 156, width: 204, height: 126, x: 216, y: 30, toJSON: () => ({}) });

    canvas.dispatchEvent(new WheelEvent("wheel", { bubbles: true, cancelable: true, ctrlKey: true, deltaY: -300, clientX: 250, clientY: 70 }));
    expect(zoomInto).toHaveBeenCalledWith(7, { left: 216, top: 30, width: 204, height: 126 });

    canvas.dispatchEvent(new WheelEvent("wheel", { bubbles: true, cancelable: true, ctrlKey: true, deltaY: -300, clientX: 250, clientY: 70 }));
    expect(zoomInto).toHaveBeenCalledTimes(1);
    canvas.dispatchEvent(new WheelEvent("wheel", { bubbles: true, cancelable: true, ctrlKey: true, deltaY: 300, clientX: 250, clientY: 70 }));
    canvas.dispatchEvent(new WheelEvent("wheel", { bubbles: true, cancelable: true, ctrlKey: true, deltaY: -600, clientX: 250, clientY: 70 }));
    expect(zoomInto).toHaveBeenCalledTimes(2);
  });

  it("zooms into the full card from a child control even when canvas is already enlarged", () => {
    const zoomInto = vi.fn();
    const { canvas, getByLabelText } = setup({ onZoomIntoPhrase: zoomInto });
    const card = getByLabelText("Night Figure, 1 notes") as HTMLElement;
    vi.spyOn(card, "getBoundingClientRect").mockReturnValue({ left: 216, top: 30, right: 420, bottom: 156, width: 204, height: 126, x: 216, y: 30, toJSON: () => ({}) });
    canvas.dispatchEvent(new WheelEvent("wheel", { bubbles: true, cancelable: true, ctrlKey: true, deltaY: -500, clientX: 700, clientY: 350 }));
    expect(zoomInto).not.toHaveBeenCalled();
    card.querySelector("button")!.dispatchEvent(new WheelEvent("wheel", { bubbles: true, cancelable: true, ctrlKey: true, deltaY: -50, clientX: 250, clientY: 140 }));
    expect(zoomInto).toHaveBeenCalledWith(7, { left: 216, top: 30, width: 204, height: 126 });
  });

  it("does not enter a phrase when canvas zoom is anchored away from every card", () => {
    const zoomInto = vi.fn();
    const { canvas, getByLabelText } = setup({ onZoomIntoPhrase: zoomInto });
    const card = getByLabelText("Night Figure, 1 notes") as HTMLElement;
    vi.spyOn(card, "getBoundingClientRect").mockReturnValue({ left: 216, top: 30, right: 420, bottom: 156, width: 204, height: 126, x: 216, y: 30, toJSON: () => ({}) });
    canvas.dispatchEvent(new WheelEvent("wheel", { bubbles: true, cancelable: true, metaKey: true, deltaY: -300, clientX: 700, clientY: 350 }));
    expect(zoomInto).not.toHaveBeenCalled();
  });

  it("enters and rearms from WKWebView gesture pinch events", () => {
    const zoomInto = vi.fn();
    const { canvas, getByLabelText } = setup({ onZoomIntoPhrase: zoomInto });
    const card = getByLabelText("Night Figure, 1 notes") as HTMLElement;
    expect(card.dataset.phraseId).toBe("7");
    vi.spyOn(card, "getBoundingClientRect").mockReturnValue({ left: 216, top: 30, right: 420, bottom: 156, width: 204, height: 126, x: 216, y: 30, toJSON: () => ({}) });
    const originalElementFromPoint = document.elementFromPoint;
    Object.defineProperty(document, "elementFromPoint", { configurable: true, value: () => card });
    const gesture = (type: "gesturestart" | "gesturechange" | "gestureend", scale: number) => {
      const event = new Event(type, { bubbles: true, cancelable: true });
      Object.defineProperties(event, {
        clientX: { value: 250 }, clientY: { value: 70 }, scale: { value: scale },
      });
      return event;
    };
    canvas.dispatchEvent(gesture("gesturestart", 1));
    canvas.dispatchEvent(gesture("gesturechange", 1.7));
    canvas.dispatchEvent(gesture("gestureend", 1.7));
    canvas.dispatchEvent(gesture("gesturestart", 1));
    canvas.dispatchEvent(gesture("gesturechange", 1.7));
    expect(zoomInto).toHaveBeenCalledTimes(2);
    Object.defineProperty(document, "elementFromPoint", { configurable: true, value: originalElementFromPoint });
  });

  it("uses semantic phrase entry for single click, Enter, and the edit button", () => {
    const zoomInto = vi.fn();
    const { getByLabelText, calls } = setup({ onZoomIntoPhrase: zoomInto });
    const card = getByLabelText("Night Figure, 1 notes") as HTMLElement;
    vi.spyOn(card, "getBoundingClientRect").mockReturnValue({ left: 216, top: 30, right: 420, bottom: 156, width: 204, height: 126, x: 216, y: 30, toJSON: () => ({}) });
    fireEvent.click(card);
    fireEvent.keyDown(card, { key: "Enter" });
    fireEvent.click(getByLabelText("Edit Night Figure"));
    expect(zoomInto).toHaveBeenCalledTimes(3);
    expect(calls.edit).not.toHaveBeenCalled();
  });

  it("opens a phrase from its body, but not after dragging or from nested controls", () => {
    const { getByLabelText, calls } = setup();
    const card = getByLabelText("Night Figure, 1 notes");
    fireEvent.click(card.querySelector("svg")!);
    expect(calls.edit).toHaveBeenCalledOnce();
    calls.edit.mockClear();
    card.dispatchEvent(pointer("pointerdown", 230, 40));
    window.dispatchEvent(pointer("pointermove", 260, 80));
    window.dispatchEvent(pointer("pointerup", 260, 80));
    fireEvent.click(card);
    expect(calls.edit).not.toHaveBeenCalled();
    fireEvent.click(getByLabelText("Audition Night Figure"));
    expect(calls.audition).toHaveBeenCalledOnce();
    expect(calls.edit).not.toHaveBeenCalled();
  });

  it("does not open a canceled phrase gesture, then accepts a new click", () => {
    const { getByLabelText, calls } = setup();
    const card = getByLabelText("Night Figure, 1 notes");
    card.dispatchEvent(pointer("pointerdown", 230, 40));
    window.dispatchEvent(pointer("pointermove", 260, 80));
    fireEvent.keyDown(window, { key: "Escape" });
    window.dispatchEvent(pointer("pointerup", 260, 80));
    fireEvent.click(card);
    expect(calls.edit).not.toHaveBeenCalled();
    card.dispatchEvent(pointer("pointerdown", 230, 40));
    window.dispatchEvent(pointer("pointerup", 230, 40));
    fireEvent.click(card);
    expect(calls.edit).toHaveBeenCalledOnce();
  });

  it("drags a song from its preview and header while leaving controls independent", () => {
    const open = vi.fn(); const move = vi.fn(); const audition = vi.fn();
    const { getByLabelText } = setup({ project: projectWithSongs(), onOpenSong: open, onMoveSong: move, onAuditionSong: audition });
    const preview = getByLabelText("Open First Light");
    preview.dispatchEvent(pointer("pointerdown", 500, 50));
    window.dispatchEvent(pointer("pointermove", 540, 80));
    window.dispatchEvent(pointer("pointerup", 540, 80));
    fireEvent.click(preview);
    expect(move).toHaveBeenCalledOnce();
    expect(open).not.toHaveBeenCalled();
    const card = getByLabelText("First Light, song");
    fireEvent.click(card);
    expect(open).toHaveBeenCalledOnce();
    fireEvent.click(getByLabelText("Audition First Light"));
    expect(audition).toHaveBeenCalledOnce();
    expect(open).toHaveBeenCalledOnce();
  });

  it("does not open a canceled song gesture or handle Enter from nested controls", () => {
    const open = vi.fn(); const audition = vi.fn(); const move = vi.fn();
    const { getByLabelText } = setup({ project: projectWithSongs(), onOpenSong: open, onMoveSong: move, onAuditionSong: audition });
    const card = getByLabelText("First Light, song");
    const preview = getByLabelText("Open First Light");
    preview.dispatchEvent(pointer("pointerdown", 500, 50));
    window.dispatchEvent(pointer("pointermove", 540, 80));
    fireEvent.keyDown(window, { key: "Escape" });
    window.dispatchEvent(pointer("pointerup", 540, 80));
    fireEvent.click(preview);
    expect(open).not.toHaveBeenCalled();
    expect(move).not.toHaveBeenCalled();
    fireEvent.keyDown(getByLabelText("Audition First Light"), { key: "Enter" });
    expect(open).not.toHaveBeenCalled();
    card.dispatchEvent(pointer("pointerdown", 500, 50));
    window.dispatchEvent(pointer("pointerup", 500, 50));
    fireEvent.click(card);
    expect(open).toHaveBeenCalledOnce();
  });

  it("detaches the sound of the phrase, using its phrase ID", () => {
    const privateSound = vi.fn();
    const { getByLabelText } = setup({ onMakeInstrumentPrivate: privateSound });
    fireEvent.click(getByLabelText("Make sound private for Night Figure"));
    expect(privateSound).toHaveBeenCalledWith(7);
  });

  it("cancels an unfinished card move on window blur", () => {
    const { getByLabelText, calls } = setup();
    getByLabelText("Night Figure, 1 notes").dispatchEvent(pointer("pointerdown", 230, 40));
    window.dispatchEvent(pointer("pointermove", 260, 80));
    fireEvent.blur(window);
    window.dispatchEvent(pointer("pointerup", 260, 80));
    expect(calls.move).not.toHaveBeenCalled();
    expect(calls.outside).not.toHaveBeenCalled();
  });

  it("renders project songs in the world and opens the explicit song", () => {
    const open = vi.fn();
    const { getByLabelText, container } = setup({ project: projectWithSongs(), activeSongId: 2, onOpenSong: open });
    const first = getByLabelText("First Light, song") as HTMLElement;
    const second = getByLabelText("After Dark, song") as HTMLElement;
    expect(first.dataset.songDrop).toBe("1");
    expect(first.style.left).toBe("300px");
    expect(first.querySelectorAll("span.absolute")).toHaveLength(1);
    expect(second.className).toContain("border-[#7aa7ff]");
    expect(getByLabelText("Night Figure, 1 notes").textContent).toContain("↗2");
    fireEvent.click(getByLabelText("Open First Light"));
    fireEvent.keyDown(second, { key: "Enter" });
    expect(open.mock.calls).toEqual([
      [1, { intent: "default", canvasView: { x: 0, y: 0, zoom: 1 } }],
      [2, { intent: "default", canvasView: { x: 0, y: 0, zoom: 1 } }],
    ]);
    expect(container.querySelector("[data-song-drop='2']")).toBe(second);
  });

  it("provides a visible song-card origin for focused entry animation", () => {
    const open = vi.fn();
    const { container, getByLabelText } = setup({ project: projectWithSongs(), onOpenSong: open });
    const card = container.querySelector<HTMLElement>("[data-song-drop='1']")!;
    vi.spyOn(card, "getBoundingClientRect").mockReturnValue({ left: 420, top: 36, right: 668, bottom: 148, width: 248, height: 112, x: 420, y: 36, toJSON: () => ({}) });
    fireEvent.click(getByLabelText("Open First Light"));
    expect(open).toHaveBeenCalledWith(1, { intent: "default", canvasView: { x: 0, y: 0, zoom: 1 }, origin: { left: 420, top: 36, width: 248, height: 112 } });
  });

  it("renames and moves song cards with one commit and Escape cancellation", async () => {
    const rename = vi.fn(); const moveSong = vi.fn();
    const { getByLabelText } = setup({ project: projectWithSongs(), onRenameSong: rename, onMoveSong: moveSong });
    const card = getByLabelText("First Light, song");
    fireEvent.keyDown(card, { key: "F2" });
    const input = getByLabelText("Rename song First Light") as HTMLInputElement;
    await fireEvent.input(input, { target: { value: "  Blue Hour  " } });
    await fireEvent.keyDown(input, { key: "Enter" });
    expect(rename).toHaveBeenCalledWith(1, "Blue Hour");

    const grip = getByLabelText("Move First Light");
    grip.dispatchEvent(pointer("pointerdown", 500, 50));
    window.dispatchEvent(pointer("pointermove", 540, 80));
    window.dispatchEvent(pointer("pointerup", 540, 80));
    expect(moveSong).toHaveBeenCalledOnce();
    expect(moveSong).toHaveBeenCalledWith(1, { x: 340, y: 70 });
    moveSong.mockClear();
    grip.dispatchEvent(pointer("pointerdown", 500, 50));
    window.dispatchEvent(pointer("pointermove", 550, 90));
    fireEvent.keyDown(window, { key: "Escape" });
    window.dispatchEvent(pointer("pointerup", 550, 90));
    expect(moveSong).not.toHaveBeenCalled();
  });

  it("routes phrase, shelf instrument, and library expression drops to the hovered song", () => {
    const place = vi.fn(); const dropInstrument = vi.fn();
    const registration = { handler: null as ((expression: string, x: number, y: number) => boolean) | null };
    const { getByLabelText } = setup({
      project: projectWithSongs(), onPlacePhraseInSong: place, onDropInstrumentInSong: dropInstrument,
      onRegisterInstrumentDrop: (handler) => { registration.handler = handler; },
    });
    const song = getByLabelText("First Light, song") as HTMLElement;
    const originalElementFromPoint = document.elementFromPoint;
    Object.defineProperty(document, "elementFromPoint", { configurable: true, value: () => song });

    getByLabelText("Night Figure, 1 notes").dispatchEvent(pointer("pointerdown", 230, 40));
    window.dispatchEvent(pointer("pointermove", 520, 80));
    window.dispatchEvent(pointer("pointerup", 520, 80));
    expect(place).toHaveBeenCalledWith(7, 1);

    const row = getByLabelText("Project instruments").querySelector<HTMLElement>("[data-instrument-id]")!;
    row.dispatchEvent(pointer("pointerdown", 80, 40));
    window.dispatchEvent(pointer("pointermove", 520, 80));
    window.dispatchEvent(pointer("pointerup", 520, 80));
    expect(dropInstrument).toHaveBeenCalledWith({ id: 2 }, 1);
    expect(registration.handler?.("saw(@pitch)", 520, 80)).toBe(true);
    expect(dropInstrument).toHaveBeenCalledWith({ expression: "saw(@pitch)" }, 1);
    Object.defineProperty(document, "elementFromPoint", { configurable: true, value: originalElementFromPoint });
  });

  it("creates a song in visible free space and fits distant song bounds", () => {
    const createSong = vi.fn();
    const project = projectWithSongs();
    project.songs[1] = { ...project.songs[1], canvas_position: { x: 1180, y: 640 } };
    const { getByLabelText, canvas } = setup({ project, onCreateSong: createSong });
    fireEvent.click(getByLabelText("Create song in view"));
    expect(createSong).toHaveBeenCalledOnce();
    const position = createSong.mock.calls[0][0];
    expect(position.x).toBeGreaterThanOrEqual(0);
    expect(position.y).toBeGreaterThanOrEqual(0);
    fireEvent.click(getByLabelText("Fit all phrases"));
    const world = canvas.querySelector<HTMLElement>(".origin-top-left")!;
    expect(world.style.transform).toMatch(/scale\(0\.[1-9]/);
  });

  it("switches to readable overview identities while controls remain in screen space", () => {
    const { canvas, container, getByLabelText } = setup({ selectedPhraseId: 7, project: projectWithSongs() });
    fireEvent.wheel(canvas, { ctrlKey: true, deltaY: 600, clientX: 400, clientY: 200 });
    expect(container.querySelector("[data-canvas-view='overview']")).toBeTruthy();
    expect(getByLabelText("Actions for Night Figure").closest("[data-canvas-view]")).toBeNull();
    expect(getByLabelText("Canvas overview navigator")).toBeTruthy();
    expect(getByLabelText("Focus Night Figure")).toBeTruthy();
  });

  it("keeps an overview song control truthful by opening the named song", () => {
    const open = vi.fn();
    const { canvas, getByLabelText } = setup({ project: projectWithSongs(), onOpenSong: open });
    fireEvent.wheel(canvas, { ctrlKey: true, deltaY: 600, clientX: 400, clientY: 200 });
    fireEvent.click(getByLabelText("Open First Light"));
    expect(open).toHaveBeenCalledOnce();
    expect(open.mock.calls[0][0]).toBe(1);
    expect(open.mock.calls[0][1].intent).toBe("default");
  });

  it("resets a still-mounted canvas only when its external view key changes", () => {
    const [key, setKey] = createSignal<string | number>("project-a");
    const initialView = { x: 7, y: 9, zoom: .9 };
    const { canvas } = setup({ initialView }, undefined, key);
    const world = canvas.querySelector<HTMLElement>(".origin-top-left")!;
    canvas.dispatchEvent(new WheelEvent("wheel", { bubbles: true, cancelable: true, deltaX: 80, deltaY: 45 }));
    expect(world.style.transform).not.toBe("translate(7px, 9px) scale(0.9)");
    setKey("project-b");
    expect(world.style.transform).toBe("translate(7px, 9px) scale(0.9)");
  });

  it("emphasizes selected phrase relationships to songs and its sound", () => {
    const { container, getByLabelText } = setup({ selectedPhraseId: 7, project: projectWithSongs() });
    expect(container.querySelector("[data-relationship-phrase='7']")).toBeTruthy();
    expect(container.querySelectorAll("[data-relationship-song]")).toHaveLength(2);
    expect(getByLabelText("Project instruments").querySelector("[data-instrument-id='2'][data-related]")).toBeTruthy();
    expect(getByLabelText("Actions for Night Figure")).toBeTruthy();
  });

  it("places native drops at the miniature track and quarter-bar time", () => {
    const place = vi.fn();
    const { getByLabelText } = setup({ project: projectWithSongs(), onPlacePhraseInSong: place });
    const miniature = getByLabelText("Open First Light") as HTMLElement;
    vi.spyOn(miniature, "getBoundingClientRect").mockReturnValue({ left: 500, top: 50, right: 724, bottom: 110, width: 224, height: 60, x: 500, y: 50, toJSON: () => ({}) });
    const transfer = new Transfer(); transfer.setData(PHRASE_MIME, "7");
    miniature.dispatchEvent(dragEvent("drop", transfer, 577, 60));
    expect(place).toHaveBeenCalledWith(7, 1, 11, 2.75);
    miniature.dispatchEvent(dragEvent("drop", transfer, 612, 105));
    expect(place).toHaveBeenLastCalledWith(7, 1, undefined, 4);
  });

  it("auditions a song directly without opening it", () => {
    const audition = vi.fn(); const open = vi.fn();
    const { getByLabelText } = setup({ project: projectWithSongs(), auditioningSongId: 1, onAuditionSong: audition, onOpenSong: open });
    fireEvent.click(getByLabelText("Stop First Light"));
    expect(audition).toHaveBeenCalledWith(1);
    expect(open).not.toHaveBeenCalled();
  });

  it("creates a song at the canvas context-menu position only when chosen", () => {
    const createSong = vi.fn();
    const { canvas, getByLabelText, calls } = setup({ onCreateSong: createSong });
    fireEvent.contextMenu(canvas, { clientX: 500, clientY: 200 });
    expect(createSong).not.toHaveBeenCalled();
    const melody = contextMenu()!.items.find(item => item.type === "item" && item.label === "New melody…");
    if (melody?.type !== "item") throw new Error("Missing melody action");
    melody.onSelect();
    fireEvent.click(getByLabelText("Create phrase with Soft Pulse here"));
    expect(calls.create).toHaveBeenCalledExactlyOnceWith(2, { x: 304, y: 200 });
    const item = contextMenu()!.items.find(item => item.type === "item" && item.label === "New song");
    if (item?.type !== "item") throw new Error("Missing New song action");
    item.onSelect();
    expect(createSong).toHaveBeenCalledExactlyOnceWith({ x: 304, y: 200 });
    closeContextMenu();
    fireEvent.contextMenu(getByLabelText("Night Figure, 1 notes"));
    expect(contextMenu()).toBeNull();
  });

  it("opens and cancels a pointer-local creation palette without simple-click creation", () => {
    const createSong = vi.fn();
    const { canvas, getByLabelText, calls, queryByLabelText } = setup({ onCreateSong: createSong });
    fireEvent.click(canvas, { clientX: 500, clientY: 200 });
    expect(queryByLabelText("Create phrase with Soft Pulse here")).toBeNull();
    fireEvent.dblClick(canvas, { clientX: 500, clientY: 200 });
    fireEvent.click(getByLabelText("Create phrase with Soft Pulse here"));
    expect(calls.create).toHaveBeenCalledWith(2, { x: 304, y: 200 });
    fireEvent.dblClick(canvas, { clientX: 540, clientY: 220 });
    fireEvent.keyDown(window, { key: "Escape" });
    expect(queryByLabelText("Create song here")).toBeNull();
    expect(createSong).not.toHaveBeenCalled();
  });

  it("suspends hidden canvas transients so Escape reaches the active song", () => {
    const [active, setActive] = createSignal(true);
    const { canvas, getByLabelText, queryByLabelText } = setup({ onCreateSong: vi.fn() }, active);
    fireEvent.dblClick(canvas, { clientX: 500, clientY: 200 });
    expect(getByLabelText("Create at pointer")).toBeTruthy();
    setActive(false);
    expect(queryByLabelText("Create at pointer")).toBeNull();
    const downstream = vi.fn();
    window.addEventListener("keydown", downstream);
    const escape = new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true });
    window.dispatchEvent(escape);
    expect(escape.defaultPrevented).toBe(false);
    expect(downstream).toHaveBeenCalledOnce();
    setActive(true);
    expect(queryByLabelText("Create at pointer")).toBeNull();
    window.removeEventListener("keydown", downstream);
  });

  it("opens the scoped phrase sound chooser when supplied", () => {
    const choose = vi.fn();
    const { getByLabelText, calls } = setup({ onChoosePhraseSound: choose });
    fireEvent.click(getByLabelText("Edit sound for Night Figure"));
    expect(choose).toHaveBeenCalledWith(7);
    expect(calls.instrumentEdit).not.toHaveBeenCalled();
  });

  it("finds one of 100 ideas by name without editing or auditioning it", async () => {
    const patterns = Array.from({ length: 100 }, (_, index) => ({
      id: index + 1, name: `Idea ${index + 1}`, notes: [], length_beats: 4,
      instrument_id: 2, canvas_position: { x: (index % 10) * 260, y: Math.floor(index / 10) * 160 },
    }));
    const session = {
      bpm: 120, time_signature: [4, 4] as [number, number], tracks: [],
      instruments: [{ id: 2, name: "Glass Lead", expression: "sine()", kind: "melodic" as const }], patterns,
    } satisfies Session & Record<string, unknown>;
    const openSong = vi.fn();
    const found = setup({ session, onOpenSong: openSong });
    fireEvent.click(found.getByLabelText("Find a phrase or song"));
    const input = found.getByLabelText("Search phrases and songs");
    await fireEvent.input(input, { target: { value: "Idea 100" } });
    fireEvent.keyDown(input, { key: "Enter" });
    const card = found.getByLabelText("Idea 100, 0 notes") as HTMLElement;
    expect(document.activeElement).toBe(card);
    const world = found.canvas.querySelector<HTMLElement>(".origin-top-left")!;
    expect(Number(world.style.transform.match(/scale\(([^)]+)\)/)?.[1])).toBeGreaterThanOrEqual(.8);
    expect(found.calls.edit).not.toHaveBeenCalled();
    expect(found.calls.audition).not.toHaveBeenCalled();
    expect(openSong).not.toHaveBeenCalled();
  });

  it("searches phrases by instrument and Escape restores the prior view", async () => {
    const { canvas, getByLabelText, queryByLabelText, calls } = setup();
    canvas.dispatchEvent(new WheelEvent("wheel", { bubbles: true, cancelable: true, deltaX: 80, deltaY: 45 }));
    const world = canvas.querySelector<HTMLElement>(".origin-top-left")!;
    const before = world.style.transform;
    fireEvent.click(getByLabelText("Find a phrase or song"));
    const input = getByLabelText("Search phrases and songs");
    await fireEvent.input(input, { target: { value: "Soft Pulse" } });
    fireEvent.keyDown(input, { key: "ArrowDown" });
    expect(world.style.transform).not.toBe(before);
    fireEvent.keyDown(input, { key: "Escape" });
    expect(queryByLabelText("Search phrases and songs")).toBeNull();
    expect(world.style.transform).toBe(before);
    expect(calls.audition).not.toHaveBeenCalled();
  });

  it("focuses the selected idea and offers a one-step return", () => {
    const { canvas, getByLabelText } = setup({ selectedPhraseId: 7 });
    const world = canvas.querySelector<HTMLElement>(".origin-top-left")!;
    const before = world.style.transform;
    fireEvent.click(getByLabelText("Focus selected idea"));
    expect(document.activeElement).toBe(getByLabelText("Night Figure, 1 notes"));
    fireEvent.click(getByLabelText("Back to previous canvas view"));
    expect(world.style.transform).toBe(before);
  });

  it("opens phrase usage from the linked-placement badge", () => {
    const usage = vi.fn();
    const { getByLabelText, calls } = setup({ onShowPhraseUsage: usage });
    fireEvent.click(getByLabelText("Show uses of Night Figure"));
    expect(usage).toHaveBeenCalledWith(7);
    expect(calls.select).not.toHaveBeenCalled();
  });

  it("spring-opens a hovered song and keeps the pointer drag alive for the eventual drop", () => {
    vi.useFakeTimers();
    const open = vi.fn(); const dragMove = vi.fn(); const dragEnd = vi.fn();
    const { canvas, getByLabelText, calls, container } = setup({ project: projectWithSongs(), onOpenSong: open, onPhraseDragMove: dragMove, onPhraseDragEnd: dragEnd });
    const card = getByLabelText("Night Figure, 1 notes") as HTMLElement;
    const song = getByLabelText("First Light, song") as HTMLElement;
    const outside = document.createElement("div");
    const originalElementFromPoint = document.elementFromPoint;
    let hit: Element = song;
    Object.defineProperty(document, "elementFromPoint", { configurable: true, value: () => hit });

    card.dispatchEvent(pointer("pointerdown", 230, 40));
    window.dispatchEvent(pointer("pointermove", 520, 80));
    expect(card.style.pointerEvents).toBe("none");
    expect(container.querySelector("[data-phrase-drag-ghost]")?.textContent).toContain("Night Figure");
    expect(song.querySelector("[style*='phrase-song-dwell']")).toBeTruthy();
    vi.advanceTimersByTime(549);
    expect(open).not.toHaveBeenCalled();
    vi.advanceTimersByTime(1);
    expect(open).toHaveBeenCalledWith(1, { intent: "drag", canvasView: { x: 0, y: 0, zoom: 1 } });

    hit = outside;
    window.dispatchEvent(pointer("pointermove", 900, 430));
    window.dispatchEvent(pointer("pointerup", 900, 430));
    expect(calls.outside).toHaveBeenCalledWith(7, 900, 430);
    expect(dragMove).toHaveBeenLastCalledWith(7, 900, 430);
    expect(dragEnd).toHaveBeenCalledOnce();
    expect(canvas.querySelector("[data-phrase-drag-ghost]")).toBeNull();
    Object.defineProperty(document, "elementFromPoint", { configurable: true, value: originalElementFromPoint });
  });

  it("cancels song dwell and drag callbacks on pointer cancel", () => {
    vi.useFakeTimers();
    const open = vi.fn(); const dragEnd = vi.fn();
    const { getByLabelText } = setup({ project: projectWithSongs(), onOpenSong: open, onPhraseDragEnd: dragEnd });
    const song = getByLabelText("First Light, song");
    const originalElementFromPoint = document.elementFromPoint;
    const outside = document.createElement("div");
    let hit: Element = song;
    Object.defineProperty(document, "elementFromPoint", { configurable: true, value: () => hit });
    getByLabelText("Night Figure, 1 notes").dispatchEvent(pointer("pointerdown", 230, 40));
    window.dispatchEvent(pointer("pointermove", 520, 80));
    vi.advanceTimersByTime(300);
    hit = outside;
    window.dispatchEvent(pointer("pointermove", 800, 300));
    vi.advanceTimersByTime(400);
    expect(open).not.toHaveBeenCalled();
    window.dispatchEvent(pointer("pointercancel", 800, 300));
    vi.advanceTimersByTime(700);
    expect(open).not.toHaveBeenCalled();
    expect(dragEnd).toHaveBeenCalledOnce();
    Object.defineProperty(document, "elementFromPoint", { configurable: true, value: originalElementFromPoint });
  });

  it("spring-opens and cancels the native phrase drag fallback", () => {
    vi.useFakeTimers();
    const open = vi.fn(); const dragEnd = vi.fn();
    const { getByLabelText } = setup({ project: projectWithSongs(), onOpenSong: open, onPhraseDragEnd: dragEnd });
    const transfer = new Transfer();
    getByLabelText("Night Figure, 1 notes").querySelector("[title='Drag phrase']")!.dispatchEvent(dragEvent("dragstart", transfer, 230, 40));
    const song = getByLabelText("First Light, song");
    song.dispatchEvent(dragEvent("dragover", transfer, 520, 80));
    vi.advanceTimersByTime(550);
    expect(open).toHaveBeenCalledWith(1, { intent: "drag", canvasView: { x: 0, y: 0, zoom: 1 } });
    getByLabelText("Night Figure, 1 notes").querySelector("[title='Drag phrase']")!.dispatchEvent(dragEvent("dragend", transfer, 520, 80));
    expect(dragEnd).toHaveBeenCalledOnce();
    vi.advanceTimersByTime(700);
    expect(open).toHaveBeenCalledOnce();
  });

});
