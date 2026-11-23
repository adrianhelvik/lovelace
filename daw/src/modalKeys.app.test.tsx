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
beforeEach(() => tauri.reset());
afterEach(cleanup);

async function startWithTrack() {
  const project = migrateSessionToProject({
    bpm: 120, time_signature: [4, 4], instruments: [], patterns: [],
    tracks: [{ id: 1, name: "Keys", instrument: "saw(@pitch) -> lpf(800, 0.5)", volume: 1,
      clips: [{ id: 1, start_bars: 0, length_bars: 4, notes: [{ pitch: 60, start_beats: 0, length_beats: 1, velocity: 100 }] }] }],
  } as unknown as Session);
  tauri.respond("recents_get", ["/projects/keys.lvld"]);
  tauri.respond("open_project", project);
  render(() => <App />);
  await waitFor(() => expect(tauri.calls("open_project")).toHaveLength(1));
  await waitFor(() => expect(tauri.listening("transport://state")).toBe(1), { timeout: 10000 });
}

it("ignores the app's shortcuts while the macro dialog is open, and focuses its first field", async () => {
  await startWithTrack();
  await fireEvent.click(screen.getByRole("button", { name: "Mixer" }));
  const mixer = await screen.findByRole("dialog", { name: "Mixer" });
  // Select the track, so S would solo it.
  await fireEvent.click(within(mixer).getAllByText("Keys")[0]!);
  const macroButton = within(mixer).getByTitle(/macro/i);
  await fireEvent.click(macroButton);
  const dialog = await screen.findByRole("dialog", { name: /Macro Knobs/ });
  await waitFor(() => expect(dialog.contains(document.activeElement)).toBe(true));
  await fireEvent.click(within(dialog).getByRole("button", { name: /\+ Macro/ }));

  (document.activeElement as HTMLElement).blur();
  const calls = tauri.calls("transport_play").length;
  await fireEvent.keyDown(document.body, { key: "S", code: "KeyS", shiftKey: true });
  await fireEvent.keyDown(document.body, { key: " ", code: "Space" });
  await fireEvent.keyDown(document.body, { key: "k", metaKey: true });
  expect(screen.queryByRole("combobox", { name: "Find a command" })).toBeNull();
  expect(tauri.calls("transport_play")).toHaveLength(calls);
  // Escape still closes the dialog.
  await fireEvent.keyDown(document.body, { key: "Escape" });
  await waitFor(() => expect(screen.queryByRole("dialog", { name: /Macro Knobs/ })).toBeNull());
  await fireEvent.click(screen.getByRole("button", { name: "Mixer" }));
  expect((await screen.findByRole("button", { name: "Solo Keys" })).getAttribute("aria-pressed")).toBe("false");
}, 30000);
