// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from "@solidjs/testing-library";
import { afterEach, expect, it, vi } from "vitest";

const tauri = await vi.hoisted(async () => (await import("./testing/fakeTauri")).createFakeTauri());
vi.mock("@tauri-apps/api/core", () => ({ invoke: tauri.invoke, isTauri: () => true }));
vi.mock("@tauri-apps/api/event", () => ({ listen: tauri.listen }));
vi.mock("@tauri-apps/api/window", () => ({ getCurrentWindow: () => tauri.appWindow }));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: vi.fn(() => Promise.resolve(null)), save: vi.fn(() => Promise.resolve(null)), ask: vi.fn(() => Promise.resolve(true)), confirm: vi.fn(() => Promise.resolve(true)), message: vi.fn() }));

import App from "./App";

afterEach(cleanup);

async function startApp() {
  render(() => <App />);
  await waitFor(() => expect(tauri.listening("transport://state")).toBe(1), { timeout: 10000 });
  await screen.findByText("Start with a sound");
}

const exportDialog = () => screen.queryByRole("dialog", { name: "Export audio" });

function closeExport() {
  fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
  expect(exportDialog()).toBeNull();
}

it("opens the export dialog from the phrase canvas with Command-B, the File menu and the command palette", async () => {
  await startApp();
  fireEvent.keyDown(document.body, { key: "b", metaKey: true });
  await waitFor(() => expect(exportDialog()).not.toBeNull());
  closeExport();

  await tauri.emit("menu://action", "export-audio");
  await waitFor(() => expect(exportDialog()).not.toBeNull());
  closeExport();

  fireEvent.keyDown(window, { key: "k", metaKey: true });
  const search = await screen.findByRole("combobox", { name: "Find a command" });
  fireEvent.input(search, { target: { value: "Export audio" } });
  fireEvent.keyDown(search, { key: "Enter" });
  await waitFor(() => expect(exportDialog()).not.toBeNull());
});
