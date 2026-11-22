// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@solidjs/testing-library";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { ComponentProps } from "solid-js";
import Header from "./Header";
import { closeContextMenu, contextMenu } from "../contextMenu";

afterEach(() => { cleanup(); closeContextMenu(); });

function renderHeader(overrides: Partial<ComponentProps<typeof Header>> = {}) {
  const callbacks = {
    onNew: vi.fn(), onOpen: vi.fn(), onSave: vi.fn(), onSaveAs: vi.fn(),
    onBounce: vi.fn(), onExportStems: vi.fn(), onExportMidi: vi.fn(),
    onShowShortcuts: vi.fn(), onShowProjectInfo: vi.fn(), onShowSections: vi.fn(),
    onShowBuses: vi.fn(), onShowGraphSynths: vi.fn(), onShowPreserved: vi.fn(),
    onOpenRecent: vi.fn(), onToggleMixer: vi.fn(), onToggleBrowser: vi.fn(),
    onToggleSource: vi.fn(), onShowCommands: vi.fn(), onOpenDemo: vi.fn(),
  };
  const props: ComponentProps<typeof Header> = {
    projectName: "Night Drive", hasGraphSynths: false, hasPreserved: false,
    recents: [], mixerOpen: false, browserOpen: false, sourceOpen: false,
    ...callbacks, ...overrides,
  };
  render(() => <Header {...props} />);
  return callbacks;
}

describe("Header", () => {
  it("keeps the project name visible and actions icon-only", async () => {
    const callbacks = renderHeader({ isDirty: true });

    expect(screen.getByRole("banner").className).toContain("h-9");
    expect(screen.getByText("Night Drive")).not.toBeNull();
    expect(screen.getByLabelText("Unsaved changes")).not.toBeNull();
    expect(screen.queryByText("Sounds")).toBeNull();
    expect(screen.queryByText("Mixer")).toBeNull();

    await fireEvent.click(screen.getByRole("button", { name: "Sounds" }));
    await fireEvent.click(screen.getByRole("button", { name: "Mixer" }));
    await fireEvent.click(screen.getByRole("button", { name: "Find a command" }));
    await fireEvent.click(screen.getByRole("button", { name: /Project details/ }));

    expect(callbacks.onToggleBrowser).toHaveBeenCalledOnce();
    expect(callbacks.onToggleMixer).toHaveBeenCalledOnce();
    expect(callbacks.onShowCommands).toHaveBeenCalledOnce();
    expect(callbacks.onShowProjectInfo).toHaveBeenCalledOnce();
  });

  it("offers the demo song in the Project menu", async () => {
    const callbacks = renderHeader();
    await fireEvent.click(screen.getByRole("button", { name: "Project menu" }));
    const demo = contextMenu()!.items.find((item) => item.type === "item" && item.label === "Open demo song");
    if (demo?.type !== "item") throw new Error("Open demo song is missing from the Project menu");
    demo.onSelect();
    expect(callbacks.onOpenDemo).toHaveBeenCalledOnce();
  });
});
