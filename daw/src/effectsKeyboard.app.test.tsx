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
import { createDefaultEffect } from "./effects";
import { migrateSessionToProject } from "./projectDocument";

Element.prototype.scrollIntoView = vi.fn();
beforeEach(() => tauri.reset());
afterEach(cleanup);

/** A song with one synth track. With `eq`, the track has an EQ. */
async function startWithTrack(eq: boolean) {
  const notes = [{ pitch: 60, start_beats: 0, length_beats: 1, velocity: 100 }];
  const project = migrateSessionToProject({
    bpm: 120, time_signature: [4, 4], instruments: [], patterns: [],
    tracks: [{ id: 1, name: "Keys", instrument: "saw(@pitch)", volume: 1,
      effects: eq ? [createDefaultEffect("equalizer"), { kind: "lpf", params: [2000, 0.4], enabled: true }] : [],
      clips: [{ id: 1, start_bars: 0, length_bars: 4, notes }] }],
  } as unknown as Session);
  tauri.respond("recents_get", ["/projects/keys.lvld"]);
  tauri.respond("open_project", project);
  render(() => <App />);
  await waitFor(() => expect(tauri.calls("open_project")).toHaveLength(1));
  await waitFor(() => expect(tauri.listening("transport://state")).toBe(1), { timeout: 10000 });
  fireEvent.click(await screen.findByRole("button", { name: "Show arrangement" }));
  fireEvent.click(await screen.findByRole("button", { name: "Select track Keys" }));
}

async function runCommand(label: string) {
  fireEvent.keyDown(window, { key: "k", metaKey: true });
  const search = await screen.findByRole("combobox", { name: "Find a command" });
  fireEvent.input(search, { target: { value: label } });
  const option = await screen.findByRole("option", { name: new RegExp(`^${label}`) });
  expect(option.getAttribute("aria-selected")).toBe("true");
  fireEvent.keyDown(search, { key: "Enter" });
  await waitFor(() => expect(screen.queryByRole("combobox", { name: "Find a command" })).toBeNull());
}

const trackPanel = () => screen.getByRole("region", { name: /^Track panel · / });
const focusedLabel = () => document.activeElement?.getAttribute("aria-label");

it("opens the track's first effect from Open effects and puts focus on it", async () => {
  await startWithTrack(true);
  await runCommand("Open effects");
  const row = await within(trackPanel()).findByRole("button", { name: /^EQ,/ });
  await waitFor(() => expect(row.getAttribute("aria-expanded")).toBe("true"));
  await waitFor(() => expect(document.activeElement).toBe(row));
}, 30000);

it("lets the arrow keys move between the EQ's bands, and Enter or Space switch a band", async () => {
  await startWithTrack(true);
  await runCommand("Open effects");
  const bands = await within(trackPanel()).findByRole("tablist", { name: "Bands" });
  const tabs = within(bands).getAllByRole("tab");
  expect(tabs).toHaveLength(7);
  const selected = () => tabs.findIndex((tab) => tab.getAttribute("aria-selected") === "true");
  expect(selected()).toBe(0);
  expect(tabs.filter((tab) => tab.tabIndex === 0)).toEqual([tabs[0]]);

  tabs[0]!.focus();
  fireEvent.keyDown(tabs[0]!, { key: "ArrowRight" });
  fireEvent.keyDown(document.activeElement!, { key: "ArrowRight" });
  expect(selected()).toBe(2);
  expect(document.activeElement).toBe(tabs[2]);
  fireEvent.keyDown(tabs[2]!, { key: "End" });
  expect(selected()).toBe(6);
  fireEvent.keyDown(tabs[6]!, { key: "Home" });
  expect(selected()).toBe(0);

  expect(tabs[0]!.getAttribute("aria-label")).toMatch(/, off$/);
  fireEvent.keyDown(tabs[0]!, { key: "Enter" });
  await waitFor(() => expect(tabs[0]!.getAttribute("aria-label")).toMatch(/, on$/));
  fireEvent.keyDown(tabs[0]!, { key: " " });
  await waitFor(() => expect(tabs[0]!.getAttribute("aria-label")).toMatch(/, off$/));
}, 30000);

it("puts a 40 Hz low cut on the selected track with the keyboard only", async () => {
  await startWithTrack(false);
  await runCommand("Add low cut");
  await waitFor(() => expect(focusedLabel()).toBe("Frequency value"));
  const field = document.activeElement as HTMLInputElement;
  fireEvent.input(field, { target: { value: "40" } });
  fireEvent.keyDown(field, { key: "Enter" });
  await waitFor(() => expect(within(trackPanel()).getByRole("button", { name: "EQ, Low cut 40 Hz" })).toBeTruthy());
}, 30000);

it("offers one Add command per effect", async () => {
  await startWithTrack(false);
  fireEvent.keyDown(window, { key: "k", metaKey: true });
  const search = await screen.findByRole("combobox", { name: "Find a command" });
  for (const label of ["Add EQ", "Add Chorus", "Add Low-pass filter"]) {
    fireEvent.input(search, { target: { value: label } });
    expect(await screen.findByRole("option", { name: new RegExp(`^${label}`) })).toBeTruthy();
  }
}, 30000);
