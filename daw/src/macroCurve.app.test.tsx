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
Element.prototype.setPointerCapture = vi.fn();
Element.prototype.releasePointerCapture = vi.fn();
beforeEach(() => tauri.reset());
afterEach(cleanup);

it("draws a curve for a macro on its track's lane, and the effect it turns follows", async () => {
  const project = migrateSessionToProject({
    bpm: 120, time_signature: [4, 4], instruments: [], patterns: [],
    tracks: [{ id: 1, name: "Keys", instrument: "saw(@pitch)", volume: 1,
      effects: [{ kind: "lpf", params: [2000, 0.4], enabled: true }],
      macros: [{ name: "Open", value: 0, mappings: [{ kind: "effect", effect: 0, param: 0, min: 200, max: 8000 }] }],
      clips: [{ id: 1, start_bars: 0, length_bars: 4, notes: [{ pitch: 60, start_beats: 0, length_beats: 1, velocity: 100 }] }] }],
  } as unknown as Session);
  tauri.respond("recents_get", ["/projects/keys.lvld"]);
  tauri.respond("open_project", project);
  render(() => <App />);
  await waitFor(() => expect(tauri.calls("open_project")).toHaveLength(1));
  await waitFor(() => expect(tauri.listening("transport://state")).toBe(1), { timeout: 10000 });
  await fireEvent.click(screen.getByRole("button", { name: "Mixer" }));
  const mixer = await screen.findByRole("dialog", { name: "Mixer" });
  await fireEvent.click(within(mixer).getByTitle(/macro/i));
  const dialog = await screen.findByRole("dialog", { name: /Macro Knobs/ });
  await fireEvent.click(within(dialog).getByRole("button", { name: "Automate Open" }));
  await waitFor(() => expect(screen.queryByRole("dialog", { name: /Macro Knobs/ })).toBeNull());
  expect(await screen.findByText("Macro · Open")).toBeTruthy();
  const lane = document.querySelector<SVGSVGElement>('[data-track-lane="1"] svg')!;
  Object.assign(lane, { getBoundingClientRect: () => ({ left: 0, top: 0, width: Number(lane.getAttribute("width")), height: Number(lane.getAttribute("height")) }) });
  await fireEvent.pointerDown(lane, { button: 0, clientX: 10, clientY: 70, pointerId: 1 });
  await fireEvent.pointerUp(window, { button: 0, clientX: 10, clientY: 70, pointerId: 1 });
  await fireEvent.pointerDown(lane, { button: 0, clientX: 200, clientY: 10, pointerId: 2 });
  await fireEvent.pointerUp(window, { button: 0, clientX: 200, clientY: 10, pointerId: 2 });
  await waitFor(() => expect(document.querySelectorAll('[data-track-lane="1"] circle[data-pt]')).toHaveLength(2));
  // The low-pass cutoff the macro turns now has a curve too.
  await fireEvent.click(screen.getByRole("button", { name: /^Open effects for Keys/ }));
  const panel = screen.getByRole("region", { name: /^Track panel · / });
  await fireEvent.click(within(panel).getAllByRole("button", { name: /^Low-pass filter,/ })[0]!);
  expect(within(panel).getByRole("button", { name: /^Show .*cutoff curve/i })).toBeTruthy();
}, 30000);
