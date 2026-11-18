// @vitest-environment jsdom
import { Show, createSignal } from "solid-js";
import { fireEvent, render, screen, within } from "@solidjs/testing-library";
import { describe, expect, it, vi } from "vitest";
import ShortcutsOverlay from "./ShortcutsOverlay";

describe("keyboard shortcut guide", () => {
  it("finds shortcuts by action or key and filters by workspace", async () => {
    const view = render(() => <ShortcutsOverlay onClose={() => {}} />);
    const search = screen.getByRole("searchbox", { name: "Search shortcuts" });

    expect(document.activeElement).toBe(search);
    await fireEvent.input(search, { target: { value: "quantize" } });
    expect(screen.getByText(/Quantize the selected clips/)).toBeTruthy();
    expect(screen.getByText(/Quantize the selection/)).toBeTruthy();

    await fireEvent.click(screen.getByRole("button", { name: "Piano roll" }));
    expect(screen.queryByText(/Quantize the selected clips/)).toBeNull();
    expect(screen.getByText(/Quantize the selection/)).toBeTruthy();

    await fireEvent.input(search, { target: { value: "Shift-Space" } });
    expect(screen.getByText("No shortcuts match. Try a different action or key.")).toBeTruthy();
    await fireEvent.click(screen.getByRole("button", { name: "Clear search and filter" }));
    expect((search as HTMLInputElement).value).toBe("");
    expect(screen.getByRole("button", { name: "All" }).getAttribute("aria-pressed")).toBe("true");
    expect(within(screen.getByRole("dialog")).getByText("Shift-Space")).toBeTruthy();
    view.unmount();
  });

  it("keeps DAW shortcuts out of the guide and restores focus on close", async () => {
    const globalKey = vi.fn();
    window.addEventListener("keydown", globalKey);
    const [open, setOpen] = createSignal(false);
    const view = render(() => <>
      <button onClick={() => setOpen(true)}>Help</button>
      <Show when={open()}><ShortcutsOverlay onClose={() => setOpen(false)} /></Show>
    </>);
    const trigger = screen.getByRole("button", { name: "Help" });
    trigger.focus();
    await fireEvent.click(trigger);
    const search = screen.getByRole("searchbox", { name: "Search shortcuts" });
    await fireEvent.keyDown(search, { key: " " });
    expect(globalKey).not.toHaveBeenCalled();
    await fireEvent.keyDown(search, { key: "Escape" });
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(document.activeElement).toBe(trigger);
    window.removeEventListener("keydown", globalKey);
    view.unmount();
  });
});
