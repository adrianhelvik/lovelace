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

async function startInArrangement() {
  const notes = [{ pitch: 36, start_beats: 0, length_beats: 1, velocity: 100 }];
  const project = migrateSessionToProject({
    bpm: 120, time_signature: [4, 4], instruments: [], patterns: [],
    tracks: [
      { id: 1, name: "Bass", instrument: "sine(@pitch)", volume: 1, clips: [{ id: 1, start_bars: 0, length_bars: 4, notes }] },
      { id: 2, name: "Lead", instrument: "saw(@pitch)", volume: 1, clips: [] },
    ],
  } as unknown as Session);
  tauri.respond("recents_get", ["/projects/two.lvld"]);
  tauri.respond("open_project", project);
  render(() => <App />);
  await waitFor(() => expect(tauri.calls("open_project")).toHaveLength(1));
  await waitFor(() => expect(tauri.listening("transport://state")).toBe(1), { timeout: 10000 });
  await fireEvent.click(await screen.findByRole("button", { name: "Show arrangement" }));
}

const lane = (trackId: number) => document.querySelector<HTMLElement>(`[data-track-lane="${trackId}"]`)!;
const arrangementClips = () => [...document.querySelectorAll<HTMLElement>("[data-clip-id]:not([data-song-placement])")];
/** Wait past the guard that swallows the rest of the double-click that opened an editor. */
const pastOpeningClicks = () => new Promise((resolve) => setTimeout(resolve, 600));

it("closes the piano roll with its close button", async () => {
  await startInArrangement();
  await fireEvent.dblClick(arrangementClips()[0]!);
  const close = await screen.findByRole("button", { name: "Close piano roll" });
  await pastOpeningClicks();
  await fireEvent.click(close);
  await waitFor(() => expect(screen.queryByRole("button", { name: "Close piano roll" })).toBeNull());
}, 30000);

it("opens a clip made by a double-click on a lane, even while another clip is open", async () => {
  await startInArrangement();
  await fireEvent.dblClick(arrangementClips()[0]!);
  await screen.findByRole("button", { name: "Close piano roll" });
  await pastOpeningClicks();
  vi.spyOn(lane(2), "getBoundingClientRect").mockReturnValue({ left: 0, top: 0, right: 2000, bottom: 80, width: 2000, height: 80, x: 0, y: 0, toJSON: () => ({}) });
  await fireEvent.dblClick(lane(2), { button: 0, clientX: 5 });
  await waitFor(() => expect(arrangementClips()).toHaveLength(2));
  const made = arrangementClips().find((clip) => clip.closest("[data-track-lane='2']"))!;
  // The editor shows the new clip, under the name the new clip has on the lane.
  const editorTitle = () => screen.queryByRole("button", { name: "Close piano roll" })?.closest("header")?.querySelector("h2")?.textContent?.trim();
  const madeName = made.textContent?.match(/Phrase \d+/)?.[0];
  expect(madeName).toBeTruthy();
  await waitFor(() => expect(editorTitle()).toBe(madeName));
}, 30000);

async function makeEmptyClipFromTheMenu() {
  vi.spyOn(lane(2), "getBoundingClientRect").mockReturnValue({ left: 0, top: 0, right: 2000, bottom: 80, width: 2000, height: 80, x: 0, y: 0, toJSON: () => ({}) });
  await fireEvent.contextMenu(lane(2), { clientX: 5 });
  await fireEvent.click(await screen.findByRole("menuitem", { name: /Create clip here/ }));
  await waitFor(() => expect(arrangementClips()).toHaveLength(2));
  return arrangementClips().find((clip) => clip.closest("[data-track-lane='2']"))!;
}
const editorTitle = () => screen.queryByRole("button", { name: "Close piano roll" })?.closest("header")?.querySelector("h2")?.textContent?.trim();

for (const how of ["its + button", "a double-click"] as const) {
  it(`opens an empty clip with ${how} while another clip is open`, async () => {
    await startInArrangement();
    await fireEvent.dblClick(arrangementClips()[0]!);
    await screen.findByRole("button", { name: "Close piano roll" });
    const first = editorTitle();
    await pastOpeningClicks();
    const made = await makeEmptyClipFromTheMenu();
    const name = made.textContent?.match(/Phrase \d+/)?.[0];
    expect(name).not.toBe(first);
    if (how === "its + button") await fireEvent.click(within(made).getByRole("button", { name: "Add notes to clip" }));
    else await fireEvent.dblClick(made);
    await waitFor(() => expect(editorTitle()).toBe(name));
  }, 30000);
}

const laneWidth = () => lane(1).style.width;
const rollGridWidth = () => document.querySelector<HTMLElement>("[data-grid]")!.style.width;

it("zooms the notes without zooming the song", async () => {
  await startInArrangement();
  const songWidth = laneWidth();
  await fireEvent.dblClick(arrangementClips()[0]!);
  await screen.findByRole("button", { name: "Close piano roll" });
  await pastOpeningClicks();
  const notesWidth = rollGridWidth();
  await fireEvent.wheel(screen.getByLabelText("Notes"), { deltaY: -100, metaKey: true });
  await waitFor(() => expect(rollGridWidth()).not.toBe(notesWidth));
  expect(laneWidth()).toBe(songWidth);
}, 30000);

it("fits only the pane last pressed in when F is pressed", async () => {
  await startInArrangement();
  await fireEvent.dblClick(arrangementClips()[0]!);
  await screen.findByRole("button", { name: "Close piano roll" });
  await pastOpeningClicks();
  const songWidth = laneWidth();
  // The editor is the pane in use after it opens.
  await fireEvent.keyDown(window, { key: "f" });
  expect(laneWidth()).toBe(songWidth);
  // A press in the song hands F to the song, and the notes stay as they are.
  await fireEvent.pointerDown(lane(2), { button: 0 });
  const notesWidth = rollGridWidth();
  await fireEvent.keyDown(window, { key: "f" });
  await waitFor(() => expect(laneWidth()).not.toBe(songWidth));
  expect(rollGridWidth()).toBe(notesWidth);
}, 30000);
