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
Element.prototype.setPointerCapture = vi.fn();
Element.prototype.releasePointerCapture = vi.fn();
beforeEach(() => {
  tauri.reset();
  // The app keeps which panels are open here; the Mixer a test left open would still be open in the next.
  window.localStorage.clear();
});
afterEach(() => { cleanup(); for (const toast of toastList()) dismissToast(toast.id); });

const notes = [{ pitch: 60, start_beats: 0, length_beats: 1, velocity: 100 }];

/** A song where Keys plays through the bus Space and Bass sends to it. */
async function startWithBus() {
  const project = migrateSessionToProject({
    bpm: 120, time_signature: [4, 4], instruments: [], patterns: [],
    tracks: [
      { id: 1, name: "Keys", instrument: "saw(@pitch)", volume: 1, clips: [{ id: 1, start_bars: 0, length_bars: 4, notes }] },
      { id: 2, name: "Bass", instrument: "sine(@pitch)", volume: 1, sends: [{ bus: "Space", level_db: -6, modified: true }], clips: [{ id: 2, start_bars: 0, length_bars: 4, notes }] },
    ],
    buses: [{ id: 1, name: "Space", inputs: [1], effects: [], modified: true }],
    master_mix: [{ bus: "Space", gain_db: -3 }],
  } as unknown as Session);
  tauri.respond("recents_get", ["/projects/bus.lvld"]);
  tauri.respond("open_project", project);
  render(() => <App />);
  await waitFor(() => expect(tauri.calls("open_project")).toHaveLength(1));
  await waitFor(() => expect(tauri.listening("transport://state")).toBe(1), { timeout: 10000 });
}

const notice = () => toastList().map((toast) => toast.message).join("\n");

it("removes a bus from its mixer strip's right-click menu, as one undo step with a notice", async () => {
  await startWithBus();
  await fireEvent.click(screen.getByRole("button", { name: "Mixer" }));
  const mixer = await screen.findByRole("dialog", { name: "Mixer" });
  await fireEvent.contextMenu(within(mixer).getByRole("group", { name: "Bus Space" }));
  const menu = await screen.findByRole("menu");
  expect(within(menu).getByRole("menuitem", { name: /Rename/ })).toBeTruthy();
  await fireEvent.click(within(menu).getByRole("menuitem", { name: /Remove bus/ }));
  await waitFor(() => expect(within(mixer).queryByRole("group", { name: "Bus Space" })).toBeNull());
  expect(notice()).toContain("Removed bus Space.");
  expect(notice()).toContain("Keys plays into the master.");
  expect(notice()).toContain("Removed the send from Bass.");
  const toast = toastList().find((t) => t.message.startsWith("Removed bus Space"))!;
  expect(toast.action?.label).toBe("Undo");
  toast.action!.run();
  await waitFor(() => expect(within(mixer).getByRole("group", { name: "Bus Space" })).toBeTruthy());
  // The send came back with the bus.
  expect(within(mixer).getByRole("group", { name: "Bus Space" }).textContent).toContain("Keys");
}, 30000);

it("removes the selected bus box in the patch canvas with Delete, and from its right-click menu", async () => {
  await startWithBus();
  await fireEvent.click(screen.getByRole("button", { name: "Patch canvas" }));
  const canvas = await screen.findByRole("dialog", { name: "Patch canvas" });
  const box = within(canvas).getByRole("group", { name: "Bus Space" });
  await fireEvent.pointerDown(box, { button: 0, clientX: 10, clientY: 10 });
  await fireEvent.pointerUp(box, { button: 0, clientX: 10, clientY: 10 });
  await fireEvent.click(box);
  await fireEvent.keyDown(box, { key: "Delete" });
  await waitFor(() => expect(within(canvas).queryByRole("group", { name: "Bus Space" })).toBeNull());
  expect(notice()).toContain("Removed bus Space.");

  await fireEvent.keyDown(window, { key: "z", metaKey: true });
  const back = await within(canvas).findByRole("group", { name: "Bus Space" });
  await fireEvent.contextMenu(back);
  const menu = await screen.findByRole("menu");
  await fireEvent.click(within(menu).getByRole("menuitem", { name: /Remove bus/ }));
  await waitFor(() => expect(within(canvas).queryByRole("group", { name: "Bus Space" })).toBeNull());
}, 30000);

it("labels the remove button in the buses panel", async () => {
  await startWithBus();
  await fireEvent.keyDown(window, { key: "k", metaKey: true });
  const search = await screen.findByRole("combobox", { name: "Find a command" });
  await fireEvent.input(search, { target: { value: "buses" } });
  await fireEvent.keyDown(search, { key: "Enter" });
  const panel = await screen.findByRole("dialog", { name: "Buses" });
  await fireEvent.click(within(panel).getByRole("button", { name: "Remove bus Space" }));
  await waitFor(() => expect(notice()).toContain("Removed bus Space."));
}, 30000);
