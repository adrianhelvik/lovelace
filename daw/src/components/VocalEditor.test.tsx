// @vitest-environment jsdom
import { createSignal } from "solid-js";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@solidjs/testing-library";
import { afterEach, describe, expect, it, vi } from "vitest";

import { defaultVocalEdit, type VocalEdit, type VocalView } from "../vocal";
import { readVocalEdit, vocalReadOnlyReason } from "../warp";
import { createDocumentHistory } from "../history";
import { pushEscapeLayer } from "../escapeDismiss";
import VocalEditor, { takeErrorMessage } from "./VocalEditor";
import UiIcon from "./UiIcon";
import { render as renderIcon } from "solid-js/web";

// Two sung notes: C4 a little sharp, then E4 a little sharp. The editor
// opens at 240 px per second and 16 px per semitone row.
const ROW = 16;
const PPS = 240;
function takeView(patch: Partial<VocalView> = {}): VocalView {
  return {
    duration: 4,
    hop: 0.5,
    sung: [null, 60.2, 60.1, 60.3, null, 64.4, 64.5, 64.3, null],
    target: [null, 60.2, 60.1, 60.3, null, 64.4, 64.5, 64.3, null],
    notes: [
      { start: 0.5, end: 1.75, sung: 60.2, tuned: 60.2, target: 60.2, edited: false },
      { start: 2.5, end: 3.75, sung: 64.4, tuned: 64.4, target: 64.4, edited: false },
    ],
    key: "C major",
    ...patch,
  };
}

/** The same take with every note moved by `semitones`, as the backend plans
 *  it for `transpose: semitones`. Each note keeps its tuned pitch. */
function transposedView(semitones: number, patch: Partial<VocalView> = {}): VocalView {
  const view = takeView(patch);
  return {
    ...view,
    target: view.target.map((pitch) => (pitch === null ? null : pitch + semitones)),
    notes: view.notes.map((note) => ({ ...note, target: note.target + semitones })),
  };
}

/** The y of the first point of a pitch line, in grid pixels. */
function firstPointY(selector: string): number {
  const match = /^M[\d.]+ ([\d.]+)/.exec(document.querySelector(selector)!.getAttribute("d")!);
  return Number(match![1]);
}

/** The y of the middle of a block, in grid pixels. */
const blockMiddle = (block: HTMLElement) => parseFloat(block.style.top) + (ROW - 2) / 2;

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason: unknown) => void;
  const promise = new Promise<T>((res, rej) => { resolve = res; reject = rej; });
  return { promise, resolve, reject };
}

/** Render the editor the way the app hosts it: every change is written back
 *  into the clip's audio text, which flows back in as the `audio` prop. */
function renderEditor(audio: string, invoke = vi.fn(async (): Promise<VocalView> => takeView())) {
  const [text, setText] = createSignal(audio);
  const onChange = vi.fn((next: string) => setText(next));
  const onBeginEdit = vi.fn();
  const onClose = vi.fn();
  render(() => (
    <div style={{ position: "relative", width: "1200px", height: "600px" }}>
      <VocalEditor audio={text()} onChange={onChange} onBeginEdit={onBeginEdit} onClose={onClose}
        invoke={invoke as never} requestDelayMs={0} />
    </div>
  ));
  return { onChange, onBeginEdit, onClose, invoke, text };
}

const blocks = () => document.querySelectorAll<HTMLElement>("[data-vocal-note]");
const lastEdit = (onChange: ReturnType<typeof vi.fn>): VocalEdit => readVocalEdit(onChange.mock.lastCall![0] as string)!;

async function waitForBlocks(count = 2) {
  await waitFor(() => expect(blocks()).toHaveLength(count));
}

async function dragBlock(block: HTMLElement, rows: number, options: { altKey?: boolean } = {}) {
  await fireEvent.pointerDown(block, { button: 0, pointerId: 1, clientX: 200, clientY: 300 });
  await fireEvent.pointerMove(window, { pointerId: 1, clientX: 200, clientY: 300 - rows * ROW, ...options });
  await fireEvent.pointerUp(window, { pointerId: 1, clientX: 200, clientY: 300 - rows * ROW });
}

/** Drag the start or end of a block from one time to another, in seconds. */
async function dragEdge(block: HTMLElement, edge: "start" | "end", from: number, to: number) {
  const handle = block.querySelector<HTMLElement>(`[data-note-edge="${edge}"]`)!;
  await fireEvent.pointerDown(handle, { button: 0, pointerId: 3, clientX: from * PPS, clientY: 300 });
  await fireEvent.pointerMove(window, { pointerId: 3, clientX: to * PPS, clientY: 300 });
  await fireEvent.pointerUp(window, { pointerId: 3, clientX: to * PPS, clientY: 300 });
}

/** Rest the pointer over a block at a time, in seconds. */
const hoverBlock = (block: HTMLElement, seconds: number) => fireEvent.pointerMove(block, { pointerId: 1, clientX: seconds * PPS, clientY: 300 });

