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
import { INSTRUMENT_PRESETS } from "./presets";
import { migrateSessionToProject } from "./projectDocument";

Element.prototype.scrollIntoView = vi.fn();
beforeEach(() => tauri.reset());
afterEach(cleanup);

const reese = INSTRUMENT_PRESETS.find((sound) => sound.name === "Reese Bass")!;
const notes = [{ pitch: 36, start_beats: 0, length_beats: 1, velocity: 100 }];

async function open(session: Partial<Session>) {
  const project = migrateSessionToProject({ bpm: 120, time_signature: [4, 4], instruments: [], patterns: [], ...session } as unknown as Session);
  tauri.respond("recents_get", ["/projects/try.lvld"]);
  tauri.respond("open_project", project);
  render(() => <App />);
  await waitFor(() => expect(tauri.calls("open_project")).toHaveLength(1));
  await waitFor(() => expect(tauri.listening("transport://state")).toBe(1), { timeout: 10000 });
  fireEvent.click(await screen.findByRole("button", { name: "Show arrangement" }));
}

/** A song whose bass track plays Reese Bass, with no phrase of its own. */
const withBass = () => open({
  tracks: [{ id: 1, name: "Bass 1", instrument: reese.expression, volume: 1, clips: [{ id: 1, start_bars: 0, length_bars: 4, notes }] }],
});

const trackPanel = () => screen.getByRole("region", { name: /^Track panel · / });
function openPicker(track = "Bass 1") {
  fireEvent.click(screen.getByRole("button", { name: new RegExp(`^Edit (fallback )?sound for ${track}`) }));
  fireEvent.click(within(trackPanel()).getByRole("button", { name: "Change…" }));
  return screen.findByRole("dialog", { name: "Change sound" });
}
const search = () => screen.getByRole("searchbox", { name: "Search sounds" });
const selectedName = () => screen.getByRole("listbox", { name: "Sounds" }).querySelector("[aria-selected=true]")?.getAttribute("aria-label");
const undoButton = () => screen.getByRole<HTMLButtonElement>("button", { name: "Undo" });
/** The song in the last `command` sent to the transport. */
const lastSong = (command: string) => {
  const calls = tauri.calls(command);
  return (calls[calls.length - 1]?.[1] as { session: Session } | undefined)?.session;
};
/** The sound track 1 plays in `session`: its phrase's sound, else its own. */
const soundOf = (session: Session | undefined) => {
  const track = session?.tracks.find((t) => t.id === 1);
  const phrase = session?.patterns?.find((p) => p.id === track?.clips[0]?.pattern_id);
  return session?.instruments?.find((i) => i.id === phrase?.instrument_id)?.expression ?? track?.instrument;
};
/** The sound of track 1 in the last song sent to the playing transport. */
const swappedSound = () => soundOf(lastSong("transport_swap"));
const soundIs = (name: string) => INSTRUMENT_PRESETS.find((sound) => sound.name === name)!.expression;

it("opens the sound picker on the track's sound from Change…, in try mode, with no inline cards", async () => {
  await withBass();
  const dialog = await openPicker();
  expect(dialog.getAttribute("aria-modal")).toBe("false");
  expect(selectedName()).toBe("Reese Bass");
  // The cards in the panel stay closed. The synthesis controls stay.
  expect(within(trackPanel()).queryByRole("button", { name: /^Close/ })).toBeNull();
}, 30000);

it("swaps the track's sound in the playing song on each arrow key, and plays no preview over it", async () => {
  await withBass();
  fireEvent.keyDown(window, { key: " ", code: "Space" });
  await waitFor(() => expect(tauri.calls("transport_play")).toHaveLength(1));
  await openPicker();
  const previewsBefore = tauri.calls("preview_prepare").length;
  fireEvent.keyDown(search(), { key: "ArrowDown" });
  const tried = selectedName()!;
  expect(tried).not.toBe("Reese Bass");
  await waitFor(() => expect(swappedSound()).toBe(soundIs(tried)));
  expect(tauri.calls("preview_prepare").length).toBe(previewsBefore);
}, 30000);

