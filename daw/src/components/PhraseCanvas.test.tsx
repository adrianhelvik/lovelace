// @vitest-environment jsdom
import { cleanup, fireEvent, render } from "@solidjs/testing-library";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { Session } from "../types";
import PhraseCanvas, { INSTRUMENT_ID_MIME, PHRASE_MIME, type PhraseCanvasProps } from "./PhraseCanvas";

afterEach(cleanup);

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

function setup(overrides: Partial<PhraseCanvasProps> = {}) {
  const session = {
    bpm: 120,
    time_signature: [4, 4],
    tracks: [{ id: 4, name: "Track", instrument: "sine(0.4)", clips: [{ id: 8, start_bars: 0, length_bars: 1, notes: [], pattern_id: 7 }] }],
    instruments: [{ id: 2, name: "Soft Pulse", expression: "sine(0.4)", kind: "melodic" as const }],
    patterns: [{ id: 7, name: "Night Figure", notes: [{ pitch: 60, start_beats: 0, length_beats: 1, velocity: .8 }], length_beats: 4, instrument_id: 2, canvas_position: { x: 20, y: 30 } }],
  } satisfies Session & Record<string, unknown>;
  const calls = {
    create: vi.fn(), move: vi.fn(), edit: vi.fn(), audition: vi.fn(), assign: vi.fn(), place: vi.fn(), duplicate: vi.fn(), outside: vi.fn(),
  };
  const props: PhraseCanvasProps = {
    session,
    onCreatePhrase: calls.create,
    onMovePhrase: calls.move,
    onEditPhrase: calls.edit,
    onAuditionPhrase: calls.audition,
    onAssignInstrument: calls.assign,
    onPlacePhrase: calls.place,
    onDuplicatePhrase: calls.duplicate,
    onMakeInstrumentPrivate: vi.fn(),
    onAddInstrument: vi.fn(),
    onEditInstrument: vi.fn(),
    onDropPhraseAt: calls.outside,
    ...overrides,
  };
  const result = render(() => <PhraseCanvas {...props} />);
  const canvas = result.getByLabelText("Open phrase workspace") as HTMLDivElement;
  vi.spyOn(canvas, "getBoundingClientRect").mockReturnValue({ left: 196, top: 0, right: 796, bottom: 400, width: 600, height: 400, x: 196, y: 0, toJSON: () => ({}) });
  return { ...result, calls, canvas };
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

  it("assigns an instrument dropped on a phrase and exposes phrase MIME", () => {
    const { getByLabelText, calls } = setup();
    const card = getByLabelText("Night Figure, 1 notes");
    const sound = new Transfer(); sound.setData(INSTRUMENT_ID_MIME, "2");
    card.dispatchEvent(dragEvent("dragover", sound));
    card.dispatchEvent(dragEvent("drop", sound));
    expect(calls.assign).toHaveBeenCalledWith(7, 2);

    const grip = card.querySelector("[draggable='true']")!;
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

  it("uses semantic phrase entry for double click, Enter, and the edit button", () => {
    const zoomInto = vi.fn();
    const { getByLabelText, calls } = setup({ onZoomIntoPhrase: zoomInto });
    const card = getByLabelText("Night Figure, 1 notes") as HTMLElement;
    vi.spyOn(card, "getBoundingClientRect").mockReturnValue({ left: 216, top: 30, right: 420, bottom: 156, width: 204, height: 126, x: 216, y: 30, toJSON: () => ({}) });
    fireEvent.dblClick(card);
    fireEvent.keyDown(card, { key: "Enter" });
    fireEvent.click(getByLabelText("Edit Night Figure"));
    expect(zoomInto).toHaveBeenCalledTimes(3);
    expect(calls.edit).not.toHaveBeenCalled();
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

});