describe("VocalEditor", () => {
  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
  });

  it("asks for the view of the take with the edit read from the clip's text", async () => {
    const { invoke } = renderEditor('trim(vocal(file("takes/lead.wav"), key: "A minor", tune: 0.8), 1, 3)');
    expect(invoke).toHaveBeenCalledWith("vocal_view", {
      path: "takes/lead.wav",
      edit: { ...defaultVocalEdit(), key: "A minor", tune: 0.8 },
    });
  });

  it("shows a quiet line while the first view is pending", async () => {
    const pending = deferred<VocalView>();
    renderEditor('file("take.wav")', vi.fn(() => pending.promise));
    expect(screen.getByText("Listening to the take…")).toBeTruthy();
    pending.resolve(takeView());
    await waitForBlocks();
    expect(screen.queryByText("Listening to the take…")).toBeNull();
  });

  it("shows one block per note and draws both pitch lines", async () => {
    renderEditor('file("take.wav")');
    await waitForBlocks(2);
    expect(document.querySelector("[data-sung-line]")!.getAttribute("d")).toMatch(/^M/);
    // The unvoiced frame between the notes breaks the target line in two.
    expect(document.querySelector("[data-target-line]")!.getAttribute("d")!.match(/M/g)).toHaveLength(2);
  });

  it("marks a note set by hand with a shape and in its name, not only by colour", async () => {
    renderEditor('vocal(file("take.wav"), notes: [{ at: 0.5, length: 1.25, pitch: 62 }])', vi.fn(async () => takeView({
      notes: [
        { start: 0.5, end: 1.75, sung: 60.2, tuned: 62, target: 62, edited: true },
        { start: 2.5, end: 3.75, sung: 64.4, tuned: 64.4, target: 64.4, edited: false },
      ],
    })));
    await waitForBlocks();
    const [edited, automatic] = blocks();
    expect(edited!.dataset.edited).toBe("true");
    expect(edited!.getAttribute("aria-label")).toContain("set by hand");
    expect(automatic!.dataset.edited).toBe("false");
    expect(automatic!.getAttribute("aria-label")).not.toContain("set by hand");
    // A thin marker shows where the edited note was sung.
    expect(document.querySelectorAll("[data-sung-marker]")).toHaveLength(1);
  });

  it("writes a note edit when a block is dragged, snapped to the key", async () => {
    const { onChange } = renderEditor('vocal(file("take.wav"), key: "C major")');
    await waitForBlocks();
    // 60.2 moved up 1.1 rows is 61.3. C# is not in C major, so it lands on D4.
    await dragBlock(blocks()[0]!, 1.1);
    expect(onChange).toHaveBeenCalledTimes(1);
    expect(lastEdit(onChange).notes).toEqual([{ at: 0.5, length: 1.25, pitch: 62, vibrato: null, drift: null }]);
    expect(lastEdit(onChange).key).toBe("C major");
  });

  it("snaps to every semitone without a key and moves in cents while Alt is held", async () => {
    const { onChange } = renderEditor('file("take.wav")');
    await waitForBlocks();
    await dragBlock(blocks()[0]!, 1.1);
    expect(lastEdit(onChange).notes[0]!.pitch).toBe(61);
    await dragBlock(blocks()[1]!, 0.5, { altKey: true });
    expect(lastEdit(onChange).notes[1]!.pitch).toBe(64.9);
  });

  it("moves the block and shows the pitch while it is dragged", async () => {
    renderEditor('file("take.wav")');
    await waitForBlocks();
    const block = blocks()[0]!;
    const before = block.style.top;
    await fireEvent.pointerDown(block, { button: 0, pointerId: 1, clientY: 300 });
    await fireEvent.pointerMove(window, { pointerId: 1, clientY: 300 - 2 * ROW });
    expect(block.style.top).not.toBe(before);
    expect(document.querySelector("[data-drag-label]")!.textContent).toBe("D4 0 ct");
    await fireEvent.pointerUp(window, { pointerId: 1, clientY: 300 - 2 * ROW });
    expect(document.querySelector("[data-drag-label]")).toBeNull();
  });

  it("fits the rows to the sung notes and to where a block set by hand sounds", async () => {
    renderEditor('vocal(file("take.wav"), notes: [{ at: 0.5, length: 1.25, pitch: 80 }])', vi.fn(async () => takeView({
      notes: [
        { start: 0.5, end: 1.75, sung: 60.2, tuned: 80, target: 80, edited: true },
        { start: 2.5, end: 3.75, sung: 64.4, tuned: 64.4, target: 64.4, edited: false },
      ],
    })));
    await waitForBlocks();
    // The sung notes start at C4, so the rows reach four semitones below.
    expect(screen.getByText("G#3")).toBeTruthy();
    expect(screen.queryByText("F#3")).toBeNull();
    // The block sounds at G#5 (80), so the rows reach four semitones above it.
    expect(screen.getByText("C6")).toBeTruthy();
  });

  it("grows the rows to show a block moved by hand before the reply for it arrives", async () => {
    const replies: ReturnType<typeof deferred<VocalView>>[] = [];
    renderEditor('file("take.wav")', vi.fn(() => { const reply = deferred<VocalView>(); replies.push(reply); return reply.promise; }));
    replies[0]!.resolve(takeView());
    await waitForBlocks();
    expect(screen.queryByText("C#5")).toBeNull();
    await dragBlock(blocks()[0]!, 0);
    // Ten semitones up from 60.2 is 70.2, above the top row (A4). No reply has come back yet.
    for (let press = 0; press < 10; press++) await fireEvent.keyDown(window, { key: "ArrowUp" });
    expect(blocks()[0]!.getAttribute("aria-label")).toMatch(/^A#4 \+20 ct at/);
    expect(screen.getByText("C#5")).toBeTruthy();
  });

  it("draws a block where the note sounds, so transpose 12 puts it an octave above the sung line", async () => {
    renderEditor('vocal(file("take.wav"), transpose: 12)', vi.fn(async () => transposedView(12)));
    await waitForBlocks();
    const block = blocks()[0]!;
    // The note was sung at 60.2 and sounds at 72.2, which is C5 +20 ct.
    expect(block.getAttribute("aria-label")).toMatch(/^C5 \+20 ct at/);
    // The first point of each line is the first frame of this note.
    expect(firstPointY("[data-sung-line]") - blockMiddle(block)).toBeCloseTo(12 * ROW, 0);
    expect(firstPointY("[data-target-line]")).toBeCloseTo(blockMiddle(block), 0);
  });

  it("writes the pitch before transpose when a block is dropped, so C5 with transpose 12 writes C4", async () => {
    const { onChange } = renderEditor('vocal(file("take.wav"), transpose: 12)', vi.fn(async () => transposedView(12)));
    await waitForBlocks();
    // The block sounds at 72.2. Dropped 0.2 rows lower, it lands on C5 (72).
    await dragBlock(blocks()[0]!, -0.2);
    expect(lastEdit(onChange).notes).toEqual([{ at: 0.5, length: 1.25, pitch: 60, vibrato: null, drift: null }]);
    expect(lastEdit(onChange).transpose).toEqual([[0, 12]]);
    // The block stays where it was dropped.
    await waitFor(() => expect(blocks()[0]!.getAttribute("aria-label")).toMatch(/^C5 at/));
    // With Alt, the pitch moves in cents from where the block sounds.
    await dragBlock(blocks()[0]!, 0.5, { altKey: true });
    expect(lastEdit(onChange).notes[0]!.pitch).toBe(60.5);
  });

  it("snaps the pitch a block sounds at to the key, not the pitch before transpose", async () => {
    const { onChange } = renderEditor('vocal(file("take.wav"), key: "C major", transpose: 1)', vi.fn(async () => transposedView(1)));
    await waitForBlocks();
    // The block sounds at 61.2. Moved up 0.9 rows, it is nearest to D4 (62), which is in C major.
    await dragBlock(blocks()[0]!, 0.9);
    // D4 less the one semitone of transpose is C#4 (61).
    expect(lastEdit(onChange).notes[0]!.pitch).toBe(61);
  });

  it("writes the C a third below when a block is dropped on E with harmony 2 in A minor", async () => {
    // Sung at A4 and C5. Harmony 2 in A minor moves A4 up to C5 and C5 up to E5.
    const harmonyView = (): VocalView => takeView({
      sung: [null, 69, 69.1, 68.9, null, 72, 72.1, 71.9, null],
      target: [null, 72, 72.1, 71.9, null, 76, 76.1, 75.9, null],
      notes: [
        { start: 0.5, end: 1.75, sung: 69, tuned: 69, target: 72, edited: false },
        { start: 2.5, end: 3.75, sung: 72, tuned: 72, target: 76, edited: false },
      ],
      key: "A minor",
    });
    const { onChange } = renderEditor('vocal(file("take.wav"), key: "A minor", tune: 1, harmony: 2)', vi.fn(async () => harmonyView()));
    await waitForBlocks();
    // The block sounds at C5 (72). Four rows up is E5 (76).
    await dragBlock(blocks()[0]!, 4);
    // Harmony moves C5 up to E5, so the note is set to C5 (72).
    expect(lastEdit(onChange).notes).toEqual([{ at: 0.5, length: 1.25, pitch: 72, vibrato: null, drift: null }]);
    // Until the reply has the new pitch, the block stays on E5.
    await waitFor(() => expect(blocks()[0]!.getAttribute("aria-label")).toMatch(/^E5 at/));
  });

  it("fits the rows to the sung notes and to where they sound an octave up", async () => {
    renderEditor('vocal(file("take.wav"), transpose: 12)', vi.fn(async () => transposedView(12)));
    await waitForBlocks();
    // Sung from C4 to E4, sounding from C5 to E5. The rows reach four semitones past both.
    expect(screen.getByText("G#3")).toBeTruthy();
    expect(screen.queryByText("F#3")).toBeNull();
    expect(screen.getByText("A5")).toBeTruthy();
    expect(screen.queryByText("A#5")).toBeNull();
  });

  it("fits the rows to the sung notes and to where they sound an octave down", async () => {
    renderEditor('vocal(file("take.wav"), transpose: -12)', vi.fn(async () => transposedView(-12)));
    await waitForBlocks();
    // Sung from C4 to E4, sounding from C3 to E3. The rows reach four semitones past both.
    expect(screen.getByText("G#2")).toBeTruthy();
    expect(screen.queryByText("F#2")).toBeNull();
    expect(screen.getByText("A4")).toBeTruthy();
    expect(screen.queryByText("A#4")).toBeNull();
  });

  it("grows the rows to show a block set by hand where it sounds", async () => {
    renderEditor('vocal(file("take.wav"), transpose: 12, notes: [{ at: 0.5, length: 1.25, pitch: 80 }])',
      vi.fn(async () => transposedView(12, { notes: [
        { start: 0.5, end: 1.75, sung: 60.2, tuned: 80, target: 80, edited: true },
        { start: 2.5, end: 3.75, sung: 64.4, tuned: 64.4, target: 64.4, edited: false },
      ] })));
    await waitForBlocks();
    // G#5 (80) is set by hand and sounds at G#6 (92), so the rows reach two semitones above that.
    expect(blocks()[0]!.getAttribute("aria-label")).toMatch(/^G#6 at/);
    expect(screen.getByText("A#6")).toBeTruthy();
  });

  it("does not write anything for a click without movement", async () => {
    const { onChange } = renderEditor('file("take.wav")');
    await waitForBlocks();
    await dragBlock(blocks()[0]!, 0);
    expect(onChange).not.toHaveBeenCalled();
    expect(blocks()[0]!.getAttribute("aria-pressed")).toBe("true");
  });

  it("nudges the selected block by a semitone, by 10 cents with Alt and by 1 cent with Shift and Alt", async () => {
    const { onChange } = renderEditor('file("take.wav")');
    await waitForBlocks();
    await dragBlock(blocks()[0]!, 0);
    await fireEvent.keyDown(window, { key: "ArrowUp" });
    expect(lastEdit(onChange).notes[0]!.pitch).toBe(61.2);
    await fireEvent.keyDown(window, { key: "ArrowDown", altKey: true });
    expect(lastEdit(onChange).notes[0]!.pitch).toBe(61.1);
    await fireEvent.keyDown(window, { key: "ArrowUp", altKey: true, shiftKey: true });
    expect(lastEdit(onChange).notes[0]!.pitch).toBe(61.11);
    expect(onChange).toHaveBeenCalledTimes(3);
  });

  it("shows the pitch next to a block that the arrow keys move", async () => {
    renderEditor('file("take.wav")');
    await waitForBlocks();
    await dragBlock(blocks()[0]!, 0);
    expect(document.querySelector("[data-drag-label]")).toBeNull();
    await fireEvent.keyDown(window, { key: "ArrowUp" });
    expect(document.querySelector("[data-drag-label]")!.textContent).toBe("C#4 +20 ct");
    await fireEvent.keyDown(window, { key: "ArrowUp", altKey: true, shiftKey: true });
    expect(document.querySelector("[data-drag-label]")!.textContent).toBe("C#4 +21 ct");
  });

  it("splits the note under the pointer at the pointer's time when S is pressed", async () => {
    const { onChange, onBeginEdit } = renderEditor('file("take.wav")');
    await waitForBlocks();
    await hoverBlock(blocks()[0]!, 1);
    await fireEvent.keyDown(window, { key: "s" });
    expect(lastEdit(onChange).notes).toEqual([
      { at: 0.5, length: 0.5, pitch: null, vibrato: null, drift: null },
      { at: 1, length: 0.75, pitch: null, vibrato: null, drift: null },
    ]);
    expect(onChange).toHaveBeenCalledTimes(1);
    expect(onBeginEdit).toHaveBeenCalledTimes(1);
  });

  it("splits at the pointer on a Cmd-click or Ctrl-click of a block", async () => {
    const { onChange } = renderEditor('file("take.wav")');
    await waitForBlocks();
    await fireEvent.pointerDown(blocks()[0]!, { button: 0, pointerId: 1, clientX: 1.2 * PPS, clientY: 300, metaKey: true });
    expect(lastEdit(onChange).notes.map((note) => [note.at, note.length])).toEqual([[0.5, 0.7], [1.2, 0.55]]);
    await fireEvent.pointerDown(blocks()[1]!, { button: 0, pointerId: 1, clientX: 3 * PPS, clientY: 300, ctrlKey: true });
    expect(lastEdit(onChange).notes.map((note) => [note.at, note.length])).toEqual([[0.5, 0.7], [1.2, 0.55], [2.5, 0.5], [3, 0.75]]);
  });

  it("does not split closer than 30 ms to an end, away from a block, or on Cmd-S", async () => {
    const { onChange, onBeginEdit } = renderEditor('file("take.wav")');
    await waitForBlocks();
    await hoverBlock(blocks()[0]!, 1.73);
    await fireEvent.keyDown(window, { key: "s" });
    await hoverBlock(blocks()[0]!, 0.52);
    await fireEvent.keyDown(window, { key: "s" });
    await hoverBlock(blocks()[0]!, 1);
    await fireEvent.keyDown(window, { key: "s", metaKey: true });
    await fireEvent.pointerLeave(blocks()[0]!);
    await fireEvent.keyDown(window, { key: "s" });
    expect(onChange).not.toHaveBeenCalled();
    expect(onBeginEdit).not.toHaveBeenCalled();
  });

  it("moves the end of a note when its right edge is dragged, in one undo step", async () => {
    const { onChange, onBeginEdit } = renderEditor('file("take.wav")');
    await waitForBlocks();
    await dragEdge(blocks()[0]!, "end", 1.75, 2);
    expect(lastEdit(onChange).notes).toEqual([{ at: 0.5, length: 1.5, pitch: null, vibrato: null, drift: null }]);
    expect(onChange).toHaveBeenCalledTimes(1);
    expect(onBeginEdit).toHaveBeenCalledTimes(1);
  });

  it("keeps the pitch set by hand when an edge moves", async () => {
    const { onChange } = renderEditor('vocal(file("take.wav"), notes: [{ at: 0.5, length: 1.25, pitch: 62 }])');
    await waitForBlocks();
    await dragEdge(blocks()[0]!, "start", 0.5, 0.25);
    expect(lastEdit(onChange).notes).toEqual([{ at: 0.25, length: 1.5, pitch: 62, vibrato: null, drift: null }]);
  });

  it("keeps a note at least 30 ms long and inside the take when an edge is dragged", async () => {
    const { onChange } = renderEditor('file("take.wav")');
    await waitForBlocks();
    await dragEdge(blocks()[0]!, "end", 1.75, 0.1);
    expect(lastEdit(onChange).notes[0]).toMatchObject({ at: 0.5, length: 0.03 });
    await dragEdge(blocks()[1]!, "end", 3.75, 5);
    expect(lastEdit(onChange).notes[1]).toMatchObject({ at: 2.5, length: 1.5 });
    // The view still ends this note at 3.75 s. Its start stops at 0, and the
    // 30 ms note it now covers is removed.
    await dragEdge(blocks()[1]!, "start", 2.5, -1);
    expect(lastEdit(onChange).notes).toEqual([{ at: 0, length: 3.75, pitch: null, vibrato: null, drift: null }]);
  });

  it("shrinks a neighbour set by hand when an edge is dragged into it, and removes it when under 30 ms is left", async () => {
    const both = 'vocal(file("take.wav"), notes: [{ at: 0.5, length: 1.25, pitch: 62 }, { at: 2.5, length: 1.25, pitch: 66 }])';
    const { onChange } = renderEditor(both);
    await waitForBlocks();
    await dragEdge(blocks()[0]!, "end", 1.75, 2.75);
    expect(lastEdit(onChange).notes).toEqual([
      { at: 0.5, length: 2.25, pitch: 62, vibrato: null, drift: null },
      { at: 2.75, length: 1, pitch: 66, vibrato: null, drift: null },
    ]);
    cleanup();
    const second = renderEditor(both);
    await waitForBlocks();
    await dragEdge(blocks()[0]!, "end", 1.75, 3.73);
    expect(lastEdit(second.onChange).notes).toEqual([{ at: 0.5, length: 3.23, pitch: 62, vibrato: null, drift: null }]);
  });

  it("moves the block edge and shows the time while an edge is dragged", async () => {
    renderEditor('file("take.wav")');
    await waitForBlocks();
    const block = blocks()[0]!;
    const handle = block.querySelector<HTMLElement>('[data-note-edge="end"]')!;
    expect(handle.className).toContain("cursor-ew-resize");
    await fireEvent.pointerDown(handle, { button: 0, pointerId: 3, clientX: 1.75 * PPS, clientY: 300 });
    await fireEvent.pointerMove(window, { pointerId: 3, clientX: 2 * PPS, clientY: 300 });
    expect(block.style.width).toBe(`${1.5 * PPS}px`);
    expect(document.querySelector("[data-drag-label]")!.textContent).toBe("2 s");
    await fireEvent.pointerUp(window, { pointerId: 3, clientX: 2 * PPS, clientY: 300 });
    expect(document.querySelector("[data-drag-label]")).toBeNull();
  });

  it("plays from the clip time of a click on the ruler, and counts the trim", async () => {
    const onSeekSeconds = vi.fn();
    render(() => <VocalEditor audio={'trim(file("take.wav"), 1, 4)'} onChange={() => {}} onSeekSeconds={onSeekSeconds}
      invoke={vi.fn(async () => takeView()) as never} requestDelayMs={0} />);
    await waitForBlocks();
    const ruler = document.querySelector<HTMLElement>("[data-vocal-ruler]")!;
    // 2.5 s into the file is 1.5 s into a clip trimmed to start at 1 s.
    await fireEvent.pointerDown(ruler, { button: 0, pointerId: 4, clientX: 2.5 * PPS });
    await fireEvent.pointerUp(window, { button: 0, pointerId: 4, clientX: 2.5 * PPS });
    expect(onSeekSeconds).toHaveBeenCalledWith(1.5);
    // A click before the trim plays from the start of the clip.
    await fireEvent.pointerDown(ruler, { button: 0, pointerId: 4, clientX: 0.5 * PPS });
    expect(onSeekSeconds).toHaveBeenLastCalledWith(0);
  });

  it("moves the playhead line with a drag along the ruler and plays from where it is let go", async () => {
    const onSeekSeconds = vi.fn();
    render(() => <VocalEditor audio={'file("take.wav")'} onChange={() => {}} onSeekSeconds={onSeekSeconds} playheadSeconds={0}
      invoke={vi.fn(async () => takeView()) as never} requestDelayMs={0} />);
    await waitForBlocks();
    const ruler = document.querySelector<HTMLElement>("[data-vocal-ruler]")!;
    const line = () => document.querySelector<HTMLElement>("[data-vocal-playhead]")!;
    expect(line().style.left).toBe("0px");
    await fireEvent.pointerDown(ruler, { button: 0, pointerId: 4, clientX: 1 * PPS });
    await fireEvent.pointerMove(window, { pointerId: 4, clientX: 3 * PPS });
    expect(line().style.left).toBe(`${3 * PPS}px`);
    await fireEvent.pointerUp(window, { pointerId: 4, clientX: 3 * PPS });
    expect(onSeekSeconds.mock.calls).toEqual([[1], [3]]);
  });

  it("lists the gestures of the grid or the lane, whichever the pointer is over", async () => {
    renderEditor('file("take.wav")');
    await waitForBlocks();
    const hint = () => document.querySelector("[data-hint]")!.textContent;
    expect(hint()).toBe("Click the ruler to play from there · drag a note to set its pitch, Alt for cents · drag an edge to move it"
      + " · S or ⌘/Ctrl-click to split at the pointer · double-click to reset · arrows move a semitone, Alt 10 cents, Shift-Alt 1 cent");
    await fireEvent.pointerEnter(document.querySelector("svg[data-lane]")!.parentElement!);
    expect(hint()).toBe("Click to add a point · double-click or Delete to remove");
    await fireEvent.pointerEnter(document.querySelector("[data-vocal-grid]")!);
    expect(hint()).toContain("S or ⌘/Ctrl-click to split at the pointer");
  });

  it("puts the selected note first in the panel, with its pitch, vibrato, drift, split and reset", async () => {
    renderEditor('file("take.wav")');
    await waitForBlocks();
    await dragBlock(blocks()[0]!, 0);
    const sections = [...document.querySelectorAll('aside[aria-label="Vocal settings"] > section')];
    expect(sections.map((section) => section.getAttribute("aria-label"))).toEqual(["Selected note", "Starting points", "Take"]);
    const note = within(sections[0] as HTMLElement);
    expect(note.getByLabelText("Note pitch")).toBeTruthy();
    expect(note.getByLabelText("Note vibrato slider")).toBeTruthy();
    expect(note.getByLabelText("Note drift slider")).toBeTruthy();
    for (const name of ["Split at playhead", "Split in half", "Reset note"]) expect(note.getByRole("button", { name })).toBeTruthy();
  });

  it("leaves arrow keys alone while a text field has focus", async () => {
    const { onChange } = renderEditor('file("take.wav")');
    await waitForBlocks();
    await dragBlock(blocks()[0]!, 0);
    await fireEvent.keyDown(screen.getByLabelText("Tune value"), { key: "ArrowUp" });
    expect(onChange).not.toHaveBeenCalled();
  });

  it("clears the edit of a block on double-click", async () => {
    const { onChange } = renderEditor('trim(vocal(file("take.wav"), notes: [{ at: 0.5, length: 1.25, pitch: 62 }]), 0, 4)', vi.fn(async () => takeView({
      notes: [
        { start: 0.5, end: 1.75, sung: 60.2, tuned: 62, target: 62, edited: true },
        { start: 2.5, end: 3.75, sung: 64.4, tuned: 64.4, target: 64.4, edited: false },
      ],
    })));
    await waitForBlocks();
    await fireEvent.dblClick(blocks()[0]!);
    expect(onChange).toHaveBeenLastCalledWith('trim(file("take.wav"), 0, 4)');
  });

  it("splits the selected note in half", async () => {
    const { onChange } = renderEditor('file("take.wav")');
    await waitForBlocks();
    await dragBlock(blocks()[0]!, 0);
    await fireEvent.click(screen.getByRole("button", { name: "Split in half" }));
    expect(lastEdit(onChange).notes).toEqual([
      { at: 0.5, length: 0.625, pitch: null, vibrato: null, drift: null },
      { at: 1.125, length: 0.625, pitch: null, vibrato: null, drift: null },
    ]);
  });

  it("writes the take controls", async () => {
    const { onChange, onBeginEdit } = renderEditor('file("take.wav")');
    await waitForBlocks();
    const tune = screen.getByLabelText("Tune slider");
    await fireEvent.pointerDown(tune);
    expect(onBeginEdit).toHaveBeenCalled();
    await fireEvent.input(tune, { target: { value: "0.5" } });
    expect(onChange).toHaveBeenLastCalledWith('vocal(file("take.wav"), tune: 0.5)');
    await fireEvent.input(screen.getByLabelText("Glide slider"), { target: { value: "100" } });
    expect(onChange).toHaveBeenLastCalledWith('vocal(file("take.wav"), tune: 0.5, glide: 0.1)');
    await fireEvent.input(screen.getByLabelText("Gender slider"), { target: { value: "-0.4" } });
    expect(onChange).toHaveBeenLastCalledWith('vocal(file("take.wav"), tune: 0.5, glide: 0.1, gender: -0.4)');
  });

  it("writes the key from the pickers and from the detected key", async () => {
    const { onChange } = renderEditor('file("take.wav")');
    await waitForBlocks();
    await fireEvent.change(screen.getByLabelText("Key root"), { target: { value: "9" } });
    expect(onChange).toHaveBeenLastCalledWith('vocal(file("take.wav"), key: "A major")');
    await fireEvent.change(screen.getByLabelText("Scale"), { target: { value: "minor" } });
    expect(onChange).toHaveBeenLastCalledWith('vocal(file("take.wav"), key: "A minor")');
    await fireEvent.click(screen.getByRole("button", { name: "Use C major" }));
    expect(onChange).toHaveBeenLastCalledWith('vocal(file("take.wav"), key: "C major")');
    expect(screen.queryByRole("button", { name: "Use C major" })).toBeNull();
    await fireEvent.change(screen.getByLabelText("Key root"), { target: { value: "any" } });
    expect(onChange).toHaveBeenLastCalledWith('file("take.wav")');
  });

  it("applies a starting point in one click", async () => {
    const { onChange } = renderEditor('file("take.wav")');
    await waitForBlocks();
    await fireEvent.click(screen.getByRole("button", { name: "Natural" }));
    expect(onChange).toHaveBeenLastCalledWith('vocal(file("take.wav"), key: "C major", tune: 0.8)');
    await fireEvent.click(screen.getByRole("button", { name: "Hard tune" }));
    expect(onChange).toHaveBeenLastCalledWith('vocal(file("take.wav"), key: "C major", tune: 1, glide: 0, vibrato: 0, drift: 0)');
    await fireEvent.click(screen.getByRole("button", { name: "Deeper voice" }));
    expect(lastEdit(onChange).gender).toEqual([[0, -0.5]]);
    await fireEvent.click(screen.getByRole("button", { name: "Reset" }));
    expect(onChange).toHaveBeenLastCalledWith('file("take.wav")');
  });

  it("starts a female or male lead in one undo step each and keeps every other field", async () => {
    const rest = 'glide: 0.1, vibrato: 0.5, harmony: 2';
    const notes = 'notes: [{ at: 0.5, length: 1.25, pitch: 62, vibrato: 0.3 }]';
    const { onChange, onBeginEdit } = renderEditor(
      `vocal(file("take.wav"), ${rest}, formant: 2, tension: line { 0: 0, 1: 0.5 }, ${notes})`);
    await waitForBlocks();
    const steps = onBeginEdit.mock.calls.length;
    const changes = onChange.mock.calls.length;

    await fireEvent.click(screen.getByRole("button", { name: "Female lead" }));
    // The take was not tuned and had no key, so it is tuned fully to the detected key.
    expect(onChange).toHaveBeenLastCalledWith(`vocal(file("take.wav"), key: "C major", tune: 1, ${rest}, `
      + `transpose: 12, formant: 2, gender: 0.9, breath: 0.12, tension: line { 0: 0, 1: 0.5 }, ${notes})`);
    expect(onBeginEdit.mock.calls.length - steps).toBe(1);
    expect(onChange.mock.calls.length - changes).toBe(1);

    await fireEvent.click(screen.getByRole("button", { name: "Male lead" }));
    // Male lead leaves breath alone, so the breath from Female lead stays.
    expect(onChange).toHaveBeenLastCalledWith(`vocal(file("take.wav"), key: "C major", tune: 1, ${rest}, `
      + `transpose: -12, formant: 2, gender: -0.9, breath: 0.12, tension: line { 0: 0, 1: 0.5 }, ${notes})`);
    expect(onBeginEdit.mock.calls.length - steps).toBe(2);
    expect(onChange.mock.calls.length - changes).toBe(2);
  });

  it("keeps the key the user chose when a lead starting point tunes the take", async () => {
    const { onChange } = renderEditor('vocal(file("take.wav"), key: "A minor")');
    await waitForBlocks();
    await fireEvent.click(screen.getByRole("button", { name: "Male lead" }));
    expect(onChange).toHaveBeenLastCalledWith('vocal(file("take.wav"), key: "A minor", tune: 1, transpose: -12, gender: -0.9)');
  });

  it("leaves tune and key alone when a lead starting point finds the take already tuned", async () => {
    const { onChange } = renderEditor('vocal(file("take.wav"), tune: 0.5)');
    await waitForBlocks();
    await fireEvent.click(screen.getByRole("button", { name: "Female lead" }));
    expect(onChange).toHaveBeenLastCalledWith('vocal(file("take.wav"), tune: 0.5, transpose: 12, gender: 0.9, breath: 0.12)');
  });

  it("tunes the take with no key when the view offers no detected key", async () => {
    const { onChange } = renderEditor('file("take.wav")', vi.fn(async () => takeView({ key: null })));
    await waitForBlocks();
    await fireEvent.click(screen.getByRole("button", { name: "Female lead" }));
    expect(onChange).toHaveBeenLastCalledWith('vocal(file("take.wav"), tune: 1, transpose: 12, gender: 0.9, breath: 0.12)');
  });

  it("adds a point to a lane where it is clicked", async () => {
    const { onChange } = renderEditor('file("take.wav")');
    await waitForBlocks();
    const lane = document.querySelector<SVGSVGElement>("svg[data-lane='formant']")!;
    // One second in, at the top of the lane, which is +12 semitones.
    await fireEvent.pointerDown(lane, { button: 0, pointerId: 2, clientX: 240, clientY: 8 });
    await fireEvent.pointerUp(window, { pointerId: 2, clientX: 240, clientY: 8 });
    expect(onChange).toHaveBeenLastCalledWith('vocal(file("take.wav"), formant: line { 0: 0, 1: 12 })');
  });

  it("removes a lane point on double-click", async () => {
    const { onChange } = renderEditor('vocal(file("take.wav"), formant: line { 0: 0, 1: 3, 2: 0 })');
    await waitForBlocks();
    await fireEvent.dblClick(document.querySelector("[data-lane-point='1']")!);
    expect(onChange).toHaveBeenLastCalledWith('vocal(file("take.wav"), formant: line { 0: 0, 2: 0 })');
  });

  it("asks again after an edit, with the new edit", async () => {
    const { invoke } = renderEditor('file("take.wav")');
    await waitForBlocks();
    await fireEvent.click(screen.getByRole("button", { name: "Hard tune" }));
    await waitFor(() => expect(invoke).toHaveBeenCalledTimes(2));
    expect(invoke).toHaveBeenLastCalledWith("vocal_view", {
      path: "take.wav",
      edit: { ...defaultVocalEdit(), tune: 1, glide: 0, vibrato: 0, drift: 0 },
    });
  });

  it("says which file is missing when the backend cannot find it", async () => {
    renderEditor('file("/takes/missing.wav")', vi.fn(async () => {
      throw "failed to read the audio file: I/O error: No such file or directory (os error 2)";
    }));
    const alert = await screen.findByRole("alert");
    expect(alert.textContent).toBe('Could not find the file "/takes/missing.wav".');
    expect(screen.queryByText("Listening to the take…")).toBeNull();
  });

  it("asks for a full path when the backend cannot find a file given by a short path", async () => {
    renderEditor('file("missing.wav")', vi.fn(async () => { throw "No such file: missing.wav"; }));
    const alert = await screen.findByRole("alert");
    expect(alert.textContent).toBe('Could not find the file "missing.wav". Give the clip the full path to the file.');
  });

  it("says which file could not be read for every other failure", () => {
    expect(takeErrorMessage("C:\\takes\\lead.wav", "The system cannot find the file specified. (os error 2)"))
      .toBe('Could not find the file "C:\\takes\\lead.wav".');
    expect(takeErrorMessage("/takes/notes.txt", "failed to read the audio file: unsupported format: the file is not a WAV, MP3, FLAC or AIFF file"))
      .toBe('Could not read the file "/takes/notes.txt" because it is not a WAV, MP3, FLAC or AIFF file.');
    expect(takeErrorMessage("/takes/lead.mp3", "failed to read the audio file: invalid format: no MP3 frame found"))
      .toBe('Could not read the file "/takes/lead.mp3". It looks like a damaged audio file.');
    expect(takeErrorMessage("/takes/lead.wav", new Error("vocal view join: task panicked")))
      .toBe('Could not read the file "/takes/lead.wav". The error was: vocal view join: task panicked');
  });

  it("shows text it does not model read-only and never writes it", async () => {
    const { onChange, invoke } = renderEditor('vocal(file("take.wav"), tune: amount)');
    await waitForBlocks();
    expect(invoke).toHaveBeenCalledWith("vocal_view", { path: "take.wav", edit: null });
    expect(screen.getByText("This vocal edit was written in source. Change it in the source editor.")).toBeTruthy();
    expect(screen.queryByLabelText("Tune slider")).toBeNull();
    await dragBlock(blocks()[0]!, 2);
    await fireEvent.keyDown(window, { key: "ArrowUp" });
    await fireEvent.dblClick(blocks()[0]!);
    expect(onChange).not.toHaveBeenCalled();
  });

  it("drops a reply that arrives after a newer one", async () => {
    const first = deferred<VocalView>();
    const second = deferred<VocalView>();
    const invoke = vi.fn()
      .mockImplementationOnce(() => first.promise)
      .mockImplementationOnce(() => second.promise);
    renderEditor('file("take.wav")', invoke);
    await fireEvent.click(screen.getByRole("button", { name: "Hard tune" }));
    await waitFor(() => expect(invoke).toHaveBeenCalledTimes(2));
    second.resolve(takeView());
    await waitForBlocks(2);
    first.resolve(takeView({ notes: [{ start: 0.5, end: 1.75, sung: 60.2, tuned: 60.2, target: 60.2, edited: false }] }));
    await first.promise;
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(blocks()).toHaveLength(2);
  });

  it("closes on Escape once nothing is selected", async () => {
    const { onClose } = renderEditor('file("take.wav")');
    await waitForBlocks();
    await dragBlock(blocks()[0]!, 0);
    await fireEvent.keyDown(window, { key: "Escape" });
    expect(onClose).not.toHaveBeenCalled();
    await fireEvent.keyDown(window, { key: "Escape" });
    expect(onClose).toHaveBeenCalledTimes(1);
  });
});

