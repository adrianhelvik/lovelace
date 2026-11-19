// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from "@solidjs/testing-library";
import { afterEach, expect, it, vi } from "vitest";

const tauri = await vi.hoisted(async () => (await import("./testing/fakeTauri")).createFakeTauri());
vi.mock("@tauri-apps/api/core", () => ({ invoke: tauri.invoke, isTauri: () => true }));
vi.mock("@tauri-apps/api/event", () => ({ listen: tauri.listen }));
vi.mock("@tauri-apps/api/window", () => ({ getCurrentWindow: () => tauri.appWindow }));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: vi.fn(async () => null), save: vi.fn(async () => null), ask: vi.fn(async () => true), confirm: vi.fn(async () => true), message: vi.fn() }));

import App from "./App";

afterEach(cleanup);

async function startApp() {
  render(() => <App />);
  await waitFor(() => expect(tauri.listening("transport://state")).toBe(1), { timeout: 10000 });
  await screen.findByText("Start with a sound");
}

const patch = () => screen.queryByRole("dialog", { name: "Patch canvas" });
const mixer = () => screen.queryByRole("dialog", { name: "Mixer" });

it("opens the patch canvas from the top bar and Shift-P, and closes it with Escape", async () => {
  await startApp();
  const button = screen.getByRole("button", { name: "Patch canvas" });
  await fireEvent.click(button);
  expect(patch()).not.toBeNull();
  expect(button.getAttribute("aria-pressed")).toBe("true");
  await fireEvent.keyDown(document.body, { key: "Escape" });
  expect(patch()).toBeNull();
  await fireEvent.keyDown(window, { key: "P", shiftKey: true });
  expect(patch()).not.toBeNull();
  await fireEvent.keyDown(window, { key: "P", shiftKey: true });
  expect(patch()).toBeNull();
});

it("shows either the mixer or the patch canvas, never both", async () => {
  await startApp();
  await fireEvent.click(screen.getByRole("button", { name: "Patch canvas" }));
  await fireEvent.click(screen.getByRole("button", { name: "Mixer" }));
  expect(mixer()).not.toBeNull();
  expect(patch()).toBeNull();
  await fireEvent.click(screen.getByRole("button", { name: "Patch canvas" }));
  expect(patch()).not.toBeNull();
  expect(mixer()).toBeNull();
});
