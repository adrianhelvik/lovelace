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
import { migrateSessionToProject } from "./projectDocument";

Element.prototype.scrollIntoView = vi.fn();
beforeEach(() => tauri.reset());
afterEach(cleanup);

async function startInArrangement() {
  const notes = [{ pitch: 60, start_beats: 0, length_beats: 1, velocity: 100 }];
  const project = migrateSessionToProject({
    bpm: 120, time_signature: [4, 4], instruments: [], patterns: [],
    tracks: [{ id: 1, name: "Keys", instrument: "saw(@pitch)", volume: 1, clips: [{ id: 1, start_bars: 0, length_bars: 4, notes }] }],
  } as unknown as Session);
  tauri.respond("recents_get", ["/projects/keys.lvld"]);
  tauri.respond("open_project", project);
  render(() => <App />);
  await waitFor(() => expect(tauri.calls("open_project")).toHaveLength(1));
  await waitFor(() => expect(tauri.listening("transport://state")).toBe(1), { timeout: 10000 });
  fireEvent.click(await screen.findByRole("button", { name: "Show arrangement" }));
}

const trackNames = () => screen.queryAllByRole("button", { name: /^Select track / }).map((b) => b.getAttribute("aria-label")!.replace("Select track ", ""));

async function pickFirstSound() {
  const picker = await screen.findByRole("dialog", { name: /New track|Add a sound/ });
  expect(trackNames()).toEqual(["Keys"]);
  const choice = picker.querySelector<HTMLElement>("[data-preset-choice]")!;
  const text = choice.getAttribute("aria-label") ?? "";
  // A click only plays the sound.
  fireEvent.click(choice);
  expect(trackNames()).toEqual(["Keys"]);
  fireEvent.dblClick(choice);
  return text;
}

it("asks for the sound when the + under the tracks adds a track, and adds no empty phrase", async () => {
  await startInArrangement();
  fireEvent.click(screen.getByRole("button", { name: "Add track" }));
  const choice = await pickFirstSound();
  await waitFor(() => expect(trackNames()).toHaveLength(2));
  // The track is named after the picked sound.
  expect(trackNames()[1]).toMatch(/ 1$/);
  expect(choice.startsWith(trackNames()[1]!.replace(/ 1$/, ""))).toBe(true);
  expect(document.querySelectorAll("[data-clip-id]:not([data-song-placement])")).toHaveLength(1);
}, 30000);

it("asks for the sound when the command palette adds one", async () => {
  await startInArrangement();
  fireEvent.keyDown(window, { key: "k", metaKey: true });
  const search = await screen.findByRole("combobox", { name: "Find a command" });
  fireEvent.input(search, { target: { value: "Add sound" } });
  fireEvent.keyDown(search, { key: "Enter" });
  await pickFirstSound();
  await waitFor(() => expect(trackNames()).toHaveLength(2));
  expect(document.querySelectorAll("[data-clip-id]:not([data-song-placement])")).toHaveLength(1);
  void within;
}, 30000);
