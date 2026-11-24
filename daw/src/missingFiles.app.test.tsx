// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor, within } from "@solidjs/testing-library";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Session } from "./types";

const tauri = await vi.hoisted(async () => (await import("./testing/fakeTauri")).createFakeTauri());
const dialog = vi.hoisted(() => ({ open: vi.fn((): Promise<string | null> => Promise.resolve(null)), save: vi.fn(() => Promise.resolve(null)), ask: vi.fn(() => Promise.resolve(true)), confirm: vi.fn(() => Promise.resolve(true)), message: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: tauri.invoke, isTauri: () => true }));
vi.mock("@tauri-apps/api/event", () => ({ listen: tauri.listen }));
vi.mock("@tauri-apps/api/window", () => ({ getCurrentWindow: () => tauri.appWindow }));
vi.mock("@tauri-apps/plugin-dialog", () => dialog);

import App from "./App";
import { migrateSessionToProject } from "./projectDocument";

Element.prototype.scrollIntoView = vi.fn();
beforeEach(() => tauri.reset());
afterEach(cleanup);

/** Open a project with two takes whose folder was moved from /Old to /New. */
async function openMovedProject() {
  const clip = (id: number, path: string) => ({ id, start_bars: 0, length_bars: 1, notes: [], audio: `file("${path}")` });
  const project = migrateSessionToProject({
    bpm: 120, time_signature: [4, 4], instruments: [], patterns: [],
    tracks: [
      { id: 1, name: "Vox", instrument: "sine(440)", volume: 1, clips: [clip(1, "/Old/Takes/vox.wav")] },
      { id: 2, name: "Drums", instrument: "sine(440)", volume: 1, clips: [clip(2, "/Old/Takes/drums.wav")] },
    ],
  } as unknown as Session);
  const onDisk = new Set(["/New/Takes/vox.wav", "/New/Takes/drums.wav"]);
  tauri.respond("missing_audio_files", ({ paths }: { paths: string[] }) => paths.filter((path) => !onDisk.has(path)));
  tauri.respond("recents_get", ["/projects/moved.lvld"]);
  tauri.respond("open_project", project);
  render(() => <App />);
  await waitFor(() => expect(tauri.calls("open_project")).toHaveLength(1));
}

const checkedPaths = () => (tauri.calls("missing_audio_files").slice(-1)[0]![1] as { paths: string[] }).paths;

it("says which audio files of an opened project are missing", async () => {
  await openMovedProject();
  const missing = await screen.findByRole("region", { name: "Missing files" });
  expect(missing.textContent).toContain("vox.wav");
  expect(missing.textContent).toContain("drums.wav");
  expect(missing.textContent).toContain("/Old/Takes");
}, 30000);

it("points every use of a missing file at the place the person picks, and finds the others beside it", async () => {
  await openMovedProject();
  const missing = await screen.findByRole("region", { name: "Missing files" });
  dialog.open.mockResolvedValueOnce("/New/Takes/vox.wav");
  fireEvent.click(within(missing).getByRole("button", { name: "Locate vox.wav" }));
  await waitFor(() => expect(screen.queryByRole("region", { name: "Missing files" })).toBeNull());
  expect(checkedPaths().sort()).toEqual(["/New/Takes/drums.wav", "/New/Takes/vox.wav"]);
}, 30000);
