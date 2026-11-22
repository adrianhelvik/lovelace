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
beforeEach(() => tauri.reset());
afterEach(cleanup);

async function startEmpty() {
  const project = migrateSessionToProject({ bpm: 120, time_signature: [4, 4], instruments: [], patterns: [], tracks: [] } as unknown as Session);
  tauri.respond("recents_get", ["/projects/empty.lvld"]);
  tauri.respond("open_project", project);
  render(() => <App />);
  await waitFor(() => expect(tauri.calls("open_project")).toHaveLength(1));
  await waitFor(() => expect(tauri.listening("transport://state")).toBe(1), { timeout: 10000 });
}

const rowNames = () => screen.queryAllByRole("group", { name: / steps$/ }).map((g) => g.getAttribute("aria-label"));
const step = (pad: string, index: number) =>
  within(screen.getByRole("group", { name: `${pad} steps` })).getAllByRole("button", { name: /^Step / })[index]!;
/** ⌘Z with the focus in the Track panel, which keeps the panel and the
 *  editor open. */
const undo = () => fireEvent.keyDown(document.activeElement ?? document.body, { key: "z", metaKey: true });

it("makes a kit from the picker, writes a beat on its rows and edits its pads, each step undoable", async () => {
  await startEmpty();
  await fireEvent.click(await screen.findByRole("button", { name: "Choose a sound" }));
  await fireEvent.click(await screen.findByRole("button", { name: /^Drum kit\b/ }));
  await fireEvent.click(await screen.findByRole("button", { name: "Start a phrase with Drum kit" }));
  await waitFor(() => expect(rowNames()).toEqual(["Kick steps", "Snare steps", "Clap steps", "Closed hat steps", "Open hat steps"]));
  // The editor takes clicks once it has opened.
  await new Promise((r) => setTimeout(r, 1000));

  await fireEvent.click(step("Kick", 0));
  await waitFor(() => expect(step("Kick", 0).getAttribute("aria-pressed")).toBe("true"));
  await fireEvent.click(step("Closed hat", 2));
  await waitFor(() => expect(step("Closed hat", 2).getAttribute("aria-pressed")).toBe("true"));
  expect(step("Kick", 0).getAttribute("aria-pressed")).toBe("true");

  await fireEvent.click(screen.getByRole("button", { name: "Open sound Drum kit" }));
  const pads = await screen.findByRole("list", { name: "Pads" });
  await fireEvent.click(within(pads).getByRole("button", { name: "Remove Open hat" }));
  await waitFor(() => expect(rowNames()).not.toContain("Open hat steps"));
  expect(screen.getByRole("region", { name: /^Track panel/ }).contains(document.activeElement)).toBe(true);

  await undo();
  await waitFor(() => expect(rowNames()).toContain("Open hat steps"));
  expect(step("Closed hat", 2).getAttribute("aria-pressed")).toBe("true");

  await fireEvent.change(within(pads).getByRole("textbox", { name: "Name of the pad on D#2" }), { target: { value: "Rim" } });
  await waitFor(() => expect(rowNames()).toContain("Rim steps"));
  await undo();
  await waitFor(() => expect(rowNames()).toContain("Clap steps"));
}, 30000);