describe("VocalEditor Curve tool", () => {
  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
  });

  const grid = () => document.querySelector<HTMLElement>("[data-vocal-grid]")!;
  const dots = () => document.querySelectorAll<HTMLElement>("[data-bend-point]");
  const freshBend = "bend: line { 1.12: 0, 1.24: 0.35, 1.36: 0 }";

  /** Press the grid at `seconds`, then drag up by `rows` semitone rows in steps. */
  async function bendAt(seconds: number, rows: number, options: { shiftKey?: boolean; release?: boolean } = {}) {
    await fireEvent.pointerDown(grid(), { button: 0, pointerId: 5, clientX: seconds * PPS, clientY: 300 });
    for (const part of [0.75, 1]) {
      await fireEvent.pointerMove(window, { pointerId: 5, clientX: seconds * PPS, clientY: 300 - rows * part * ROW, shiftKey: options.shiftKey });
    }
    if (options.release !== false) await fireEvent.pointerUp(window, { pointerId: 5, clientX: seconds * PPS, clientY: 300 - rows * ROW });
  }

  it("switches between Notes and Curve with the buttons and with N and C", async () => {
    renderEditor('file("take.wav")');
    await waitForBlocks();
    const notes = screen.getByRole("button", { name: "Notes" });
    const curve = screen.getByRole("button", { name: "Curve" });
    expect(notes.getAttribute("aria-pressed")).toBe("true");
    expect(notes.title).toContain("· N");
    expect(curve.title).toContain("· C");
    await fireEvent.keyDown(window, { key: "c" });
    expect(curve.getAttribute("aria-pressed")).toBe("true");
    await fireEvent.keyDown(window, { key: "n" });
    expect(notes.getAttribute("aria-pressed")).toBe("true");
    await fireEvent.click(curve);
    expect(curve.getAttribute("aria-pressed")).toBe("true");
  });

  it("dims the blocks in Curve so they do not take the pointer", async () => {
    renderEditor('file("take.wav")');
    await waitForBlocks();
    await fireEvent.keyDown(window, { key: "c" });
    expect(blocks()[0]!.className).toContain("pointer-events-none");
    expect(blocks()[0]!.className).toContain("opacity-35");
  });

  it("bends the line near a press anywhere in the grid, in cents, with an anchor on each side", async () => {
    const { onChange } = renderEditor('file("take.wav")');
    await waitForBlocks();
    await fireEvent.keyDown(window, { key: "c" });
    await bendAt(1.24, 0.35);
    expect(onChange).toHaveBeenLastCalledWith(`vocal(file("take.wav"), ${freshBend})`);
    expect(lastEdit(onChange).notes).toEqual([]);
  });

  it("snaps the bend to whole semitones while Shift is held", async () => {
    const { onChange } = renderEditor('file("take.wav")');
    await waitForBlocks();
    await fireEvent.keyDown(window, { key: "c" });
    await bendAt(1.24, 1.4, { shiftKey: true });
    expect(lastEdit(onChange).bend).toEqual([[1.12, 0], [1.24, 1], [1.36, 0]]);
  });

  it("makes a bend drag one undo step and sends the edit while it moves, so the line follows", async () => {
    const { onChange, onBeginEdit, invoke } = renderEditor('file("take.wav")');
    await waitForBlocks();
    await fireEvent.keyDown(window, { key: "c" });
    await bendAt(1.24, 0.35, { release: false });
    expect(onBeginEdit).toHaveBeenCalledTimes(1);
    expect(onChange.mock.calls.length).toBeGreaterThanOrEqual(2);
    await waitFor(() => expect(invoke).toHaveBeenLastCalledWith("vocal_view", expect.objectContaining({
      edit: expect.objectContaining({ bend: [[1.12, 0], [1.24, 0.35], [1.36, 0]] }),
    })));
    await fireEvent.pointerUp(window, { pointerId: 5, clientX: 1.24 * PPS, clientY: 300 - 0.35 * ROW });
    expect(onBeginEdit).toHaveBeenCalledTimes(1);
  });

  it("shows the bend and the time next to the point while it is dragged", async () => {
    renderEditor('file("take.wav")');
    await waitForBlocks();
    await fireEvent.keyDown(window, { key: "c" });
    await bendAt(1.24, 0.35, { release: false });
    expect(document.querySelector("[data-bend-readout]")!.textContent).toBe("+35 ct at 1.24 s");
    await fireEvent.pointerUp(window, { pointerId: 5 });
    expect(document.querySelector("[data-bend-readout]")).toBeNull();
  });

  it("shows each bend point as a dot on the target line", async () => {
    renderEditor(`vocal(file("take.wav"), ${freshBend})`);
    await waitForBlocks();
    expect(dots()).toHaveLength(3);
    // 1.24 s falls on frame 2 of the take, which the target line draws at x 240.
    const middle = dots()[1]!;
    expect(middle.style.left).toBe(`${1.24 * PPS}px`);
    const lineY = Number(/[ML]240\.0 ([\d.]+)/.exec(document.querySelector("[data-target-line]")!.getAttribute("d")!)![1]);
    expect(parseFloat(middle.style.top)).toBeCloseTo(lineY, 0);
    expect(middle.getAttribute("aria-label")).toBe("Bend +35 ct at 1.24 s. Delete removes it.");
  });

  it("moves a dot in time and value, but not past its neighbours", async () => {
    const { onChange } = renderEditor(`vocal(file("take.wav"), ${freshBend})`);
    await waitForBlocks();
    await fireEvent.keyDown(window, { key: "c" });
    const middle = dots()[1]!;
    await fireEvent.pointerDown(middle, { button: 0, pointerId: 6, clientX: 1.24 * PPS, clientY: 300 });
    await fireEvent.pointerMove(window, { pointerId: 6, clientX: 2 * PPS, clientY: 300 - 0.15 * ROW });
    await fireEvent.pointerUp(window, { pointerId: 6, clientX: 2 * PPS, clientY: 300 - 0.15 * ROW });
    expect(lastEdit(onChange).bend).toEqual([[1.12, 0], [1.359, 0.5], [1.36, 0]]);
  });

  it("removes a dot on double-click or Delete, and drops the points that then change nothing", async () => {
    const { onChange } = renderEditor(`vocal(file("take.wav"), ${freshBend})`);
    await waitForBlocks();
    await fireEvent.keyDown(window, { key: "c" });
    await fireEvent.dblClick(dots()[1]!);
    expect(onChange).toHaveBeenLastCalledWith('file("take.wav")');
    cleanup();
    const second = renderEditor(`vocal(file("take.wav"), ${freshBend})`);
    await waitForBlocks();
    await fireEvent.keyDown(window, { key: "c" });
    await fireEvent.keyDown(dots()[1]!, { key: "Delete" });
    expect(second.onChange).toHaveBeenLastCalledWith('file("take.wav")');
  });

  it("clears the bend on Reset and keeps it for the other starting points", async () => {
    const { onChange } = renderEditor(`vocal(file("take.wav"), ${freshBend})`);
    await waitForBlocks();
    await fireEvent.click(screen.getByRole("button", { name: "Hard tune" }));
    expect(lastEdit(onChange).bend).toEqual([[1.12, 0], [1.24, 0.35], [1.36, 0]]);
    await fireEvent.click(screen.getByRole("button", { name: "Male lead" }));
    expect(lastEdit(onChange).bend).toEqual([[1.12, 0], [1.24, 0.35], [1.36, 0]]);
    await fireEvent.click(screen.getByRole("button", { name: "Reset" }));
    expect(onChange).toHaveBeenLastCalledWith('file("take.wav")');
  });

  it("lists the Curve gestures in the hint line while Curve is on", async () => {
    renderEditor('file("take.wav")');
    await waitForBlocks();
    const hint = () => document.querySelector("[data-hint]")!.textContent;
    await fireEvent.keyDown(window, { key: "c" });
    expect(hint()).toBe("Drag the pitch line up or down to bend it there, Shift for whole semitones · drag a dot to move it"
      + " · double-click or Delete removes a dot · N for notes");
    await fireEvent.keyDown(window, { key: "n" });
    expect(hint()).toContain("drag a note to set its pitch");
  });
});

