// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from "@solidjs/testing-library";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Session } from "./types";

// The app runs against the shared fake backend. See `testing/fakeTauri.ts`.
const tauri = await vi.hoisted(async () => (await import("./testing/fakeTauri")).createFakeTauri());
vi.mock("@tauri-apps/api/core", () => ({ invoke: tauri.invoke, isTauri: () => true }));
vi.mock("@tauri-apps/api/event", () => ({ listen: tauri.listen }));
vi.mock("@tauri-apps/api/window", () => ({ getCurrentWindow: () => tauri.appWindow }));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: vi.fn(() => Promise.resolve(null)), save: vi.fn(() => Promise.resolve(null)), ask: vi.fn(() => Promise.resolve(true)), confirm: vi.fn(() => Promise.resolve(true)), message: vi.fn() }));

import App from "./App";
import { dismissToast, toastList } from "./toasts";

/** Start the app on a new project and wait until it listens for file drops. */
async function startApp() {
  render(() => <App />);
  await waitFor(() => expect(tauri.listening("tauri://drag-drop")).toBe(1), { timeout: 10000 });
  await screen.findByText("Start with a sound");
}

/** Drop `path` from the OS with the pointer over `element`. */
async function dropFile(path: string, element: Element) {
  document.elementFromPoint = () => element;
  await tauri.emit("tauri://drag-drop", { paths: [path], position: { x: 0, y: 0 } });
}

const dropOnCanvas = () => dropFile("/takes/voice.wav", screen.getByLabelText("Open phrase workspace"));
const pianoRoll = () => document.querySelector('[aria-label="Piano roll"]');
const vocalEditor = () => screen.queryByRole("dialog", { name: "Vocal editor" });
const canvasCard = () => screen.findByLabelText("voice, phrase card");
const playTarget = () => document.querySelector('[aria-label^="Playback target:"]')!.getAttribute("aria-label");
/** The sessions the backend was asked to prepare for phrase playback. */
const preparedSessions = () => tauri.calls("preview_prepare")
  .map(([, args]) => args as { session: Session; trackId: number; startBeat: number });
const lastPrepared = () => preparedSessions()[preparedSessions().length - 1];

async function openVocalEditor(open: (card: HTMLElement) => unknown) {
  await startApp();
  await dropOnCanvas();
  await open(await canvasCard());
  await waitFor(() => expect(vocalEditor() ?? pianoRoll()).not.toBeNull());
}

let now = 0;
beforeEach(() => {
  window.matchMedia = ((query: string) => ({ matches: true, media: query, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {}, onchange: null, dispatchEvent: () => false }));
  now = 10_000;
  vi.spyOn(performance, "now").mockImplementation(() => now);
  tauri.reset();
  // The app keeps its open panels here; an editor left open by one test would still be open for the next.
  window.localStorage.clear();
  for (const toast of toastList()) dismissToast(toast.id);
});
afterEach(() => {
  cleanup();
  for (const toast of toastList()) dismissToast(toast.id);
  vi.restoreAllMocks();
});

