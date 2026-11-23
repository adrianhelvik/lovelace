// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor, within } from "@solidjs/testing-library";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { EffectSpec, Session } from "./types";

const tauri = await vi.hoisted(async () => (await import("./testing/fakeTauri")).createFakeTauri());
vi.mock("@tauri-apps/api/core", () => ({ invoke: tauri.invoke, isTauri: () => true }));
vi.mock("@tauri-apps/api/event", () => ({ listen: tauri.listen }));
vi.mock("@tauri-apps/api/window", () => ({ getCurrentWindow: () => tauri.appWindow }));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: vi.fn(async () => null), save: vi.fn(async () => null), ask: vi.fn(async () => true), confirm: vi.fn(async () => true), message: vi.fn() }));

import App from "./App";
import { contextMenu } from "./contextMenu";
import { migrateSessionToProject } from "./projectDocument";

Element.prototype.scrollIntoView = vi.fn();
beforeEach(() => tauri.reset());
afterEach(cleanup);

/** A song with a low-pass filter on a synth track, and a kick track to follow. */
async function startWithFilter() {
  const notes = [{ pitch: 60, start_beats: 0, length_beats: 1, velocity: 100 }];
  const project = migrateSessionToProject({
    bpm: 120, time_signature: [4, 4], instruments: [], patterns: [],
    tracks: [
      { id: 1, name: "Keys", instrument: "saw(@pitch) -> adsr(0.01, 0.1, 0.8, 0.2)", volume: 1,
        effects: [{ kind: "lpf", params: [2000, 0.4, 12], enabled: true }],
        clips: [{ id: 1, start_bars: 0, length_bars: 4, notes }] },
      { id: 2, name: "Kick", instrument: "sine(@pitch) -> adsr(0.001, 0.1, 0, 0.1)", volume: 1, clips: [] },
    ],
    buses: [{ id: 1, name: "Drums", inputs: [2], effects: [] }],
  } as unknown as Session);
  tauri.respond("recents_get", ["/projects/keys.lvld"]);
  tauri.respond("open_project", project);
  render(() => <App />);
  await waitFor(() => expect(tauri.calls("open_project")).toHaveLength(1));
  await waitFor(() => expect(tauri.listening("transport://state")).toBe(1), { timeout: 10000 });
  await fireEvent.click(await screen.findByRole("button", { name: "Show arrangement" }));
  await fireEvent.click(await screen.findByRole("button", { name: /^Open effects for Keys/ }));
  await fireEvent.click(within(panel()).getByRole("button", { name: /^Low-pass filter,/ }));
}

const panel = () => screen.getByRole("region", { name: /^Track panel · / });
const cutoffRow = () => panel().querySelector<HTMLElement>("[data-value-row=cutoff]")!;
const band = () => cutoffRow().querySelector<HTMLElement>("[data-mod-range]");
const choose = (name: string, value: string) => fireEvent.change(within(panel()).getByRole("combobox", { name }), { target: { value } });
async function typeInto(name: string, value: string) {
  const field = within(panel()).getByRole("spinbutton", { name });
  await fireEvent.focus(field);
  await fireEvent.input(field, { target: { value } });
  await fireEvent.keyDown(field, { key: "Enter" });
}

/** The filter the app plays, from its latest `transport_play`. */
function playedFilter(): EffectSpec {
  const calls = tauri.calls("transport_play");
  const session = (calls[calls.length - 1]![1] as { session: Session }).session;
  return session.tracks[0]!.effects![0]!;
}

it("adds an LFO to a cutoff from its button, shows the range it moves over, and plays it", async () => {
  await startWithFilter();
  expect(band()).toBeNull();
  await fireEvent.click(within(panel()).getByRole("button", { name: "Add modulator to cutoff" }));

  // A quarter note, sine, one octave each way from 2000 Hz.
  expect(within(panel()).getByRole("group", { name: "LFO on cutoff" })).toBeTruthy();
  expect((within(panel()).getByRole("combobox", { name: "Rate" }) as HTMLSelectElement).selectedOptions[0]!.textContent).toBe("1/4");
  expect((within(panel()).getByRole("combobox", { name: "Shape" }) as HTMLSelectElement).value).toBe("sine");
  expect(band()!.getAttribute("title")).toBe("Moves from 1000 Hz to 4000 Hz");
  expect(panel().querySelector("[data-effect-picture=frequency] [data-mod-swing]")).not.toBeNull();
  expect(within(panel()).getByRole("button", { name: "Hide modulators of cutoff" }).getAttribute("aria-expanded")).toBe("true");

  await fireEvent.click(screen.getByRole("button", { name: /^(Play|Stop)$/ }));
  await waitFor(() => expect(tauri.calls("transport_play").length).toBeGreaterThan(0));
  expect(playedFilter().modulators).toEqual([
    { source: { kind: "lfo", rate: { beats: 1 }, shape: "sine", phase: 0, free: false }, targets: [{ param: 0, amount: 1 }] },
  ]);

  // While the song plays, a mark shows the cutoff the filter plays at.
  // The engine sends a reading on every tick while the song plays.
  await waitFor(async () => {
    await tauri.emit("transport://modulation", [{ place: "track", id: 1, effect: 0, param: 0, value: 3000 }]);
    expect(cutoffRow().querySelector("[data-mod-live]")).not.toBeNull();
  });
}, 30000);

