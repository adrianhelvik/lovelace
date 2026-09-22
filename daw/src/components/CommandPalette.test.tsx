// @vitest-environment jsdom
import { Show, createSignal } from "solid-js";
import { fireEvent, render, screen } from "@solidjs/testing-library";
import { describe, expect, it, vi } from "vitest";
import CommandPalette, { filterCommands, type Command } from "./CommandPalette";

describe("workspace commands", () => {
  it("finds musical intent and excludes unavailable actions", () => {
    const commands: Command[] = [
      { id: "motion", label: "Shape motion", group: "Selection", keywords: "vibrato filter automation", run: () => {} },
      { id: "notes", label: "Delete notes", group: "Selection", disabled: true, run: () => {} },
    ];
    expect(filterCommands(commands, "vibrato").map((c) => c.id)).toEqual(["motion"]);
    expect(filterCommands(commands, "automation filter").map((c) => c.id)).toEqual(["motion"]);
    expect(filterCommands(commands, "delete")).toEqual([]);
  });

  it("puts direct action matches ahead of keyword and group matches", () => {
    const commands: Command[] = [
      { id: "keyword", label: "Add instrument", group: "Create", keywords: "play notes", run: () => {} },
      { id: "group", label: "Save project", group: "Playback", run: () => {} },
      { id: "exact", label: "Play", group: "Transport", shortcut: "Space", run: () => {} },
      { id: "prefix", label: "Play from start", group: "Transport", run: () => {} },
    ];

    expect(filterCommands(commands, "play").map((command) => command.id)).toEqual(["exact", "prefix", "keyword", "group"]);
    expect(filterCommands(commands, "space").map((command) => command.id)).toEqual(["exact"]);
  });

  it("searches, navigates and executes exactly one command without reaching DAW shortcuts", async () => {
    const first = vi.fn();
    const second = vi.fn();
    const close = vi.fn();
    const globalKey = vi.fn();
    window.addEventListener("keydown", globalKey);
    const view = render(() => <CommandPalette commands={[
      { id: "vibrato", label: "Shape motion", group: "Selection", keywords: "automation", run: first },
      { id: "loop", label: "Loop selection", group: "Selection", run: second },
    ]} onClose={close} />);
    const input = screen.getByRole("combobox", { name: "Find a command" });
    expect(document.activeElement).toBe(input);
    await fireEvent.keyDown(input, { key: "ArrowDown" });
    await fireEvent.keyDown(input, { key: "Enter" });
    expect(second).toHaveBeenCalledOnce();
    expect(first).not.toHaveBeenCalled();
    expect(close).toHaveBeenCalledOnce();
    expect(globalKey).not.toHaveBeenCalled();
    window.removeEventListener("keydown", globalKey);
    view.unmount();
  });

  it("restores focus on Escape and supports an empty result without executing", async () => {
    const action = vi.fn();
    const [open, setOpen] = createSignal(false);
    render(() => <><button onClick={() => setOpen(true)}>Commands</button><Show when={open()}><CommandPalette commands={[
      { id: "sound", label: "Choose sound", group: "Selection", run: action },
    ]} onClose={() => setOpen(false)} /></Show></>);
    const trigger = screen.getByRole("button", { name: "Commands" });
    trigger.focus();
    await fireEvent.click(trigger);
    const input = screen.getByRole("combobox");
    await fireEvent.input(input, { target: { value: "no such action" } });
    expect(screen.getByText("No matching commands")).toBeTruthy();
    await fireEvent.keyDown(input, { key: "Enter" });
    expect(action).not.toHaveBeenCalled();
    await fireEvent.keyDown(input, { key: "Escape" });
    expect(screen.queryByRole("dialog", { name: "Commands" })).toBeNull();
    expect(document.activeElement).toBe(trigger);
  });
});