describe("an audio file dropped from the OS", () => {
  it("opens the vocal editor from its canvas card by a double-click", async () => {
    await openVocalEditor((card) => fireEvent.dblClick(card));
    expect(pianoRoll()).toBeNull();
    expect(vocalEditor()).not.toBeNull();
  }, 30000);

  it("opens the vocal editor from its canvas card by Enter", async () => {
    await openVocalEditor((card) => fireEvent.keyDown(card, { key: "Enter" }));
    expect(pianoRoll()).toBeNull();
  }, 30000);

  it("opens the vocal editor from its placement in the empty song card", async () => {
    await startApp();
    await dropFile("/takes/voice.wav", document.querySelector("[data-song-drop]")!);
    const placement = await waitFor(() => {
      const found = document.querySelector<HTMLElement>("[data-song-placement]");
      expect(found).not.toBeNull();
      return found!;
    });
    fireEvent.dblClick(placement);
    await waitFor(() => expect(vocalEditor() ?? pianoRoll()).not.toBeNull());
    expect(pianoRoll()).toBeNull();
  }, 30000);

  it("opens the vocal editor from a double-click on its clip in the song's arrangement", async () => {
    await startApp();
    await dropFile("/takes/voice.wav", document.querySelector("[data-song-drop]")!);
    await waitFor(() => expect(document.querySelector("[data-song-placement]")).not.toBeNull());
    fireEvent.click(screen.getByLabelText("Open advanced editor for Song 1"));
    const clip = await waitFor(() => {
      const found = document.querySelector<HTMLElement>("[data-clip-id]:not([data-song-placement])");
      expect(found).not.toBeNull();
      return found!;
    });
    fireEvent.dblClick(clip);
    await waitFor(() => expect(vocalEditor() ?? pianoRoll()).not.toBeNull());
    expect(pianoRoll()).toBeNull();
  }, 30000);

  it("keeps the rest of the opening double-click out of the editor it opened", async () => {
    await openVocalEditor((card) => fireEvent.dblClick(card));
    const block = await waitFor(() => {
      const found = document.querySelector<HTMLElement>("[data-vocal-note]");
      expect(found).not.toBeNull();
      return found!;
    });
    // The second click of the double-click arrives at once and is kept out.
    fireEvent.pointerDown(block, { button: 0, pointerId: 1 });
    fireEvent.pointerUp(window, { button: 0, pointerId: 1 });
    expect(block.getAttribute("aria-pressed")).toBe("false");
    // A click after the double-click has passed reaches the editor.
    now += 600;
    fireEvent.pointerDown(block, { button: 0, pointerId: 1 });
    fireEvent.pointerUp(window, { button: 0, pointerId: 1 });
    expect(block.getAttribute("aria-pressed")).toBe("true");
  }, 30000);

  it("lets a deliberate press away from the opening double-click into the editor at once", async () => {
    await openVocalEditor((card) => fireEvent.dblClick(card, { clientX: 10, clientY: 10 }));
    const block = await waitFor(() => {
      const found = document.querySelector<HTMLElement>("[data-vocal-note]");
      expect(found).not.toBeNull();
      return found!;
    });
    // Within the double-click's time, but well away from where it landed.
    fireEvent.pointerDown(block, { button: 0, pointerId: 1, clientX: 200, clientY: 120 });
    fireEvent.pointerUp(window, { button: 0, pointerId: 1, clientX: 200, clientY: 120 });
    expect(block.getAttribute("aria-pressed")).toBe("true");
  }, 30000);

  it("shows a waveform and the file name on its canvas card", async () => {
    await startApp();
    await dropOnCanvas();
    const card = await canvasCard();
    await waitFor(() => expect(card.querySelector("[data-audio-waveform]")).not.toBeNull());
    expect(card.querySelector("[data-audio-file]")!.textContent).toBe("voice.wav");
    expect(card.querySelector('[aria-label^="Choose sound"]')).toBeNull();
  }, 30000);
});