describe("VocalEditor timing and read-only clips", () => {
  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
  });

  const line = () => document.querySelector<HTMLElement>("[data-vocal-playhead]");

  it("runs the playhead of a reversed clip from right to left as playback goes on", async () => {
    const [seconds, setSeconds] = createSignal(1);
    render(() => <VocalEditor audio={'reverse(file("take.wav"))'} onChange={() => {}} playheadSeconds={seconds()}
      invoke={vi.fn(async () => takeView()) as never} requestDelayMs={0} />);
    await waitForBlocks();
    // The take lasts 4 s. One second into the reversed clip plays the file at 3 s.
    expect(line()!.style.left).toBe(`${3 * PPS}px`);
    setSeconds(2);
    expect(line()!.style.left).toBe(`${2 * PPS}px`);
  });

  it("seeks a reversed clip to the time that plays the clicked spot", async () => {
    const onSeekSeconds = vi.fn();
    render(() => <VocalEditor audio={'reverse(file("take.wav"))'} onChange={() => {}} onSeekSeconds={onSeekSeconds}
      invoke={vi.fn(async () => takeView()) as never} requestDelayMs={0} />);
    await waitForBlocks();
    await fireEvent.pointerDown(document.querySelector("[data-vocal-ruler]")!, { button: 0, pointerId: 4, clientX: 1 * PPS });
    expect(onSeekSeconds).toHaveBeenCalledWith(3);
  });

  it("does not guess the timing of a wrapper it does not know", async () => {
    const onSeekSeconds = vi.fn();
    render(() => <VocalEditor audio={'wobble(trim(file("take.wav"), 1, 2))'} onChange={() => {}} onSeekSeconds={onSeekSeconds} playheadSeconds={0.5}
      invoke={vi.fn(async () => takeView()) as never} requestDelayMs={0} />);
    await waitForBlocks();
    const ruler = document.querySelector<HTMLElement>("[data-vocal-ruler]")!;
    expect(ruler.title).toBe("The editor cannot follow the timing of this clip, so a click here does not play from a spot.");
    await fireEvent.pointerDown(ruler, { button: 0, pointerId: 4, clientX: PPS });
    expect(onSeekSeconds).not.toHaveBeenCalled();
    expect(line()).toBeNull();
  });

  it("says why a clip with two files is read-only and never writes it", async () => {
    const { onChange } = renderEditor('mix(file("take.wav"), file("other.wav"))');
    await waitForBlocks();
    expect(document.querySelector("[data-read-only-reason]")!.textContent)
      .toBe("This clip uses more than one file, so the editor cannot tell which take to change.");
    await fireEvent.keyDown(window, { key: "c" });
    expect(onChange).not.toHaveBeenCalled();
  });

  it("keeps the gain of a clip when the tune changes", async () => {
    const { onChange } = renderEditor('gain(file("take.wav"), -3 - 3)');
    await waitForBlocks();
    await fireEvent.input(screen.getByLabelText("Tune slider"), { target: { value: "1" } });
    expect(onChange).toHaveBeenLastCalledWith('gain(vocal(file("take.wav"), tune: 1), -3 - 3)');
  });
});