it("keeps the tried sound with Enter as one undo step", async () => {
  await withBass();
  await openPicker();
  expect(undoButton().disabled).toBe(true);
  fireEvent.keyDown(search(), { key: "ArrowDown" });
  fireEvent.keyDown(search(), { key: "ArrowDown" });
  const kept = selectedName()!;
  fireEvent.keyDown(search(), { key: "Enter" });
  expect(screen.queryByRole("dialog", { name: "Change sound" })).toBeNull();
  // The song plays the kept sound.
  const played = () => soundOf(lastSong("transport_play"));
  fireEvent.keyDown(window, { key: " ", code: "Space" });
  await waitFor(() => expect(tauri.calls("transport_play")).toHaveLength(1));
  expect(played()).toBe(soundIs(kept));
  // One undo takes back the whole try.
  fireEvent.click(undoButton());
  await waitFor(() => expect(undoButton().disabled).toBe(true));
  expect(screen.getByRole("button", { name: "Redo" }).hasAttribute("disabled")).toBe(false);
  // The track has the sound the try began on: the picker opens on it.
  fireEvent.click(within(trackPanel()).getByRole("button", { name: "Change…" }));
  await screen.findByRole("dialog", { name: "Change sound" });
  expect(selectedName()).toBe("Reese Bass");
}, 30000);

it("goes back to the track's sound with Escape, and leaves nothing to undo", async () => {
  await withBass();
  fireEvent.keyDown(window, { key: " ", code: "Space" });
  await waitFor(() => expect(tauri.calls("transport_play")).toHaveLength(1));
  const stops = tauri.calls("transport_stop").length;
  await openPicker();
  fireEvent.keyDown(search(), { key: "ArrowDown" });
  await waitFor(() => expect(swappedSound()).not.toBe(reese.expression));
  fireEvent.keyDown(search(), { key: "Escape" });
  expect(screen.queryByRole("dialog", { name: "Change sound" })).toBeNull();
  await waitFor(() => expect(swappedSound()).toBe(reese.expression));
  expect(undoButton().disabled).toBe(true);
  // Escape closed the picker only. The song still plays.
  expect(tauri.calls("transport_stop")).toHaveLength(stops);
}, 30000);

it("goes back on a press outside the picker", async () => {
  await withBass();
  await openPicker();
  fireEvent.keyDown(search(), { key: "ArrowDown" });
  fireEvent.pointerDown(document.body);
  expect(screen.queryByRole("dialog", { name: "Change sound" })).toBeNull();
  expect(undoButton().disabled).toBe(true);
}, 30000);

it("plays and stops the song with Space while the picker is open", async () => {
  await withBass();
  await openPicker();
  fireEvent.keyDown(search(), { key: " " });
  await waitFor(() => expect(tauri.calls("transport_play")).toHaveLength(1));
  expect(screen.getByRole("dialog", { name: "Change sound" })).toBeTruthy();
}, 30000);

it("auditions the track's own phrase in the tried sound while the song is stopped", async () => {
  await withBass();
  await openPicker();
  fireEvent.keyDown(search(), { key: "ArrowDown" });
  const tried = soundIs(selectedName()!);
  await waitFor(() => {
    const prepared = tauri.calls("preview_prepare").map(([, args]) => args as { session: Session });
    expect(prepared.some(({ session }) => session.tracks.some((t) => t.instrument === tried && t.clips[0]?.notes?.[0]?.pitch === 36))).toBe(true);
  });
}, 30000);

it("says how many phrases a shared sound's change changes", async () => {
  await open({
    instruments: [{ id: 1, name: "Bass", expression: reese.expression, kind: "melodic" }],
    patterns: [
      { id: 1, name: "Verse", notes, length_beats: 4, instrument_id: 1 },
      { id: 2, name: "Chorus", notes, length_beats: 4, instrument_id: 1 },
      { id: 3, name: "Bridge", notes, length_beats: 4, instrument_id: 1 },
    ],
    tracks: [{ id: 1, name: "Bass 1", instrument: reese.expression, clips: [
      { id: 1, start_bars: 0, length_bars: 1, notes, pattern_id: 1 },
      { id: 2, start_bars: 1, length_bars: 1, notes, pattern_id: 2 },
      { id: 3, start_bars: 2, length_bars: 1, notes, pattern_id: 3 },
    ] }],
  } as unknown as Partial<Session>);
  const dialog = await openPicker();
  expect(within(dialog).getByText("Changes 3 phrases")).toBeTruthy();
}, 30000);
