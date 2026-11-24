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
import { FREQUENCY_FRAME } from "./frequencyPicture";
import { freqToX, plotWidth } from "./pictureFrame";
import { migrateSessionToProject } from "./projectDocument";

Element.prototype.scrollIntoView = vi.fn();
beforeEach(() => {
  tauri.reset();
  // The app keeps its open panels here; a panel left open by one test would still be open for the next.
  window.localStorage.clear();
});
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
  expect(trackPanel()!.getAttribute("aria-label")).toBe("Track panel · Bus verb");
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

it("sets a filter's cutoff from a drag in its picture", async () => {
  await startWithSong();
  await fireEvent.click(screen.getByRole("button", { name: /^Open effects for Keys/ }));
  await fireEvent.click(within(trackPanel()!).getByRole("button", { name: /^Low-pass filter,/ }));
  const picture = trackPanel()!.querySelector<SVGSVGElement>("[data-effect-picture=frequency]")!;
  // The picture fills its view box one to one, so client units are view box units.
  picture.getBoundingClientRect = () => ({ left: 0, top: 0, width: FREQUENCY_FRAME.width, height: FREQUENCY_FRAME.height }) as DOMRect;
  const start = freqToX(FREQUENCY_FRAME, 2000);
  const octave = plotWidth(FREQUENCY_FRAME) / Math.log2(1000);
  await fireEvent.pointerDown(picture, { clientX: start, clientY: 40, button: 0 });
  await fireEvent.pointerMove(picture, { clientX: start + octave, clientY: 40 });
  await fireEvent.pointerUp(picture, { clientX: start + octave, clientY: 40 });
  expect(within(trackPanel()!).getByLabelText<HTMLInputElement>("cutoff value").value).toBe("4000");
}, 30000);

it("shows the master limiter's live gain reduction while the song plays", async () => {
  await startWithSong();
  await fireEvent.click(screen.getByRole("button", { name: "Mixer" }));
  await fireEvent.click(screen.getByTitle(/^Master effects \(1\)/));
  await fireEvent.click(within(trackPanel()!).getByRole("button", { name: /^Limiter/ }));
  const meter = () => within(trackPanel()!).getByRole("meter", { name: "GR reduction" });
  expect(meter().getAttribute("aria-valuenow")).toBe("0");
  await fireEvent.click(screen.getByRole("button", { name: /^(Play|Stop)$/ }));
  await waitFor(() => expect(tauri.calls("transport_play")).toHaveLength(1));
  // The engine sends a reading on every tick while the song plays.
  await waitFor(async () => {
    await tauri.emit("transport://gain-reduction", [{ place: "master", id: null, effect: 0, band: null, db: 3.25 }]);
    expect(meter().getAttribute("aria-valuenow")).toBe("3.3");
  });
  expect(meter().textContent).toContain("−3.3");
}, 30000);

it("leaves a track effect's value free after its curve is only opened", async () => {
  await startWithSong();
  await fireEvent.click(screen.getByRole("button", { name: /^Open effects for Keys/ }));
  await fireEvent.click(within(trackPanel()!).getByRole("button", { name: /^Low-pass filter,/ }));
  await fireEvent.click(within(trackPanel()!).getByRole("button", { name: "Automate cutoff" }));
  expect(document.querySelector('[data-track-row="1"] svg.cursor-crosshair')).not.toBeNull();
  expect(within(trackPanel()!).getByRole("button", { name: "Automate cutoff" })).toBeTruthy();
  expect(within(trackPanel()!).queryByTitle("A curve sets this value")).toBeNull();
}, 30000);

