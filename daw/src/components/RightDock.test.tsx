// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@solidjs/testing-library";
import { createSignal } from "solid-js";
import { afterEach, expect, it, vi } from "vitest";
import RightDock, { type DockTab } from "./RightDock";

afterEach(cleanup);

function mount(start: DockTab = "track") {
  const [tab, setTab] = createSignal<DockTab>(start);
  const close = vi.fn();
  render(() => <RightDock tab={tab()} onTab={setTab} onClose={close} track={<p>Track part</p>} mix={<p>Mix part</p>} />);
  return { tab, close };
}

const panel = (name: string) => document.getElementById(`right-dock-${name}`)!;

it("shows only the chosen tab's panel and keeps the other one mounted", async () => {
  const { tab } = mount();
  expect(screen.getByRole("tab", { name: "Track" }).getAttribute("aria-selected")).toBe("true");
  expect(panel("track").classList.contains("hidden")).toBe(false);
  expect(panel("mix").classList.contains("hidden")).toBe(true);
  expect(screen.getByText("Mix part")).toBeTruthy();
  await fireEvent.click(screen.getByRole("tab", { name: "Mix check" }));
  expect(tab()).toBe("mix");
  expect(panel("track").classList.contains("hidden")).toBe(true);
  expect(panel("mix").classList.contains("hidden")).toBe(false);
});

it("closes the whole dock from its close button", async () => {
  const { close } = mount("mix");
  await fireEvent.click(screen.getByRole("button", { name: "Close the right dock" }));
  expect(close).toHaveBeenCalledOnce();
});
