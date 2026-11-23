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
import { closeContextMenu, contextMenu, findMenuItem } from "./contextMenu";
import { migrateSessionToProject } from "./projectDocument";

Element.prototype.scrollIntoView = vi.fn();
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
afterEach(() => { closeContextMenu(); cleanup(); });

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
  await fireEvent.click(await screen.findByRole("button", { name: "Show arrangement" }));
}

it("keeps the clip menu short and puts the rest in submenus", async () => {
  await startWithSong();
  const clip = (await screen.findAllByRole("group", { name: /clip$/ }))[0]!;
  await fireEvent.contextMenu(clip, { clientX: 300, clientY: 200 });
  const items = contextMenu()?.items ?? [];
  const rows = items.filter((entry) => entry.type === "item" || entry.type === "submenu" || entry.type === "buttons");
  expect(rows.length).toBeLessThanOrEqual(22);
  expect(findMenuItem(items, "Duplicate")).toBeDefined();
  expect(findMenuItem(items, "Delete clip")).toBeDefined();
  expect(findMenuItem(items, "Humanize notes")).toBeDefined();
}, 30000);

it("leaves a text field on Escape and keeps the Mixer open, then closes only the Mixer", async () => {
  await startWithSong();
  await waitFor(() => expect(screen.queryByRole("button", { name: "Back to canvas" })).not.toBeNull());
  await fireEvent.click(screen.getByRole("button", { name: "Mixer" }));
  const mixer = await screen.findByRole("dialog", { name: "Mixer" });
  const field = document.createElement("input");
  field.setAttribute("aria-label", "Send level");
  mixer.append(field);
  field.focus();
  await fireEvent.keyDown(field, { key: "Escape" });
  expect(document.activeElement).not.toBe(field);
  expect(screen.queryByRole("dialog", { name: "Mixer" })).not.toBeNull();
  await fireEvent.keyDown(document.body, { key: "Escape" });
  expect(screen.queryByRole("dialog", { name: "Mixer" })).toBeNull();
  expect(screen.queryByRole("button", { name: "Back to canvas" })).not.toBeNull();
}, 30000);

it("gives a phrase made from a library sound its own track and its own copy of the sound", async () => {
  const project = migrateSessionToProject({
    bpm: 120, time_signature: [4, 4],
    instruments: [{ id: 1, name: "Arp", expression: "saw(@pitch)" }, { id: 2, name: "Arp", expression: "saw(@pitch)", library: true }],
    patterns: [{ id: 10, name: "Phrase 1", instrument_id: 1, length_beats: 16, notes: [] }],
    tracks: [{ id: 6, name: "Arp", instrument: "saw(@pitch)", effects: [{ kind: "delay", params: [0.25, 0.4, 0.3] }],
      clips: [{ id: 60, pattern_id: 10, start_bars: 0, length_bars: 4, notes: [] }] }],
  } as unknown as Session);
  tauri.respond("recents_get", ["/projects/arp.lvld"]);
  tauri.respond("open_project", project);
  render(() => <App />);
  await waitFor(() => expect(tauri.calls("open_project")).toHaveLength(1));
  await fireEvent.click(await screen.findByRole("button", { name: "Create phrase with Arp" }));
  await fireEvent.click(await screen.findByRole("button", { name: "Show arrangement" }));
  await waitFor(() => expect(document.querySelectorAll("[data-track-row]")).toHaveLength(2));
  expect([...document.querySelectorAll('[data-track-row="6"] [data-clip-id]')]).toHaveLength(1);
  // The library sound stays on the shelf, unplayed.
  expect(screen.getByRole("button", { name: "Create phrase with Arp" })).toBeTruthy();
}, 30000);

it("says a phrase's length in words, and takes a typed length", async () => {
  await startWithSong();
  const clip = (await screen.findAllByRole("group", { name: /clip$/ }))[0]!;
  await fireEvent.contextMenu(clip, { clientX: 300, clientY: 200 });
  const position = (contextMenu()?.items ?? []).find((entry) => entry.type === "submenu" && entry.label === "Length and position");
  const length = position?.type === "submenu" ? position.items.find((entry) => entry.type === "buttons") : undefined;
  expect(length?.hint).toBe("4 bars");
  const set = findMenuItem(contextMenu()?.items ?? [], "Set length…");
  expect(set).toBeDefined();
  set!.onSelect();
  const field = await screen.findByRole("spinbutton", { name: "Length in bars" });
  await fireEvent.input(field, { target: { value: "1" } });
  await fireEvent.click(screen.getByRole("button", { name: "Set length" }));
  await waitFor(() => expect(screen.getByRole("group", { name: /clip$/ }).style.width).toBe(`${parseFloat(clip.style.width) / 4}px`));
  closeContextMenu();
  await fireEvent.contextMenu(screen.getByRole("group", { name: /clip$/ }), { clientX: 300, clientY: 200 });
  const again = (contextMenu()?.items ?? []).find((entry) => entry.type === "submenu" && entry.label === "Length and position");
  expect(again?.type === "submenu" ? again.items.find((entry) => entry.type === "buttons")?.hint : undefined).toBe("1 bar");
}, 30000);
