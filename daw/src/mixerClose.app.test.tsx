// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor, within } from "@solidjs/testing-library";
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
/** A fresh browser storage that lives across a reload within one test. */
function freshStorage() {
  const items = new Map<string, string>();
  Object.defineProperty(window, "localStorage", { configurable: true, value: {
    getItem: (key: string) => items.get(key) ?? null,
    setItem: (key: string, value: string) => { items.set(key, value); },
    removeItem: (key: string) => { items.delete(key); },
    clear: () => items.clear(),
  } });
}
beforeEach(() => { tauri.reset(); freshStorage(); });
afterEach(cleanup);

async function startWithSong() {
  const project = migrateSessionToProject({
    bpm: 120, time_signature: [4, 4], instruments: [], patterns: [],
    tracks: [{ id: 1, name: "Keys", instrument: "saw(@pitch)", volume: 1,
      clips: [{ id: 1, start_bars: 0, length_bars: 4, notes: [{ pitch: 60, start_beats: 0, length_beats: 1, velocity: 100 }] }] }],
  } as unknown as Session);
  tauri.respond("recents_get", ["/projects/keys.lvld"]);
  tauri.respond("open_project", project);
  render(() => <App />);
  await waitFor(() => expect(tauri.calls("open_project")).toHaveLength(1));
  await waitFor(() => expect(tauri.listening("transport://state")).toBe(1), { timeout: 10000 });
}

const songShown = () => screen.queryByRole("button", { name: "Back to canvas" }) != null;

it("returns to the arrangement when the mixer opened over it is closed", async () => {
  await startWithSong();
  await fireEvent.click(await screen.findByRole("button", { name: "Show arrangement" }));
  await waitFor(() => expect(songShown()).toBe(true));
  await fireEvent.click(screen.getByRole("button", { name: "Mixer" }));
  const mixer = await screen.findByRole("dialog", { name: "Mixer" });
  await fireEvent.click(within(mixer).getByRole("button", { name: "Close" }));
  expect(screen.queryByRole("dialog", { name: "Mixer" })).toBeNull();
  expect(songShown()).toBe(true);
}, 30000);

it("returns to the arrangement when the page reloads with the mixer open over it", async () => {
  await startWithSong();
  await fireEvent.click(await screen.findByRole("button", { name: "Show arrangement" }));
  await waitFor(() => expect(songShown()).toBe(true));
  await fireEvent.click(screen.getByRole("button", { name: "Mixer" }));
  await screen.findByRole("dialog", { name: "Mixer" });
  cleanup();
  tauri.reset();
  await startWithSong();
  const mixer = await screen.findByRole("dialog", { name: "Mixer" });
  await fireEvent.click(within(mixer).getByRole("button", { name: "Close" }));
  await waitFor(() => expect(songShown()).toBe(true));
}, 30000);

it("returns to the phrase canvas when the mixer opened over it is closed", async () => {
  await startWithSong();
  await screen.findByRole("button", { name: "Show arrangement" });
  await fireEvent.click(screen.getByRole("button", { name: "Mixer" }));
  const mixer = await screen.findByRole("dialog", { name: "Mixer" });
  await fireEvent.click(within(mixer).getByRole("button", { name: "Close" }));
  expect(songShown()).toBe(false);
  expect(screen.getByRole("button", { name: "Show arrangement" })).toBeTruthy();
}, 30000);

it("gives the mixer the whole height while the note editor is open, and brings the editor back after", async () => {
  await startWithSong();
  await fireEvent.click(await screen.findByRole("button", { name: "Show arrangement" }));
  const clip = await waitFor(() => {
    const found = document.querySelector<HTMLElement>("[data-clip-id]:not([data-song-placement])");
    expect(found).not.toBeNull();
    return found!;
  });
  await fireEvent.dblClick(clip);
  const editor = () => document.querySelector<HTMLElement>('[aria-label="Clip editor"], [aria-label="Phrase detail"]');
  await waitFor(() => expect(editor()).not.toBeNull());
  await fireEvent.click(screen.getByRole("button", { name: "Mixer" }));
  await screen.findByRole("dialog", { name: "Mixer" });
  expect(editor()!.hidden || editor()!.classList.contains("hidden")).toBe(true);
  await fireEvent.click(within(screen.getByRole("dialog", { name: "Mixer" })).getByRole("button", { name: "Close" }));
  await waitFor(() => expect(screen.queryByRole("dialog", { name: "Mixer" })).toBeNull());
  expect(editor()!.classList.contains("hidden")).toBe(false);
}, 30000);
