// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from "@solidjs/testing-library";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Session } from "./types";

// The app runs against the shared fake backend. See `testing/fakeTauri.ts`.
const tauri = await vi.hoisted(async () => (await import("./testing/fakeTauri")).createFakeTauri());
vi.mock("@tauri-apps/api/core", () => ({ invoke: tauri.invoke, isTauri: () => true }));
vi.mock("@tauri-apps/api/event", () => ({ listen: tauri.listen }));
vi.mock("@tauri-apps/api/window", () => ({ getCurrentWindow: () => tauri.appWindow }));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: vi.fn(() => Promise.resolve(null)), save: vi.fn(() => Promise.resolve(null)), ask: vi.fn(() => Promise.resolve(true)), confirm: vi.fn(() => Promise.resolve(true)), message: vi.fn() }));

import App from "./App";
import { AUDIO_FILE_MIME } from "./fileBrowser";
import { dismissToast, toastList } from "./toasts";

const KICK = "/Samples/Kicks/Kick 1.wav";

async function startApp() {
  tauri.respond("file_folders", [{ id: 1, name: "Kicks", path: "/Samples/Kicks", found: true }]);
  tauri.respond("file_folder_list", { folders: [], files: [{ name: "Kick 1.wav", relative: "Kick 1.wav", path: KICK }] });
  tauri.respond("file_info", { seconds: 0.5, channels: 1, peaks: [0.9, 0.5, 0.2, 0.1] });
  render(() => <App />);
  await waitFor(() => expect(tauri.listening("tauri://drag-drop")).toBe(1), { timeout: 10000 });
  await screen.findByText("Start with a sound");
}

async function openFiles() {
  fireEvent.keyDown(window, { key: "B", shiftKey: true });
  fireEvent.click(await screen.findByRole("tab", { name: "Files" }));
  return await screen.findByRole("button", { name: /^Kick 1\.wav/ });
}

/** A drag from the Files tab, as the page sees it at the drop. */
function draggedKick() {
  const data: Record<string, string> = { [AUDIO_FILE_MIME]: KICK, "text/plain": "Kick 1.wav" };
  return { types: Object.keys(data), getData: (type: string) => data[type] ?? "", dropEffect: "none" };
}

beforeEach(() => {
  window.matchMedia = ((query: string) => ({ matches: true, media: query, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {}, onchange: null, dispatchEvent: () => false }));
  tauri.reset();
  // The app keeps which sidebar is open here; a sidebar left open by one test would be closed by the next test's Shift-B.
  window.localStorage.clear();
  for (const toast of toastList()) dismissToast(toast.id);
});
afterEach(() => {
  cleanup();
  for (const toast of toastList()) dismissToast(toast.id);
  vi.restoreAllMocks();
});

describe("audio files from the Files tab", () => {
  it("plays a file through the browser preview, once and at its own length, without changing the song", async () => {
    await startApp();
    const kick = await openFiles();
    fireEvent.click(kick);
    await waitFor(() => expect(tauri.calls("preview_prepare").length).toBeGreaterThan(0));
    const [, args] = tauri.calls("preview_prepare").slice(-1)[0]!;
    const { session, content } = args as { session: Session; content: string };
    expect(content).toBe("audio");
    expect(session.tracks).toHaveLength(1);
    expect(session.tracks[0]!.clips[0]!.audio).toBe(`file("${KICK}")`);
    expect(document.querySelector("[aria-label$=', phrase card']")).toBeNull();
    expect(document.querySelector("[data-song-placement]")).toBeNull();
  }, 30000);

  it("places a dropped file on a song the way a file from Finder lands", async () => {
    await startApp();
    await openFiles();
    const song = document.querySelector("[data-song-drop]")!;
    const over = new Event("dragover", { bubbles: true, cancelable: true });
    Object.assign(over, { dataTransfer: draggedKick() });
    song.dispatchEvent(over);
    expect(over.defaultPrevented).toBe(true);
    const drop = new Event("drop", { bubbles: true, cancelable: true });
    Object.assign(drop, { dataTransfer: draggedKick(), clientX: 0, clientY: 0 });
    song.dispatchEvent(drop);
    const placement = await waitFor(() => {
      const found = document.querySelector<HTMLElement>("[data-song-placement]");
      expect(found).not.toBeNull();
      return found!;
    });
    expect(placement.getAttribute("aria-label")).toContain("Kick 1");
    expect(tauri.calls("read_audio_duration").map(([, args]) => args)).toContainEqual({ path: KICK });
  }, 30000);

  it("adds the picked file at the playhead with Enter", async () => {
    await startApp();
    const kick = await openFiles();
    fireEvent.click(kick);
    fireEvent.keyDown(kick, { key: "Enter" });
    const placement = await waitFor(() => {
      const found = document.querySelector<HTMLElement>("[data-song-placement]");
      expect(found).not.toBeNull();
      return found!;
    });
    expect(placement.getAttribute("aria-label")).toBe("Kick 1, bar 1");
  }, 30000);

  it("does nothing when a dragged file is let go over the browser itself", async () => {
    await startApp();
    const kick = await openFiles();
    const drop = new Event("drop", { bubbles: true, cancelable: true });
    Object.assign(drop, { dataTransfer: draggedKick(), clientX: 0, clientY: 0 });
    kick.dispatchEvent(drop);
    await new Promise((resolve) => setTimeout(resolve, 50));
    expect(drop.defaultPrevented).toBe(false);
    expect(tauri.calls("read_audio_duration")).toHaveLength(0);
    expect(document.querySelector("[data-song-placement]")).toBeNull();
  }, 30000);
});
