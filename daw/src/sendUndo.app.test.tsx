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
import { migrateSessionToProject } from "./projectDocument";

Element.prototype.scrollIntoView = vi.fn();
beforeEach(() => tauri.reset());
afterEach(cleanup);

/** A song with one track that sends to a reverb bus at −12 dB. */
async function startWithSend() {
  const project = migrateSessionToProject({
    bpm: 120, time_signature: [4, 4], instruments: [], patterns: [],
    tracks: [{ id: 1, name: "Keys", instrument: "saw(@pitch)", volume: 1, sends: [{ bus: "verb", gain_db: -12 }],
      clips: [{ id: 1, start_bars: 0, length_bars: 4, notes: [{ pitch: 60, start_beats: 0, length_beats: 1, velocity: 100 }] }] }],
    buses: [{ id: 1, name: "verb", inputs: [], effects: [{ kind: "reverb", params: [0.6, 0.5, 1], enabled: true }] }],
  } as unknown as Session);
  tauri.respond("recents_get", ["/projects/keys.lvld"]);
  tauri.respond("open_project", project);
  render(() => <App />);
  await waitFor(() => expect(tauri.calls("open_project")).toHaveLength(1));
  await waitFor(() => expect(tauri.listening("transport://state")).toBe(1), { timeout: 10000 });
  fireEvent.click(screen.getByRole("button", { name: "Mixer" }));
  return screen.findByRole("dialog", { name: "Mixer" });
}

function pointer(type: string, clientY: number): PointerEvent {
  const event = new MouseEvent(type, { bubbles: true, button: 0, clientY }) as PointerEvent;
  Object.defineProperty(event, "pointerId", { value: 1 });
  return event;
}

const level = (mixer: HTMLElement) => within(mixer).getByRole("button", { name: "Send level from Keys to verb, in dB" }).textContent;

it("undoes a drag on a send's number in one step", async () => {
  const mixer = await startWithSend();
  within(mixer).getByRole("button", { name: "Send level from Keys to verb, in dB" }).dispatchEvent(pointer("pointerdown", 100));
  for (const y of [90, 80, 70, 60]) window.dispatchEvent(pointer("pointermove", y));
  window.dispatchEvent(pointer("pointerup", 60));
  await waitFor(() => expect(level(mixer)).not.toBe("−12.0"));
  fireEvent.keyDown(window, { key: "z", metaKey: true });
  await waitFor(() => expect(level(mixer)).toBe("−12.0"));
}, 30000);

it("undoes a drag on a send's slider in one step", async () => {
  const mixer = await startWithSend();
  const slider = within(mixer).getByRole("slider", { name: "Send level from Keys to verb" });
  fireEvent.pointerDown(slider);
  for (const value of ["-10", "-8", "-6"]) fireEvent.input(slider, { target: { value } });
  fireEvent.pointerUp(slider);
  expect(level(mixer)).toBe("−6.0");
  fireEvent.keyDown(window, { key: "z", metaKey: true });
  await waitFor(() => expect(level(mixer)).toBe("−12.0"));
}, 30000);