describe("VocalEditor and the shift the engine allows", () => {
  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
  });

  it("stops a nudged block 24 semitones from where the note was sung", async () => {
    const { onChange } = renderEditor('file("take.wav")');
    await waitForBlocks();
    await dragBlock(blocks()[0]!, 0);
    for (let press = 0; press < 30; press++) await fireEvent.keyDown(window, { key: "ArrowUp" });
    // The note was sung at 60.2, so it can sound at most at 84.2.
    expect(lastEdit(onChange).notes[0]!.pitch).toBe(84.2);
    expect(document.querySelector("[data-drag-label]")!.textContent).toBe("C6 +20 ct");
  });
});

describe("VocalEditor and the reply for an edit", () => {
  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
  });

  /** The engine holds a block written at 93 on a note sung at 57 to 81. */
  const heldView = () => takeView({
    notes: [
      { start: 0.5, end: 1.75, sung: 57, tuned: 81, target: 81, edited: true },
      { start: 2.5, end: 3.75, sung: 64.4, tuned: 64.4, target: 64.4, edited: false },
    ],
  });

  it("draws a block at the reply's target once the reply for the edit has arrived", async () => {
    renderEditor('vocal(file("take.wav"), notes: [{ at: 0.5, length: 1.25, pitch: 93 }])', vi.fn(async () => heldView()));
    await waitForBlocks();
    expect(blocks()[0]!.getAttribute("aria-label")).toMatch(/^A5 at/);
  });

  it("guesses where an edited block sounds only until the reply for that edit arrives", async () => {
    const replies: ReturnType<typeof deferred<VocalView>>[] = [];
    const invoke = vi.fn(() => { const reply = deferred<VocalView>(); replies.push(reply); return reply.promise; });
    renderEditor('file("take.wav")', invoke);
    replies[0]!.resolve(takeView());
    await waitForBlocks();
    await dragBlock(blocks()[0]!, 0);
    await fireEvent.keyDown(window, { key: "ArrowUp" });
    // Before the reply, the block shows where the edit should sound: 61.2.
    expect(blocks()[0]!.getAttribute("aria-label")).toMatch(/^C#4 \+20 ct at/);
    await waitFor(() => expect(replies).toHaveLength(2));
    // The reply plans the note at 61, and the block moves there.
    replies[1]!.resolve(takeView({ notes: [
      { start: 0.5, end: 1.75, sung: 60.2, tuned: 61, target: 61, edited: true },
      { start: 2.5, end: 3.75, sung: 64.4, tuned: 64.4, target: 64.4, edited: false },
    ] }));
    await waitFor(() => expect(blocks()[0]!.getAttribute("aria-label")).toMatch(/^C#4 at/));
  });
});

describe("VocalEditor undo steps", () => {
  let now = 0;
  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
  });

  /** The editor wired to a real undo history, the way the app wires it. The
   *  clock only moves when a test moves it, so a pause is exact. */
  function renderWithHistory(audio: string) {
    now = 10_000;
    vi.spyOn(performance, "now").mockImplementation(() => now);
    const history = createDocumentHistory<string>(audio);
    render(() => (
      <div style={{ position: "relative", width: "1200px", height: "600px" }}>
        <VocalEditor audio={history.session()!} onChange={(next) => history.setSession(next)}
          onBeginEdit={() => history.beginTransaction()}
          onOpenUndoStep={() => history.openStep()} onCloseUndoStep={() => history.closeStep()}
          invoke={vi.fn(async () => takeView()) as never} requestDelayMs={0} />
      </div>
    ));
    /** How many undo steps the history holds. Undoes all of them. */
    const steps = () => {
      let count = 0;
      while (history.canUndo()) { history.undo(); count++; }
      return count;
    };
    return { history, steps };
  }
  const pause = () => { now += 1000; };

  it("makes a block drag with a pause one undo step", async () => {
    const { steps } = renderWithHistory('file("take.wav")');
    await waitForBlocks();
    await fireEvent.pointerDown(blocks()[0]!, { button: 0, pointerId: 1, clientY: 300 });
    await fireEvent.pointerMove(window, { pointerId: 1, clientY: 300 - ROW });
    pause();
    await fireEvent.pointerMove(window, { pointerId: 1, clientY: 300 - 2 * ROW });
    await fireEvent.pointerUp(window, { pointerId: 1, clientY: 300 - 2 * ROW });
    expect(steps()).toBe(1);
  });

  it("makes an edge drag with a pause one undo step", async () => {
    const { steps } = renderWithHistory('file("take.wav")');
    await waitForBlocks();
    const handle = blocks()[0]!.querySelector<HTMLElement>('[data-note-edge="end"]')!;
    await fireEvent.pointerDown(handle, { button: 0, pointerId: 3, clientX: 1.75 * PPS, clientY: 300 });
    await fireEvent.pointerMove(window, { pointerId: 3, clientX: 1.85 * PPS, clientY: 300 });
    pause();
    await fireEvent.pointerMove(window, { pointerId: 3, clientX: 2 * PPS, clientY: 300 });
    await fireEvent.pointerUp(window, { pointerId: 3, clientX: 2 * PPS, clientY: 300 });
    expect(steps()).toBe(1);
  });

  it("makes a curve drag with a pause one undo step", async () => {
    const { steps } = renderWithHistory('file("take.wav")');
    await waitForBlocks();
    await fireEvent.keyDown(window, { key: "c" });
    const grid = document.querySelector<HTMLElement>("[data-vocal-grid]")!;
    await fireEvent.pointerDown(grid, { button: 0, pointerId: 5, clientX: 1.24 * PPS, clientY: 300 });
    await fireEvent.pointerMove(window, { pointerId: 5, clientX: 1.24 * PPS, clientY: 300 - 0.3 * ROW });
    pause();
    await fireEvent.pointerMove(window, { pointerId: 5, clientX: 1.24 * PPS, clientY: 300 - 0.6 * ROW });
    await fireEvent.pointerUp(window, { pointerId: 5, clientX: 1.24 * PPS, clientY: 300 - 0.6 * ROW });
    expect(steps()).toBe(1);
  });

  it("makes a lane point drag with a pause one undo step", async () => {
    const { steps } = renderWithHistory('file("take.wav")');
    await waitForBlocks();
    const lane = document.querySelector<SVGSVGElement>("svg[data-lane='formant']")!;
    await fireEvent.pointerDown(lane, { button: 0, pointerId: 2, clientX: 240, clientY: 40 });
    pause();
    await fireEvent.pointerMove(window, { pointerId: 2, clientX: 300, clientY: 20 });
    await fireEvent.pointerUp(window, { pointerId: 2, clientX: 300, clientY: 20 });
    expect(steps()).toBe(1);
  });

  it("makes a slider drag in the panel with a pause one undo step", async () => {
    const { steps } = renderWithHistory('file("take.wav")');
    await waitForBlocks();
    const tune = screen.getByLabelText("Tune slider");
    await fireEvent.pointerDown(tune, { button: 0, pointerId: 7 });
    await fireEvent.input(tune, { target: { value: "0.3" } });
    pause();
    await fireEvent.input(tune, { target: { value: "0.6" } });
    await fireEvent.pointerUp(window, { button: 0, pointerId: 7 });
    expect(steps()).toBe(1);
  });

  it("makes a drag of the note pitch value with a pause one undo step", async () => {
    const { steps } = renderWithHistory('file("take.wav")');
    await waitForBlocks();
    await fireEvent.keyDown(blocks()[0]!, { key: "Enter" });
    blocks()[0]!.focus();
    const scrub = screen.getByRole("button", { name: "Note pitch" });
    await fireEvent.pointerDown(scrub, { button: 0, pointerId: 8, clientY: 300 });
    await fireEvent.pointerMove(window, { pointerId: 8, clientY: 280 });
    pause();
    await fireEvent.pointerMove(window, { pointerId: 8, clientY: 260 });
    await fireEvent.pointerUp(window, { pointerId: 8, clientY: 260 });
    expect(steps()).toBe(1);
  });

  it("makes each keyboard nudge its own undo step, however quick", async () => {
    const { steps } = renderWithHistory('file("take.wav")');
    await waitForBlocks();
    blocks()[0]!.focus();
    await fireEvent.keyDown(window, { key: "ArrowUp" });
    now += 50;
    await fireEvent.keyDown(window, { key: "ArrowUp" });
    expect(steps()).toBe(2);
  });
});

