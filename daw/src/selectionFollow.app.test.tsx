// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from "@solidjs/testing-library";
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

/** A song with a bass phrase and a hat phrase, each with its own sound. */
async function startOnCanvas() {
  const notes = [{ pitch: 60, start_beats: 0, length_beats: 1, velocity: 100 }];
  const project = migrateSessionToProject({
    bpm: 120, time_signature: [4, 4],
    // A library copy of the bass sound sits on the shelf, where the panel is opened from.
    instruments: [{ id: 1, name: "Bass", expression: "saw(@pitch)", kind: "melodic" }, { id: 2, name: "Hat", expression: "noise() -> hpf(8000, 0.4)", kind: "melodic" },
      { id: 3, name: "Bass", expression: "saw(@pitch)", kind: "melodic", library: true }],
    patterns: [{ id: 1, name: "Bass line", notes, length_beats: 4, instrument_id: 1 }, { id: 2, name: "Hats", notes, length_beats: 4, instrument_id: 2 }],
    tracks: [{ id: 1, name: "Bass 1", instrument: "saw(@pitch)", clips: [{ id: 1, start_bars: 0, length_bars: 1, notes, pattern_id: 1 }] },
      { id: 2, name: "Hat 1", instrument: "noise()", clips: [{ id: 2, start_bars: 0, length_bars: 1, notes, pattern_id: 2 }] }],
  } as unknown as Session);
  tauri.respond("recents_get", ["/projects/two.lvld"]);
  tauri.respond("open_project", project);
  render(() => <App />);
  await waitFor(() => expect(tauri.calls("open_project")).toHaveLength(1));
  await waitFor(() => expect(tauri.listening("transport://state")).toBe(1), { timeout: 10000 });
}
const trackPanel = () => screen.queryByRole("region", { name: /^Track panel · / });

it("moves the open Track panel to the sound of the phrase the user selects next", async () => {
  await startOnCanvas();
  fireEvent.click(await screen.findByTitle("Edit Bass"));
  await waitFor(() => expect(trackPanel()?.getAttribute("aria-label")).toBe("Track panel · Bass"));
  const hats = document.querySelector<HTMLElement>('[data-song-placement="2"]')!;
  hats.dispatchEvent(new MouseEvent("pointerdown", { bubbles: true, button: 0 }));
  window.dispatchEvent(new MouseEvent("pointerup", { bubbles: true, button: 0 }));
  fireEvent.click(hats);
  await waitFor(() => expect(trackPanel()?.getAttribute("aria-label")).toBe("Track panel · Hat"));
}, 30000);
