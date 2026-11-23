// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from "@solidjs/testing-library";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Session } from "./types";

const tauri = await vi.hoisted(async () => (await import("./testing/fakeTauri")).createFakeTauri());
vi.mock("@tauri-apps/api/core", () => ({ invoke: tauri.invoke, isTauri: () => true }));
vi.mock("@tauri-apps/api/event", () => ({ listen: tauri.listen }));
vi.mock("@tauri-apps/api/window", () => ({ getCurrentWindow: () => tauri.appWindow }));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: vi.fn(async () => null), save: vi.fn(async () => null), ask: vi.fn(async () => true), confirm: vi.fn(async () => true), message: vi.fn() }));

import App from "./App";
import { migrateSessionToProject } from "./projectDocument";

Element.prototype.scrollIntoView = vi.fn();
Element.prototype.setPointerCapture = vi.fn();
Element.prototype.releasePointerCapture = vi.fn();
beforeEach(() => tauri.reset());
afterEach(cleanup);

/** A song with one bass track that plays two phrases, one after the other. */
async function startInArrangement() {
  const notes = [
    { pitch: 60, start_beats: 0, length_beats: 1, velocity: 100 },
    { pitch: 62, start_beats: 1, length_beats: 1, velocity: 100 },
    { pitch: 64, start_beats: 2, length_beats: 1, velocity: 100 },
  ];
  const project = migrateSessionToProject({
    bpm: 120, time_signature: [4, 4],
    instruments: [{ id: 1, name: "Bass", expression: "saw(@pitch)", kind: "melodic" }],
    patterns: [
      { id: 1, name: "Verse", notes, length_beats: 4, instrument_id: 1 },
      { id: 2, name: "Chorus", notes, length_beats: 4, instrument_id: 1 },
    ],
    tracks: [{ id: 1, name: "Bass 1", instrument: "saw(@pitch)", clips: [
      { id: 1, start_bars: 0, length_bars: 1, notes, pattern_id: 1 },
      { id: 2, start_bars: 2, length_bars: 1, notes, pattern_id: 2 },
    ] }],
  } as unknown as Session);
  tauri.respond("recents_get", ["/projects/two.lvld"]);
  tauri.respond("open_project", project);
  render(() => <App />);
  await waitFor(() => expect(tauri.calls("open_project")).toHaveLength(1));
  await waitFor(() => expect(tauri.listening("transport://state")).toBe(1), { timeout: 10000 });
  await fireEvent.click(await screen.findByLabelText(/^Open advanced editor for /));
  await waitFor(() => expect(arrangementClip(1)).not.toBeNull());
}

const arrangementClip = (id: number) => document.querySelector<HTMLElement>(`[data-clip-id="${id}"]:not([data-song-placement])`);
const isSelected = (id: number) => arrangementClip(id)?.hasAttribute("data-selected") ?? false;
/** Whether the app let the browser have the key: false means the app took it. */
const pressTab = (shiftKey = false) => fireEvent.keyDown(window, { key: "Tab", shiftKey });

async function selectClip(id: number) {
  const clip = arrangementClip(id)!;
  clip.dispatchEvent(new MouseEvent("pointerdown", { bubbles: true, button: 0 }));
  window.dispatchEvent(new MouseEvent("pointerup", { bubbles: true, button: 0 }));
  await fireEvent.click(clip);
  await waitFor(() => expect(isSelected(id)).toBe(true));
}

it("leaves Tab and Shift-Tab to move focus while a phrase is selected in the arrangement", async () => {
  await startInArrangement();
  await selectClip(1);
  expect(await pressTab()).toBe(true);
  expect(await pressTab(true)).toBe(true);
  expect(isSelected(1)).toBe(true);
}, 30000);

it("steps to the next and previous phrase on the track with Command-arrow keys", async () => {
  await startInArrangement();
  await selectClip(1);
  await fireEvent.keyDown(window, { key: "ArrowRight", metaKey: true });
  await waitFor(() => expect(isSelected(2)).toBe(true));
  expect(isSelected(1)).toBe(false);
  await fireEvent.keyDown(window, { key: "ArrowLeft", metaKey: true });
  await waitFor(() => expect(isSelected(1)).toBe(true));
}, 30000);

it("leaves Tab to move focus in the piano roll, and steps phrases and notes with other keys", async () => {
  await startInArrangement();
  await fireEvent.dblClick(arrangementClip(1)!);
  await waitFor(() => expect(document.querySelector('[aria-label="Piano roll"]')).not.toBeNull());
  expect(await pressTab()).toBe(true);
  expect(await pressTab(true)).toBe(true);

  await fireEvent.keyDown(window, { key: "ArrowRight", altKey: true });
  await waitFor(() => expect(screen.getByText(/^1 note selected/)).toBeTruthy());
  await fireEvent.keyDown(window, { key: "ArrowRight", metaKey: true });
  await waitFor(() => expect(isSelected(2)).toBe(true));
}, 30000);