describe("VocalEditor and Escape", () => {
  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
  });

  it("lets an overlay opened over the editor close first", async () => {
    const { onClose } = renderEditor('file("take.wav")');
    await waitForBlocks();
    const closeOverlay = vi.fn();
    const removeLayer = pushEscapeLayer(closeOverlay);
    await fireEvent.keyDown(document.body, { key: "Escape" });
    removeLayer();
    expect(closeOverlay).toHaveBeenCalledTimes(1);
    expect(onClose).not.toHaveBeenCalled();
    await fireEvent.keyDown(window, { key: "Escape" });
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it("cancels a curve drag and keeps the editor open", async () => {
    const { onChange, onClose } = renderEditor('file("take.wav")');
    await waitForBlocks();
    await fireEvent.keyDown(window, { key: "c" });
    const grid = document.querySelector<HTMLElement>("[data-vocal-grid]")!;
    await fireEvent.pointerDown(grid, { button: 0, pointerId: 5, clientX: 1.24 * PPS, clientY: 300 });
    await fireEvent.pointerMove(window, { pointerId: 5, clientX: 1.24 * PPS, clientY: 300 - 0.4 * ROW });
    await fireEvent.keyDown(window, { key: "Escape" });
    expect(onClose).not.toHaveBeenCalled();
    expect(lastEdit(onChange).bend).toEqual([]);
    expect(document.querySelector("[data-bend-readout]")).toBeNull();
  });

  it("cancels a lane point drag and keeps the editor open", async () => {
    const { onClose } = renderEditor('vocal(file("take.wav"), formant: line { 0: 0, 1: 3, 2: 0 })');
    await waitForBlocks();
    const point = document.querySelector<SVGElement>("[data-lane-point='1']")!;
    await fireEvent.pointerDown(point, { button: 0, pointerId: 2, clientX: 240, clientY: 40 });
    await fireEvent.pointerMove(window, { pointerId: 2, clientX: 300, clientY: 20 });
    await fireEvent.keyDown(window, { key: "Escape" });
    expect(onClose).not.toHaveBeenCalled();
    // The point is back where it was, at one second.
    expect(document.querySelector<SVGElement>("[data-lane-point='1']")!.getAttribute("cx")).toBe(String(PPS));
  });
});

