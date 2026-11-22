// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@solidjs/testing-library";
import { createSignal } from "solid-js";
import { afterEach, expect, it, vi } from "vitest";
import RightDock, { type DockTab } from "./RightDock";
import { rightDockLayout } from "../windowLayout";

afterEach(cleanup);

function mount(start: DockTab = "track", windowWidth = 1400) {
  const [tab, setTab] = createSignal<DockTab>(start);
  const close = vi.fn();
  render(() => <RightDock tab={tab()} onTab={setTab} onClose={close} track={<p>Track part</p>} mix={<p>Mix part</p>}
    layout={rightDockLayout(windowWidth)} />);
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

it("sits beside the song at the width the layout gives", () => {
  mount("track", 1100);
  const dock = screen.getByRole("complementary", { name: "Right dock" });
  expect(dock.style.width).toBe("330px");
  expect(dock.classList.contains("h-full")).toBe(true);
});

it("sits under the song, full width, in a window narrower than the desktop minimum", () => {
  mount("track", 860);
  const dock = screen.getByRole("complementary", { name: "Right dock" });
  expect(dock.style.width).toBe("");
  expect(dock.classList.contains("w-full")).toBe(true);
});
