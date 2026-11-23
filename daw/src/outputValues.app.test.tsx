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
let now = 10_000;
beforeEach(() => {
  tauri.reset();
  now = 10_000;
  vi.spyOn(performance, "now").mockImplementation(() => now);
});
afterEach(() => { cleanup(); vi.restoreAllMocks(); vi.useRealTimers(); });

async function startWithTrack() {
  const notes = [{ pitch: 60, start_beats: 0, length_beats: 1, velocity: 100 }];
  const project = migrateSessionToProject({
    bpm: 120, time_signature: [4, 4], instruments: [], patterns: [],
    tracks: [{ id: 1, name: "Keys", instrument: "saw(@pitch)", volume: 1, pan: 0, clips: [{ id: 1, start_bars: 0, length_bars: 4, notes }] }],
  } as unknown as Session);
  tauri.respond("recents_get", ["/projects/keys.lvld"]);
  tauri.respond("open_project", project);
  render(() => <App />);
  await waitFor(() => expect(tauri.calls("open_project")).toHaveLength(1));
  await waitFor(() => expect(tauri.listening("transport://state")).toBe(1), { timeout: 10000 });
  await fireEvent.click(await screen.findByRole("button", { name: "Show arrangement" }));
  await fireEvent.click(await screen.findByRole("button", { name: /^Open effects for Keys/ }));
  return screen.getByRole("region", { name: "Track panel · Keys" });
}

const output = (panel: HTMLElement) => within(panel).getByRole("region", { name: "Output" });

it("takes a typed volume and pan in the Track panel", async () => {
  const panel = await startWithTrack();
  const volume = within(output(panel)).getByRole("textbox", { name: "Volume value" }) as HTMLInputElement;
  expect(volume.value).toBe("+0.0 dB");
  await fireEvent.focus(volume);
  await fireEvent.input(volume, { target: { value: "-3" } });
  await fireEvent.keyDown(volume, { key: "Enter" });
  await waitFor(() => expect(within(output(panel)).getByRole("slider", { name: "Volume" }).getAttribute("aria-valuetext")).toBe("−3.0 dB"));
  expect(volume.value).toBe("−3.0 dB");

  const pan = within(output(panel)).getByRole("textbox", { name: "Pan value" }) as HTMLInputElement;
  await fireEvent.focus(pan);
  await fireEvent.input(pan, { target: { value: "L20" } });
  await fireEvent.keyDown(pan, { key: "Enter" });
  await waitFor(() => expect(pan.value).toBe("L20"));
}, 30000);

it("undoes a run of arrow-key presses on one slider as one step", async () => {
  const panel = await startWithTrack();
  const slider = within(output(panel)).getByRole("slider", { name: "Volume" }) as HTMLInputElement;
  slider.focus();
  for (let i = 1; i <= 5; i++) {
    now += 300;
    await fireEvent.keyDown(slider, { key: "ArrowLeft" });
    await fireEvent.input(slider, { target: { value: String(1 - i * 0.01) } });
  }
  await waitFor(() => expect(slider.value).toBe("0.95"));
  now += 2000;
  await new Promise((resolve) => setTimeout(resolve, 1100));
  await fireEvent.click(screen.getByRole("button", { name: "Undo" }));
  await waitFor(() => expect(slider.value).toBe("1"));
}, 30000);

it("takes a typed volume in the mixer", async () => {
  await startWithTrack();
  await fireEvent.keyDown(window, { key: "M", shiftKey: true });
  const mixer = await screen.findByRole("dialog", { name: "Mixer" });
  const field = within(mixer).getByRole("textbox", { name: "Keys volume value" }) as HTMLInputElement;
  await fireEvent.focus(field);
  await fireEvent.input(field, { target: { value: "-6" } });
  await fireEvent.keyDown(field, { key: "Enter" });
  await waitFor(() => expect(within(mixer).getByRole("slider", { name: "Keys volume" }).getAttribute("aria-valuetext")).toBe("−6.0 dB"));
}, 30000);
