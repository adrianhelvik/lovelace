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
Element.prototype.setPointerCapture = vi.fn();
Element.prototype.releasePointerCapture = vi.fn();
Element.prototype.hasPointerCapture = vi.fn(() => false);
// The app persists its workspace layout (arrangement shown/hidden) to localStorage; keep tests independent.
beforeEach(() => { window.localStorage.clear(); tauri.reset(); });
afterEach(cleanup);

const notes = [{ pitch: 60, start_beats: 0, length_beats: 1, velocity: 100 }];

async function startWithSong() {
  const project = migrateSessionToProject({
    bpm: 120, time_signature: [4, 4], instruments: [], patterns: [],
    tracks: [{ id: 1, name: "Keys", instrument: "saw(@pitch)", volume: 1,
      effects: [{ kind: "lpf", params: [2000, 0.4], enabled: true }, { kind: "reverb", params: [0.4, 0.5, 0.3], enabled: true }],
      clips: [{ id: 1, start_bars: 0, length_bars: 2, notes }] }],
  } as unknown as Session);
  tauri.respond("recents_get", ["/projects/keys.lvld"]);
  tauri.respond("open_project", project);
  render(() => <App />);
  await waitFor(() => expect(tauri.calls("open_project")).toHaveLength(1));
  await waitFor(() => expect(tauri.listening("transport://state")).toBe(1), { timeout: 10000 });
}

const box = (el: Element, rect: { left: number; top: number; width: number; height: number }) =>
  Object.assign(el, { getBoundingClientRect: () => ({ ...rect, x: rect.left, y: rect.top, right: rect.left + rect.width, bottom: rect.top + rect.height }) });

it("puts a mixer fader back when Escape is pressed during its drag, and keeps the mixer open", async () => {
  await startWithSong();
  fireEvent.click(screen.getByRole("button", { name: "Mixer" }));
  const mixer = await screen.findByRole("dialog", { name: "Mixer" });
  const fader = box(within(mixer).getByRole("slider", { name: "Keys volume" }), { left: 0, top: 0, width: 8, height: 150 });
  const before = fader.getAttribute("aria-valuetext");
  fireEvent.pointerDown(fader, { button: 0, clientX: 4, clientY: 20, pointerId: 1 });
  fireEvent.pointerMove(fader, { clientX: 4, clientY: 10, pointerId: 1 });
  expect(within(mixer).getByRole("slider", { name: "Keys volume" }).getAttribute("aria-valuetext")).not.toBe(before);
  fireEvent.keyDown(window, { key: "Escape" });
  fireEvent.pointerMove(fader, { clientX: 4, clientY: 5, pointerId: 1 });
  fireEvent.pointerUp(fader, { clientX: 4, clientY: 5, pointerId: 1 });
  expect(screen.getByRole("dialog", { name: "Mixer" })).toBeTruthy();
  expect(within(mixer).getByRole("slider", { name: "Keys volume" }).getAttribute("aria-valuetext")).toBe(before);
}, 30000);

it("puts a phrase back when Escape is pressed while it is moved", async () => {
  await startWithSong();
  fireEvent.click(await screen.findByRole("button", { name: "Show arrangement" }));
  const clip = document.querySelector<HTMLElement>("[data-clip-id]:not([data-song-placement])")!;
  const startLeft = clip.style.left;
  const body = clip.querySelector<HTMLElement>("[data-clip-body]") ?? clip;
  fireEvent.pointerDown(body, { button: 0, clientX: 10, clientY: 10, pointerId: 2 });
  fireEvent.pointerMove(body, { clientX: 400, clientY: 10, pointerId: 2 });
  fireEvent.keyDown(window, { key: "Escape" });
  fireEvent.pointerUp(body, { clientX: 400, clientY: 10, pointerId: 2 });
  await new Promise((resolve) => setTimeout(resolve, 50));
  expect(document.querySelector<HTMLElement>("[data-clip-id]:not([data-song-placement])")!.style.left).toBe(startLeft);
}, 30000);

it("keeps the effect order when Escape is pressed during an effect drag in the Track panel", async () => {
  await startWithSong();
  fireEvent.click(await screen.findByRole("button", { name: "Show arrangement" }));
  fireEvent.click(await screen.findByRole("button", { name: /^Open effects for Keys/ }));
  const panel = await screen.findByRole("region", { name: /^Track panel · / });
  const order = () => within(panel).getAllByRole("button", { name: /^(Low-pass filter|Reverb),/ }).map((b) => b.getAttribute("aria-label")!.split(",")[0]);
  expect(order()).toEqual(["Low-pass filter", "Reverb"]);
  const first = within(panel).getAllByRole("button", { name: /^Low-pass filter,/ })[0]!;
  const second = within(panel).getAllByRole("button", { name: /^Reverb,/ })[0]!;
  document.elementFromPoint = vi.fn(() => second);
  fireEvent.pointerDown(first, { button: 0, clientX: 10, clientY: 10, pointerId: 3 });
  fireEvent.pointerMove(window, { clientX: 10, clientY: 80, pointerId: 3 });
  fireEvent.keyDown(window, { key: "Escape" });
  fireEvent.pointerUp(window, { clientX: 10, clientY: 80, pointerId: 3 });
  await new Promise((resolve) => setTimeout(resolve, 50));
  expect(order()).toEqual(["Low-pass filter", "Reverb"]);
}, 30000);