it("leaves a master effect's value free after its curve is only opened", async () => {
  await startWithSong();
  await fireEvent.click(screen.getByRole("button", { name: "Mixer" }));
  await fireEvent.click(screen.getByTitle(/^Master effects \(1\)/));
  await fireEvent.click(within(trackPanel()!).getByRole("button", { name: /^Limiter,/ }));
  const button = within(trackPanel()!).getAllByRole("button", { name: /^Automate / })[0]!;
  const label = button.getAttribute("aria-label")!;
  await fireEvent.click(button);
  await screen.findByText("Master automation");
  expect(within(trackPanel()!).getByRole("button", { name: label })).toBeTruthy();
  expect(within(trackPanel()!).queryByTitle("A curve sets this value")).toBeNull();
}, 30000);

it("adds a saved chain from the command palette to the track the Track panel shows", async () => {
  const items = new Map([["lovelace-daw:user-effect-chains:v1", JSON.stringify([
    { name: "Vocal", description: "", chain: [{ kind: "reverb", params: [0.4, 0.5, 0.3], enabled: true }] },
  ])]]);
  Object.defineProperty(window, "localStorage", { configurable: true, value: {
    getItem: (key: string) => items.get(key) ?? null,
    setItem: (key: string, value: string) => { items.set(key, value); },
    removeItem: (key: string) => { items.delete(key); },
    clear: () => items.clear(),
  } });
  await startWithSong();
  await fireEvent.click(screen.getByRole("button", { name: /^Open effects for Keys/ }));
  await fireEvent.click(screen.getByRole("button", { name: "Find a command" }));
  const palette = await screen.findByRole("dialog", { name: "Commands" });
  await fireEvent.input(within(palette).getByRole("combobox"), { target: { value: "add chain" } });
  await fireEvent.click(within(palette).getByRole("option", { name: /Add chain: Vocal/ }));
  expect(within(trackPanel()!).getByRole("button", { name: /^Reverb,/ })).toBeTruthy();
}, 30000);

it("undoes with Cmd+Z and redoes with Shift+Cmd+Z while the volume slider has the focus", async () => {
  await startWithSong();
  await fireEvent.click(screen.getByRole("button", { name: /^Open effects for Keys/ }));
  const slider = within(trackPanel()!).getAllByRole("slider", { name: "Volume" })[0] as HTMLInputElement;
  slider.focus();
  for (let i = 1; i <= 5; i++) {
    await fireEvent.keyDown(slider, { key: "ArrowUp" });
    await fireEvent.input(slider, { target: { value: String(1 + i * 0.01) } });
  }
  expect(Number(slider.value)).toBeCloseTo(1.05);
  await fireEvent.keyDown(slider, { key: "z", metaKey: true });
  await waitFor(() => expect(Number((within(trackPanel()!).getAllByRole("slider", { name: "Volume" })[0] as HTMLInputElement).value)).toBeCloseTo(1));
  await fireEvent.keyDown(document.activeElement ?? slider, { key: "z", metaKey: true, shiftKey: true });
  await waitFor(() => expect(Number((within(trackPanel()!).getAllByRole("slider", { name: "Volume" })[0] as HTMLInputElement).value)).toBeCloseTo(1.05));
}, 30000);

it("puts the focus on a new effect's first control after Enter in the effect picker, and keeps it in a value field after Enter", async () => {
  await startWithSong();
  await fireEvent.click(screen.getByRole("button", { name: /^Open effects for Keys/ }));
  const panel = trackPanel()!;
  await fireEvent.click(within(panel).getByRole("button", { name: "+ Add effect" }));
  const search = within(panel).getByRole("textbox", { name: "Filter effects" });
  await fireEvent.input(search, { target: { value: "High-pass" } });
  await fireEvent.keyDown(search, { key: "Enter" });
  await waitFor(() => expect(document.activeElement?.closest("[data-effect-controls]")?.getAttribute("data-effect-controls")).toBe("hpf"));
  const field = panel.querySelector<HTMLInputElement>('[data-effect-controls="hpf"] input[aria-label="cutoff value"]')!;
  field.focus();
  await fireEvent.input(field, { target: { value: "40" } });
  await fireEvent.keyDown(field, { key: "Enter" });
  expect(document.activeElement?.getAttribute("aria-label")).toBe("cutoff value");
}, 30000);
