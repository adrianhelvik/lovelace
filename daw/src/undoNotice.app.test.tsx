// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor, within } from "@solidjs/testing-library";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Session } from "./types";

const tauri = await vi.hoisted(async () => (await import("./testing/fakeTauri")).createFakeTauri());
vi.mock("@tauri-apps/api/core", () => ({ invoke: tauri.invoke, isTauri: () => true }));
vi.mock("@tauri-apps/api/event", () => ({ listen: tauri.listen }));
vi.mock("@tauri-apps/api/window", () => ({ getCurrentWindow: () => tauri.appWindow }));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: vi.fn(() => Promise.resolve(null)), save: vi.fn(() => Promise.resolve(null)), ask: vi.fn(() => Promise.resolve(true)), confirm: vi.fn(() => Promise.resolve(true)), message: vi.fn() }));

import App from "./App";
import { dismissToast, toastList } from "./toasts";
import { migrateSessionToProject } from "./projectDocument";

Element.prototype.scrollIntoView = vi.fn();
Element.prototype.setPointerCapture = vi.fn();
Element.prototype.releasePointerCapture = vi.fn();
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
  fireEvent.click(screen.getByRole("button", { name: "Mixer" }));
  const mixer = await screen.findByRole("dialog", { name: "Mixer" });
  fireEvent.click(within(mixer).getByRole("button", { name: "Mute Keys" }));
  await waitFor(() => expect(within(mixer).getByRole("button", { name: "Mute Keys" }).getAttribute("aria-pressed")).toBe("true"));
}

it("keeps the mixer open when Cmd+Z undoes a change made in it, and says what was undone", async () => {
  await startWithSong();
  await muteKeysInMixer();
  fireEvent.keyDown(window, { key: "z", metaKey: true });
  await waitFor(() => expect(screen.getByRole("status").textContent).toContain("Undid: Keys mute"));
  const mixer = screen.getByRole("dialog", { name: "Mixer" });
  expect(within(mixer).getByRole("button", { name: "Mute Keys" }).getAttribute("aria-pressed")).toBe("false");
}, 30000);

it("offers undo and redo buttons in the top bar that say what they did", async () => {
  await startWithSong();
  await muteKeysInMixer();
  fireEvent.click(screen.getByRole("button", { name: "Undo" }));
  await waitFor(() => expect(screen.getByRole("status").textContent).toContain("Undid: Keys mute"));
  fireEvent.click(screen.getByRole("button", { name: "Redo" }));
  await waitFor(() => expect(screen.getByRole("status").textContent).toContain("Redid: Keys mute"));
  expect(screen.getByRole("dialog", { name: "Mixer" })).toBeTruthy();
}, 30000);

async function startWithTwoTracks() {
  const notes = [{ pitch: 60, start_beats: 0, length_beats: 1, velocity: 100 }];
  const project = migrateSessionToProject({
    bpm: 120, time_signature: [4, 4], instruments: [], patterns: [],
    tracks: [
      { id: 1, name: "Keys", instrument: "saw(@pitch)", volume: 1, clips: [{ id: 1, start_bars: 0, length_bars: 4, notes }] },
      { id: 2, name: "Bass", instrument: "sine(@pitch)", volume: 1, clips: [{ id: 2, start_bars: 0, length_bars: 4, notes }] },
    ],
  } as unknown as Session);
  tauri.respond("recents_get", ["/projects/two.lvld"]);
  tauri.respond("open_project", project);
  render(() => <App />);
  await waitFor(() => expect(tauri.calls("open_project")).toHaveLength(1));
  await waitFor(() => expect(tauri.listening("transport://state")).toBe(1), { timeout: 10000 });
  fireEvent.click(await screen.findByRole("button", { name: "Show arrangement" }));
}

it("says what the person did when it undoes grouping, and skips a collapse", async () => {
  await startWithTwoTracks();
  fireEvent.click(await screen.findByRole("button", { name: "Select track Keys" }));
  fireEvent.click(screen.getByRole("button", { name: "Select track Bass" }), { shiftKey: true });
  fireEvent.keyDown(window, { key: "g", metaKey: true });
  const collapse = await screen.findByRole("button", { name: /^Hide tracks in / });
  fireEvent.click(collapse);
  await waitFor(() => expect(screen.getByRole("button", { name: /^Show tracks in / })).toBeTruthy());
  fireEvent.click(screen.getByRole("button", { name: "Undo" }));
  await waitFor(() => expect(screen.getAllByRole("status").map((s) => s.textContent).join(" ")).toContain("Undid: Group 2 tracks"));
  expect(screen.queryByRole("button", { name: /tracks in / })).toBeNull();
}, 30000);

