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

/** A song with one synth track that plays through a bus, and effects on the
 *  track and the master. */
async function startWithSong() {
  const notes = [{ pitch: 60, start_beats: 0, length_beats: 1, velocity: 100 }];
  const project = migrateSessionToProject({
    bpm: 120, time_signature: [4, 4], instruments: [], patterns: [],
    tracks: [{ id: 1, name: "Keys", instrument: "saw(@pitch) -> adsr(0.01, 0.1, 0.8, 0.2)", volume: 1,
      effects: [{ kind: "lpf", params: [2000, 0.4], enabled: true }],
      clips: [{ id: 1, start_bars: 0, length_bars: 4, notes }] }],
    buses: [{ id: 1, name: "verb", inputs: [1], effects: [{ kind: "reverb", params: [0.4, 0.5, 0.3], enabled: true }] }],
    master_effects: [{ kind: "limit", params: [-1], enabled: true }],
  } as unknown as Session);
  tauri.respond("recents_get", ["/projects/keys.lvld"]);
  tauri.respond("open_project", project);
  render(() => <App />);
  await waitFor(() => expect(tauri.calls("open_project")).toHaveLength(1));
  await waitFor(() => expect(tauri.listening("transport://state")).toBe(1), { timeout: 10000 });
  await fireEvent.click(await screen.findByRole("button", { name: "Show arrangement" }));
  await screen.findByRole("button", { name: /^Open effects for Keys/ });
}

const trackPanel = () => screen.queryByRole("region", { name: /^Track panel · / });
const shownPart = () => trackPanel()?.querySelector("[data-current]")?.getAttribute("data-part");
const selectedTab = () => screen.getByRole("tablist", { name: "Right dock tabs" }).querySelector("[aria-selected=true]")?.textContent;

it("opens the Track panel at the effects from a track's fx button, and at the sound from its sound button", async () => {
  await startWithSong();
  expect(screen.queryByRole("complementary", { name: "Right dock" })).toBeNull();
  await fireEvent.click(screen.getByRole("button", { name: /^Open effects for Keys/ }));
  expect(trackPanel()!.getAttribute("aria-label")).toBe("Track panel · Keys");
  expect(shownPart()).toBe("effects");
  expect(within(trackPanel()!).getByRole("button", { name: /^Low-pass filter,/ })).toBeTruthy();
  await fireEvent.click(screen.getByRole("button", { name: /^Edit (fallback )?sound for Keys/ }));
  expect(shownPart()).toBe("sound");
  // No floating effects window opens beside the dock.
  expect(screen.queryByRole("dialog", { name: /effects/i })).toBeNull();
}, 30000);

it("opens a bus in the Track panel from the bus chip on its input track", async () => {
  await startWithSong();
  await fireEvent.click(screen.getAllByRole("button", { name: "Open verb effects" })[0]!);
  expect(trackPanel()!.getAttribute("aria-label")).toBe("Track panel · verb bus");
  expect(shownPart()).toBe("effects");
  expect(trackPanel()!.querySelector("[data-part=sound]")).toBeNull();
}, 30000);

it("opens the master in the Track panel from the mixer's master effects", async () => {
  await startWithSong();
  await fireEvent.click(screen.getByRole("button", { name: "Mixer" }));
  await fireEvent.click(screen.getByTitle(/^Master effects \(1\)/));
  expect(trackPanel()!.getAttribute("aria-label")).toBe("Track panel · Master");
  expect(shownPart()).toBe("effects");
}, 30000);

it("shows the Track panel and the Mix check one at a time, in one dock", async () => {
  await startWithSong();
  await fireEvent.click(screen.getByRole("button", { name: /^Open effects for Keys/ }));
  expect(selectedTab()).toBe("Track");
  const check = screen.getByRole("button", { name: "Mix check" });
  await fireEvent.click(check);
  expect(selectedTab()).toBe("Mix check");
  expect(check.getAttribute("aria-pressed")).toBe("true");
  expect(document.getElementById("right-dock-track")!.classList.contains("hidden")).toBe(true);
  await fireEvent.click(screen.getByRole("tab", { name: "Track" }));
  expect(check.getAttribute("aria-pressed")).toBe("false");
  expect(shownPart()).toBe("effects");
  await fireEvent.click(screen.getByRole("button", { name: "Close the right dock" }));
  expect(screen.queryByRole("complementary", { name: "Right dock" })).toBeNull();
  await fireEvent.click(check);
  expect(selectedTab()).toBe("Mix check");
  await fireEvent.click(check);
  expect(screen.queryByRole("complementary", { name: "Right dock" })).toBeNull();
}, 30000);
