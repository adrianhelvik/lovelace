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
import { closeContextMenu } from "./contextMenu";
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

async function startWithSong(sessionExtras: Record<string, unknown> = {}) {
  const project = migrateSessionToProject({
    bpm: 120, time_signature: [4, 4], instruments: [], patterns: [], ...sessionExtras,
    tracks: [{ id: 1, name: "Keys", instrument: "saw(@pitch)", volume: 1,
      clips: [{ id: 1, start_bars: 0, length_bars: 4, notes: [{ pitch: 60, start_beats: 0, length_beats: 1, velocity: 100 }] }] }],
  } as unknown as Session);
  tauri.respond("recents_get", ["/projects/keys.lvld"]);
  tauri.respond("open_project", project);
  render(() => <App />);
  await waitFor(() => expect(tauri.calls("open_project")).toHaveLength(1));
  await waitFor(() => expect(tauri.listening("transport://state")).toBe(1), { timeout: 10000 });
}

it("closes the Mixer and shows the volume curve in the arrangement from a strip's curve button", async () => {
  await startWithSong();
  fireEvent.click(screen.getByRole("button", { name: "Mixer" }));
  const mixer = await screen.findByRole("dialog", { name: "Mixer" });
  fireEvent.click(within(mixer).getByRole("button", { name: "Automate Keys volume" }));
  await waitFor(() => expect(screen.queryByRole("dialog", { name: "Mixer" })).toBeNull());
  await waitFor(() => expect(screen.queryByRole("button", { name: "Back to canvas" })).not.toBeNull());
  expect(document.querySelector('[data-track-row="1"] svg.cursor-crosshair')).not.toBeNull();
}, 30000);

it("leaves the master volume as it was after its curve is only looked at", async () => {
  await startWithSong();
  fireEvent.click(screen.getByRole("button", { name: "Mixer" }));
  const mixer = await screen.findByRole("dialog", { name: "Mixer" });
  fireEvent.click(within(mixer).getByRole("button", { name: "Automate master volume" }));
  await screen.findByText("Master automation");
  fireEvent.click(screen.getByTitle("close the master automation panel (curve data stays)"));
  expect(within(mixer).queryByText("curve")).toBeNull();
  expect(within(mixer).getByRole("button", { name: "Automate master volume" })).toBeTruthy();
  expect(within(mixer).getByRole("slider", { name: "Master volume" }).getAttribute("aria-valuetext")).toBe("+0.0 dB");
}, 30000);

it("leaves the master pan as it was after its curve is only looked at", async () => {
  await startWithSong();
  fireEvent.click(screen.getByRole("button", { name: "Mixer" }));
  const mixer = await screen.findByRole("dialog", { name: "Mixer" });
  fireEvent.click(within(mixer).getByRole("button", { name: "Automate master pan" }));
  await screen.findByText("Master automation");
  fireEvent.click(screen.getByTitle("close the master automation panel (curve data stays)"));
  expect(within(mixer).getByRole("button", { name: "Automate master pan" })).toBeTruthy();
}, 30000);

it("shows the master effect curve that is open, and closes it", async () => {
  await startWithSong({
    master_effects: [{ kind: "lpf", params: [1200, 0.7] }],
    master_automation_view: "fx:0:0",
  });
  const panel = (await screen.findByText("Master automation")).closest("div.fixed") as HTMLElement;
  expect(within(panel).getByText("Low-pass filter · cutoff")).toBeTruthy();
  fireEvent.click(within(panel).getByTitle("close the master automation panel (curve data stays)"));
  await waitFor(() => expect(screen.queryByText("Master automation")).toBeNull());
}, 30000);
