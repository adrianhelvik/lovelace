// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from "@solidjs/testing-library";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Session } from "./types";

const tauri = await vi.hoisted(async () => (await import("./testing/fakeTauri")).createFakeTauri());
vi.mock("@tauri-apps/api/core", () => ({ invoke: tauri.invoke, isTauri: () => true }));
vi.mock("@tauri-apps/api/event", () => ({ listen: tauri.listen }));
vi.mock("@tauri-apps/api/window", () => ({ getCurrentWindow: () => tauri.appWindow }));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: vi.fn(() => Promise.resolve(null)), save: vi.fn(() => Promise.resolve(null)), ask: vi.fn(() => Promise.resolve(true)), confirm: vi.fn(() => Promise.resolve(true)), message: vi.fn() }));

import App from "./App";
import { dismissToast, toastList } from "./toasts";

async function startApp() {
  render(() => <App />);
  await waitFor(() => expect(tauri.listening("tauri://drag-drop")).toBe(1), { timeout: 10000 });
  await screen.findByText("Start with a sound");
}

async function dropOnCanvas(path: string) {
  document.elementFromPoint = () => screen.getByLabelText("Open phrase workspace");
  await tauri.emit("tauri://drag-drop", { paths: [path], position: { x: 0, y: 0 } });
}

/** The audio of the clip that Play prepares for the dropped file. */
async function playedAudio(name: string) {
  await waitFor(() => expect(document.querySelector('[aria-label^="Playback target:"]')!.getAttribute("aria-label")).toBe(`Playback target: ${name}`));
  fireEvent.click(screen.getByRole("button", { name: "Play" }));
  await waitFor(() => expect(tauri.calls("preview_prepare")).toHaveLength(1));
  const { session, trackId } = tauri.calls("preview_prepare")[0]![1] as { session: Session; trackId: number };
  const clip = session.tracks.find((t) => t.id === trackId)!.clips[0]!;
  return { audio: clip.audio, lengthBars: clip.length_bars };
}

const detected = (bpm: number, seconds: number) => ({
  duration_seconds: seconds,
  hits: [],
  tempo: { bpm, confidence: 0.82, bar_seconds: 240 / bpm, first_downbeat_seconds: 0 },
});

beforeEach(() => {
  window.matchMedia = ((query: string) => ({ matches: true, media: query, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {}, onchange: null, dispatchEvent: () => false }));
  tauri.reset();
  for (const toast of toastList()) dismissToast(toast.id);
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

describe("a dropped audio file", () => {
  it("follows the song's tempo when it is a loop of two bars", async () => {
    tauri.respond("read_audio_duration", 3.75);
    tauri.respond("analyze_beats", detected(128, 3.75));
    await startApp();
    await dropOnCanvas("/loops/break.wav");
    const { audio, lengthBars } = await playedAudio("break");
    expect(audio).toBe('warp(file("/loops/break.wav"), tempo: 128)');
    expect(lengthBars).toBeCloseTo(2, 9);
  }, 30000);

  it("plays a one-shot as recorded", async () => {
    tauri.respond("read_audio_duration", 0.6);
    tauri.respond("analyze_beats", detected(128, 0.6));
    await startApp();
    await dropOnCanvas("/hits/crash.wav");
    const { audio } = await playedAudio("crash");
    expect(audio).toBe('file("/hits/crash.wav")');
  }, 30000);
});