it("keeps the selected track in the right panel after an undo", async () => {
  await startWithTwoTracks();
  fireEvent.click(await screen.findByRole("button", { name: "Select track Keys" }));
  fireEvent.click(screen.getByRole("button", { name: /^Open effects for Keys/ }));
  expect(screen.getByRole("region", { name: "Track panel · Keys" })).toBeTruthy();
  fireEvent.keyDown(window, { key: "g", metaKey: true });
  await waitFor(() => expect(screen.queryByRole("button", { name: /^Hide tracks in / })).not.toBeNull());
  fireEvent.click(screen.getByRole("button", { name: /^Open effects for Keys/ }));
  fireEvent.click(screen.getByRole("button", { name: "Undo" }));
  await waitFor(() => expect(screen.queryByRole("button", { name: /^Hide tracks in / })).toBeNull());
  expect(screen.getByRole("region", { name: "Track panel · Keys" })).toBeTruthy();
}, 30000);

it("shows the selected phrase's track when an undo takes away the group the panel shows", async () => {
  await startWithTwoTracks();
  fireEvent.click(await screen.findByRole("button", { name: /^Open effects for Keys/ }));
  fireEvent.click(screen.getByRole("button", { name: "Select track Keys" }));
  fireEvent.click(screen.getByRole("button", { name: "Select track Bass" }), { shiftKey: true });
  fireEvent.keyDown(window, { key: "g", metaKey: true });
  const groupHeader = (await screen.findByRole("button", { name: /^Hide tracks in / })).parentElement!;
  fireEvent.click(groupHeader);
  await waitFor(() => expect(screen.queryByRole("region", { name: /^Track panel · Group/ })).not.toBeNull());
  const clip = document.querySelector<HTMLElement>('[data-clip-id="2"]:not([data-song-placement])')!;
  clip.dispatchEvent(new MouseEvent("pointerdown", { bubbles: true, button: 0 }));
  window.dispatchEvent(new MouseEvent("pointerup", { bubbles: true, button: 0 }));
  fireEvent.click(clip);
  fireEvent.click(screen.getByRole("button", { name: "Undo" }));
  await waitFor(() => expect(screen.queryByRole("button", { name: /^Hide tracks in / })).toBeNull());
  await waitFor(() => expect(screen.queryByRole("region", { name: "Track panel · Bass" })).not.toBeNull());
}, 30000);

it("undoes with Cmd+Z while a track header's volume slider has the focus", async () => {
  await startWithSong();
  fireEvent.click(await screen.findByRole("button", { name: "Show arrangement" }));
  const slider = await screen.findByRole<HTMLInputElement>("slider", { name: "Keys volume" });
  slider.focus();
  for (let i = 1; i <= 5; i++) {
    fireEvent.keyDown(slider, { key: "ArrowUp" });
    fireEvent.input(slider, { target: { value: String(1 + i * 0.01) } });
  }
  fireEvent.keyDown(slider, { key: "z", metaKey: true });
  await waitFor(() => expect(screen.getByRole<HTMLInputElement>("slider", { name: "Keys volume" }).value).toBe("1"));
  fireEvent.keyDown(slider, { key: "z", metaKey: true, shiftKey: true });
  await waitFor(() => expect(Number(screen.getByRole<HTMLInputElement>("slider", { name: "Keys volume" }).value)).toBeCloseTo(1.05));
}, 30000);

it("says Nothing to undo when nothing is left, and offers Undo after a track is deleted", async () => {
  await startWithSong();
  fireEvent.click(await screen.findByRole("button", { name: "Show arrangement" }));
  fireEvent.keyDown(window, { key: "z", metaKey: true });
  await waitFor(() => expect(toastList().map((t) => t.message).join(" | ")).toContain("Nothing to undo"));
  fireEvent.click(screen.getByRole("button", { name: "Select track Keys" }));
  fireEvent.keyDown(window, { key: "Delete" });
  await waitFor(() => expect(screen.queryByRole("button", { name: "Select track Keys" })).toBeNull());
  const notice = toastList().find((t) => t.message === "Deleted track Keys.");
  expect(notice?.action?.label).toBe("Undo");
  notice!.action!.run();
  await waitFor(() => expect(screen.getByRole("button", { name: "Select track Keys" })).toBeTruthy());
}, 30000);