describe("VocalEditor toggles", () => {
  afterEach(() => cleanup());

  it("uses the app's toggle style for the tools and the lanes, with no colours of its own", async () => {
    renderEditor('file("take.wav")');
    await waitForBlocks();
    const toggles = [
      screen.getByRole("button", { name: "Notes" }),
      screen.getByRole("button", { name: "Curve" }),
      ...within(screen.getByRole("group", { name: "Lane" })).getAllByRole("button"),
    ];
    expect(toggles).toHaveLength(7);
    for (const toggle of toggles) {
      expect(toggle.classList.contains("toggle"), toggle.textContent!).toBe(true);
      expect(toggle.hasAttribute("aria-pressed"), toggle.textContent!).toBe(true);
      expect(toggle.className, toggle.textContent!).not.toMatch(/(^|\s)(text|bg)-\(|aria-pressed:|(^|\s)hover:(text|bg)-/);
    }
  });
});

describe("VocalEditor numbers", () => {
  afterEach(() => cleanup());

  it("writes ruler times with a point and a space before the unit", async () => {
    renderEditor('file("take.wav")');
    await waitForBlocks();
    const labels = [...document.querySelectorAll("[data-vocal-ruler] span")].map((label) => label.textContent);
    expect(labels).toContain("0.5 s");
    expect(labels).toContain("1 s");
  });
});

describe("VocalEditor colours and sizes", () => {
  afterEach(() => cleanup());

  it("takes every colour from the app's tokens and writes no text under 10 px", async () => {
    renderEditor('vocal(file("take.wav"), formant: line { 0: 0, 1: 3 }, bend: line { 1.12: 0, 1.24: 0.35, 1.36: 0 }, notes: [{ at: 0.5, length: 1.25, pitch: 62 }])',
      vi.fn(async () => takeView({ notes: [
        { start: 0.5, end: 1.75, sung: 60.2, tuned: 62, target: 62, edited: true },
        { start: 2.5, end: 3.75, sung: 64.4, tuned: 64.4, target: 64.4, edited: false },
      ] })));
    await waitForBlocks();
    await fireEvent.keyDown(window, { key: "c" });
    const editor = screen.getByRole("dialog", { name: "Vocal editor" });
    const html = editor.outerHTML;
    expect(html).not.toMatch(/#[0-9a-fA-F]{3,8}\b/);
    expect(html).not.toMatch(/rgba?\(/);
    expect(html).not.toMatch(/(white|black)\//);
    expect(html).not.toMatch(/text-\[(\d|[0-9]\.\d+)px\]/);
  });
});

describe("VocalEditor icons", () => {
  afterEach(() => cleanup());

  /** The path an icon draws. */
  const iconPath = (name: string) => {
    const host = document.createElement("div");
    const dispose = renderIcon(() => <UiIcon name={name} />, host);
    const d = host.querySelector("path")!.getAttribute("d");
    dispose();
    return d;
  };
  const buttonPath = (label: string) => screen.getByRole("button", { name: label }).querySelector("path")!.getAttribute("d");

  it("gives each header action the icon the rest of the app uses for it", async () => {
    renderEditor('file("take.wav")');
    await waitForBlocks();
    expect(buttonPath("Zoom in")).toBe(iconPath("zoomIn"));
    expect(buttonPath("Zoom out")).toBe(iconPath("zoomOut"));
    expect(buttonPath("Show the whole take")).toBe(iconPath("fit"));
    expect(buttonPath("Close vocal editor")).toBe(iconPath("close"));
    for (const name of ["zoomIn", "zoomOut", "fit", "close", "audio"]) expect(iconPath(name), name).not.toBe(iconPath("more"));
    const mark = screen.getByRole("dialog", { name: "Vocal editor" }).querySelector("header > svg path")!.getAttribute("d");
    expect(mark).toBe(iconPath("audio"));
  });
});

describe("VocalEditor words", () => {
  afterEach(() => cleanup());

  it("never calls a phrase a melody, idea, region, occurrence or placement", async () => {
    renderEditor('vocal(file("take.wav"), formant: line { 0: 0, 1: 3 })');
    await waitForBlocks();
    await fireEvent.keyDown(blocks()[0]!, { key: "Enter" });
    blocks()[0]!.focus();
    const words = /\b(melod(y|ies)|ideas?|regions?|occurrences?|placements?)\b/i;
    const editor = screen.getByRole("dialog", { name: "Vocal editor" });
    const texts = [editor.textContent!, ...[...editor.querySelectorAll("*")].flatMap((element) =>
      ["title", "aria-label"].map((name) => element.getAttribute(name) ?? ""))];
    for (const text of texts) expect(text).not.toMatch(words);
    for (const expr of ['mix(file("a.wav"), file("b.wav"))', "file(take)", "saw(440hz)", 'vocal(trim(file("v.wav"), 1, 2), tune: 1)', 'vocal(file("v.wav"), tune: amount)']) {
      expect(vocalReadOnlyReason(expr)).not.toMatch(words);
    }
  });
});