it("changes the source and the amount, and each change is one undo step", async () => {
  await startWithFilter();
  await fireEvent.click(within(panel()).getByRole("button", { name: "Add modulator to cutoff" }));

  await typeInto("Amount value", "2");
  expect(band()!.getAttribute("title")).toBe("Moves from 500 Hz to 8000 Hz");

  await choose("Source", "steps");
  expect(within(panel()).getByRole("group", { name: "Steps on cutoff" })).toBeTruthy();
  expect(within(panel()).getAllByRole("slider", { name: /^Step \d+$/ })).toHaveLength(4);
  const values = within(panel()).getByRole("textbox", { name: "Step values" });
  await fireEvent.focus(values);
  await fireEvent.input(values, { target: { value: "1 0.5 0 -0.5 -1 0" } });
  await fireEvent.keyDown(values, { key: "Enter" });
  expect(within(panel()).getAllByRole("slider", { name: /^Step \d+$/ })).toHaveLength(6);

  await choose("Source", "follow");
  expect((within(panel()).getByRole("combobox", { name: "Follows" }) as HTMLSelectElement).selectedOptions[0]!.textContent).toBe("Kick");
  // A follower moves the cutoff one way: up to two octaves with the kick's level.
  expect(band()!.getAttribute("title")).toBe("Moves from 2000 Hz to 8000 Hz");
  await choose("Follows", "bus:Drums");
  expect((within(panel()).getByRole("combobox", { name: "Follows" }) as HTMLSelectElement).selectedOptions[0]!.textContent).toBe("Bus Drums");

  await fireEvent.keyDown(document.body, { key: "z", metaKey: true });
  await waitFor(() => expect((within(panel()).getByRole("combobox", { name: "Follows" }) as HTMLSelectElement).selectedOptions[0]!.textContent).toBe("Kick"));
  await fireEvent.keyDown(document.body, { key: "z", metaKey: true });
  await waitFor(() => expect(within(panel()).getByRole("group", { name: "Steps on cutoff" })).toBeTruthy());
  expect(within(panel()).getAllByRole("slider", { name: /^Step \d+$/ })).toHaveLength(6);
}, 30000);

it("points one modulator at the resonance too, and removes it", async () => {
  await startWithFilter();
  await fireEvent.click(within(panel()).getByRole("button", { name: "Add modulator to cutoff" }));
  await choose("Also move", "1");
  expect(within(panel()).getByRole("group", { name: "LFO on cutoff and resonance" })).toBeTruthy();
  expect(within(panel()).getByRole("spinbutton", { name: "Amount on resonance value" })).toBeTruthy();
  const resonance = panel().querySelector<HTMLElement>("[data-value-row=resonance] [data-mod-range]")!;
  expect(resonance.getAttribute("title")).toBe("Moves from 0.15 to 0.65");

  await fireEvent.click(within(panel()).getByRole("button", { name: "Remove modulator" }));
  expect(band()).toBeNull();
  expect(panel().querySelector("[data-mod-range]")).toBeNull();
  expect(within(panel()).getByRole("button", { name: "Add modulator to cutoff" })).toBeTruthy();
}, 30000);

it("offers Add modulator in a value's right-click menu, and no modulator for a choice", async () => {
  await startWithFilter();
  await fireEvent.contextMenu(within(cutoffRow()).getByRole("slider", { name: "cutoff slider" }));
  const items = contextMenu()!.items;
  const add = items.find((item) => item.type === "item" && item.label === "Add modulator");
  expect(add).toBeTruthy();
  (add as { onSelect: () => void }).onSelect();
  await waitFor(() => expect(band()).not.toBeNull());
  expect(within(panel()).queryByRole("button", { name: /modulator.* slope$/ })).toBeNull();
}, 30000);