describe("playing a dropped audio file", () => {
  it("makes a file dropped on the canvas the play target, and Play plays its audio", async () => {
    await startApp();
    await dropOnCanvas();
    await waitFor(() => expect(playTarget()).toBe("Playback target: voice"));
    fireEvent.click(screen.getByRole("button", { name: "Play" }));
    await waitFor(() => expect(preparedSessions()).toHaveLength(1));
    const { session, trackId } = preparedSessions()[0]!;
    const track = session.tracks.find((item) => item.id === trackId)!;
    expect(track.clips).toHaveLength(1);
    expect(track.clips[0]!.audio).toBe('file("/takes/voice.wav")');
    expect(tauri.calls("transport_play")).toHaveLength(0);
  }, 30000);

  it("says in a sentence that an empty song has nothing to play", async () => {
    await startApp();
    expect(playTarget()).toBe("Playback target: Song 1");
    fireEvent.click(screen.getByRole("button", { name: "Play" }));
    expect(await screen.findByText('"Song 1" has nothing to play yet. Drop an audio file or a phrase on it, then press Play.')).toBeTruthy();
    expect(tauri.calls("transport_play")).toHaveLength(0);
  }, 30000);

  it("plays the phrase open in the editor, from the spot clicked on its ruler", async () => {
    await openVocalEditor((card) => fireEvent.keyDown(card, { key: "Enter" }));
    const ruler = await waitFor(() => {
      const found = document.querySelector<HTMLElement>("[data-vocal-ruler]");
      expect(found).not.toBeNull();
      return found!;
    });
    expect(ruler.className).toContain("cursor-pointer");
    expect(ruler.title).toBe("Click to play from here. Drag to choose the spot first.");
    // The editor shows the 2 s take at 240 px per second. 360 px is 1.5 s,
    // which is beat 3 at 120 BPM.
    now += 600;
    fireEvent.pointerDown(ruler, { button: 0, pointerId: 2, clientX: 360 });
    fireEvent.pointerUp(window, { button: 0, pointerId: 2, clientX: 360 });
    await waitFor(() => expect(lastPrepared()?.startBeat).toBe(3));
    // Space after a stop starts from the same spot.
    fireEvent.keyDown(window, { key: " ", code: "Space" });
    fireEvent.keyDown(window, { key: " ", code: "Space" });
    await waitFor(() => expect(preparedSessions().length).toBeGreaterThanOrEqual(2));
    expect(lastPrepared()?.startBeat).toBe(3);
  }, 30000);
});

describe("the message for a song with nothing to play", () => {
  const emptySong = '"Song 1" has nothing to play yet. Drop an audio file or a phrase on it, then press Play.';
  const shownTimes = () => document.body.textContent!.split(emptySong).length - 1;

  it("shows once when Play is pressed again while it is on screen", async () => {
    await startApp();
    fireEvent.click(screen.getByRole("button", { name: "Play" }));
    await waitFor(() => expect(toastList().find((toast) => toast.message === emptySong)?.count).toBe(1));
    fireEvent.click(screen.getByRole("button", { name: "Play" }));
    await waitFor(() => expect(toastList().find((toast) => toast.message === emptySong)?.count).toBe(2));
    expect(shownTimes()).toBe(1);
  }, 30000);

  it("never shows while an idea is the target, and an edit while it plays re-renders the idea", async () => {
    await openVocalEditor((card) => fireEvent.keyDown(card, { key: "Enter" }));
    now += 1000;
    expect(playTarget()).toBe("Playback target: voice");
    fireEvent.keyDown(window, { key: " ", code: "Space" });
    await waitFor(() => expect(preparedSessions()).toHaveLength(1));
    fireEvent.input(screen.getByLabelText("Tune slider"), { target: { value: "0.5" } });
    await waitFor(() => expect(preparedSessions().length).toBeGreaterThanOrEqual(2), { timeout: 3000 });
    const { session, trackId } = lastPrepared()!;
    expect(session.tracks.find((track) => track.id === trackId)!.clips[0]!.audio).toBe('vocal(file("/takes/voice.wav"), tune: 0.5)');
    expect(shownTimes(), "after the edit").toBe(0);
    const ruler = document.querySelector<HTMLElement>("[data-vocal-ruler]")!;
    fireEvent.pointerDown(ruler, { button: 0, pointerId: 2, clientX: 120 });
    fireEvent.pointerUp(window, { button: 0, pointerId: 2, clientX: 120 });
    expect(shownTimes(), "after the ruler").toBe(0);
    const before = preparedSessions().length;
    fireEvent.keyDown(window, { key: " ", code: "Space", shiftKey: true });
    // Shift+Space started the idea from its start. An idea's start never
    // reaches the song, so the song's sentence and the song's Play cannot follow.
    await waitFor(() => expect(preparedSessions().length).toBeGreaterThan(before));
    expect(lastPrepared()?.startBeat).toBe(0);
    expect(shownTimes()).toBe(0);
    expect(playTarget()).toBe("Playback target: voice");
    expect(tauri.calls("transport_play")).toHaveLength(0);
  }, 30000);
});
