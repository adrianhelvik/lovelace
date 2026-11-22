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
import { dismissToast, toastList } from "./toasts";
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
afterEach(() => { cleanup(); for (const toast of toastList()) dismissToast(toast.id); });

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

async function muteKeysInMixer() {
  await fireEvent.click(screen.getByRole("button", { name: "Mixer" }));
  const mixer = await screen.findByRole("dialog", { name: "Mixer" });
  await fireEvent.click(within(mixer).getByRole("button", { name: "Mute Keys" }));
  await waitFor(() => expect(within(mixer).getByRole("button", { name: "Mute Keys" }).getAttribute("aria-pressed")).toBe("true"));
}

it("keeps the mixer open when Cmd+Z undoes a change made in it, and says what was undone", async () => {
  await startWithSong();
  await muteKeysInMixer();
  await fireEvent.keyDown(window, { key: "z", metaKey: true });
  await waitFor(() => expect(screen.getByRole("status").textContent).toContain("Undid: Keys mute"));
  const mixer = screen.getByRole("dialog", { name: "Mixer" });
  expect(within(mixer).getByRole("button", { name: "Mute Keys" }).getAttribute("aria-pressed")).toBe("false");
}, 30000);

it("offers undo and redo buttons in the top bar that say what they did", async () => {
  await startWithSong();
  await muteKeysInMixer();
  await fireEvent.click(screen.getByRole("button", { name: "Undo" }));
  await waitFor(() => expect(screen.getByRole("status").textContent).toContain("Undid: Keys mute"));
  await fireEvent.click(screen.getByRole("button", { name: "Redo" }));
  await waitFor(() => expect(screen.getByRole("status").textContent).toContain("Redid: Keys mute"));
  expect(screen.getByRole("dialog", { name: "Mixer" })).toBeTruthy();
}, 30000);
