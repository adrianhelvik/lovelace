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
import { closeContextMenu, contextMenu, type MenuItem } from "./contextMenu";
import { migrateSessionToProject } from "./projectDocument";

Element.prototype.scrollIntoView = vi.fn();
beforeEach(() => {
  tauri.reset();
  const items = new Map<string, string>();
  Object.defineProperty(window, "localStorage", { configurable: true, value: {
    getItem: (key: string) => items.get(key) ?? null, setItem: (key: string, value: string) => { items.set(key, value); },
    removeItem: (key: string) => { items.delete(key); }, clear: () => items.clear(),
  } });
});
afterEach(() => { closeContextMenu(); cleanup(); });

/** A song with a two-bar drum loop as an audio clip. Its hits come every
 *  half second, the ones on the beat strong and the ones between weak. */
async function startWithLoop() {
  const project = migrateSessionToProject({
    bpm: 120, time_signature: [4, 4], instruments: [], patterns: [],
    tracks: [{ id: 1, name: "Break", instrument: "sine(440)", volume: 1,
      clips: [{ id: 1, start_bars: 0, length_bars: 2, notes: [], audio: 'file("/loops/break.wav")', name: "Break" }] }],
  } as unknown as Session);
  tauri.respond("recents_get", ["/projects/break.lvld"]);
  tauri.respond("open_project", project);
  tauri.respond("read_audio_duration", 4);
  tauri.respond("analyze_beats", {
    duration_seconds: 4,
    hits: Array.from({ length: 8 }, (_, k) => ({ seconds: k * 0.5, strength: k % 2 === 0 ? 0.9 : 0.5, rise_seconds: 0.001, bass: 0.6 })),
    tempo: { bpm: 120, confidence: 0.8, bar_seconds: 2, first_downbeat_seconds: 0 },
  });
  render(() => <App />);
  await waitFor(() => expect(tauri.calls("open_project")).toHaveLength(1));
  await waitFor(() => expect(tauri.listening("transport://state")).toBe(1), { timeout: 10000 });
  fireEvent.click(await screen.findByRole("button", { name: "Show arrangement" }));
}

function findButtons(items: readonly MenuItem[], label: string): Extract<MenuItem, { type: "buttons" }> | undefined {
  for (const entry of items) {
    if (entry.type === "buttons" && entry.label === label) return entry;
    if (entry.type === "submenu") {
      const found = findButtons(entry.items, label);
      if (found) return found;
    }
  }
  return undefined;
}

it("shows how many clips each sensitivity gives, and cuts the loop into that many", async () => {
  await startWithLoop();
  const clip = (await screen.findAllByRole("group", { name: /clip$/ }))[0]!;
  await waitFor(() => expect(tauri.calls("analyze_beats")).toHaveLength(1));
  fireEvent.contextMenu(clip, { clientX: 300, clientY: 200 });
  const row = await waitFor(() => {
    const found = findButtons(contextMenu()?.items ?? [], "Slice at hits");
    expect(found).toBeDefined();
    return found!;
  });
  expect(row.buttons.map((b) => b.label)).toEqual(["Low · 4", "Medium · 8", "High · 8"]);
  row.buttons[0]!.onSelect();
  closeContextMenu();
  await waitFor(() => expect(screen.getAllByRole("group", { name: /clip$/ })).toHaveLength(4));
}, 30000);

it("makes a kit track of the slices, one pad per slice, and mutes the clip", async () => {
  await startWithLoop();
  const clip = (await screen.findAllByRole("group", { name: /clip$/ }))[0]!;
  await waitFor(() => expect(tauri.calls("analyze_beats")).toHaveLength(1));
  fireEvent.contextMenu(clip, { clientX: 300, clientY: 200 });
  const row = await waitFor(() => {
    const found = findButtons(contextMenu()?.items ?? [], "Slices to a drum kit");
    expect(found).toBeDefined();
    return found!;
  });
  expect(row.buttons.map((b) => b.label)).toEqual(["Low · 4", "Medium · 8", "High · 8"]);
  row.buttons[0]!.onSelect();
  closeContextMenu();
  // Play the song and read the session the backend receives.
  fireEvent.click(screen.getByRole("button", { name: "Play" }));
  const session = await waitFor(() => {
    const call = [...tauri.calls("transport_play"), ...tauri.calls("preview_prepare")].pop();
    expect(call).toBeDefined();
    return (call![1] as { session: Session }).session;
  });
  const kit = session.tracks.find((t) => t.name === "Break kit");
  expect(kit).toBeDefined();
  expect(kit!.instrument.match(/pad\("Slice \d+"/g)).toEqual(['pad("Slice 1"', 'pad("Slice 2"', 'pad("Slice 3"', 'pad("Slice 4"']);
  expect(kit!.clips[0]!.notes.map((n) => [n.pitch, n.start_beats])).toEqual([[36, 0], [37, 2], [38, 4], [39, 6]]);
  expect(session.tracks.find((t) => t.name === "Break")!.clips[0]!.muted).toBe(true);
}, 30000);
