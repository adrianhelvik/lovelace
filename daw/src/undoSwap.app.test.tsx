// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from "@solidjs/testing-library";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Session } from "./types";

const tauri = await vi.hoisted(async () => (await import("./testing/fakeTauri")).createFakeTauri());
vi.mock("@tauri-apps/api/core", () => ({ invoke: tauri.invoke, isTauri: () => true }));
vi.mock("@tauri-apps/api/event", () => ({ listen: tauri.listen }));
vi.mock("@tauri-apps/api/window", () => ({ getCurrentWindow: () => tauri.appWindow }));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: vi.fn(() => Promise.resolve(null)), save: vi.fn(() => Promise.resolve(null)), ask: vi.fn(() => Promise.resolve(true)), confirm: vi.fn(() => Promise.resolve(true)), message: vi.fn() }));

import App from "./App";
import { INSTRUMENT_PRESETS } from "./presets";
import { migrateSessionToProject } from "./projectDocument";

Element.prototype.scrollIntoView = vi.fn();
beforeEach(() => tauri.reset());
afterEach(cleanup);

const reese = INSTRUMENT_PRESETS.find((sound) => sound.name === "Reese Bass")!;
const notes = [{ pitch: 36, start_beats: 0, length_beats: 1, velocity: 100 }];

async function openSong() {
  const project = migrateSessionToProject({
    bpm: 120, time_signature: [4, 4], instruments: [], patterns: [],
    tracks: [{ id: 1, name: "Bass 1", instrument: reese.expression, volume: 1, clips: [{ id: 1, start_bars: 0, length_bars: 4, notes }] }],
  } as unknown as Session);
  tauri.respond("recents_get", ["/projects/try.lvld"]);
  tauri.respond("open_project", project);
  render(() => <App />);
  await waitFor(() => expect(tauri.calls("open_project")).toHaveLength(1));
  await waitFor(() => expect(tauri.listening("transport://state")).toBe(1), { timeout: 10000 });
  fireEvent.click(await screen.findByRole("button", { name: "Show arrangement" }));
  // The mixer stays open between tests, so open it only when it is closed.
  const toggle = await screen.findByRole("button", { name: "Mixer" });
  if (toggle.getAttribute("aria-pressed") !== "true") fireEvent.click(toggle);
  await screen.findByRole("dialog", { name: "Mixer" });
}

const swaps = () => tauri.calls("transport_swap");
/** Whether track 1 is muted in the song sent with the swap at `index`. */
const mutedIn = (index: number) => !!(swaps()[index]?.[1] as { session: Session }).session.tracks.find((t) => t.id === 1)?.muted;
const muteButton = () => screen.getByRole("button", { name: /^Mute Bass 1/ });
const undo = () => fireEvent.keyDown(window, { key: "z", metaKey: true });
const redo = () => fireEvent.keyDown(window, { key: "z", metaKey: true, shiftKey: true });
const press = (button: HTMLElement) => { fireEvent.pointerDown(button); fireEvent.pointerUp(button); fireEvent.click(button); };
async function play() {
  fireEvent.keyDown(window, { key: " ", code: "Space" });
  await waitFor(() => expect(tauri.calls("transport_play")).toHaveLength(1));
}
/** Past the swap debounce, so the next edit is the first of a new burst. */
const settle = () => new Promise((resolve) => setTimeout(resolve, 300));

it("sends the undone song to the playing transport, for an edit made before Play", async () => {
  await openSong();
  press(muteButton());
  await play();
  await settle();
  const before = swaps().length;
  undo();
  await waitFor(() => expect(swaps().length).toBe(before + 1));
  expect(mutedIn(before)).toBe(false);
  redo();
  await waitFor(() => expect(swaps().length).toBe(before + 2));
  expect(mutedIn(before + 1)).toBe(true);
}, 30000);

it("sends the undone song to the playing transport, for an edit made during playback", async () => {
  await openSong();
  await play();
  await settle();
  press(muteButton());
  await waitFor(() => expect(swaps()).toHaveLength(1));
  expect(mutedIn(0)).toBe(true);
  await settle();
  undo();
  await waitFor(() => expect(swaps()).toHaveLength(2));
  expect(mutedIn(1)).toBe(false);
}, 30000);

it("ends on the song of the last undo when several steps are undone quickly", async () => {
  await openSong();
  await play();
  await settle();
  press(muteButton());
  await settle();
  press(muteButton());
  await settle();
  const before = swaps().length;
  undo();
  undo();
  await waitFor(() => expect(swaps().length).toBeGreaterThan(before));
  await settle();
  expect(mutedIn(swaps().length - 1)).toBe(false);
}, 30000);
