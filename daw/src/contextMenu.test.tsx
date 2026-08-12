// @vitest-environment jsdom
import { fireEvent, render, screen, waitFor } from "@solidjs/testing-library";
import { afterEach, describe, expect, it, vi } from "vitest";

import ContextMenuHost from "./components/ContextMenuHost";
import { closeContextMenu, menuItem, openContextMenu } from "./contextMenu";

afterEach(() => closeContextMenu());

describe("context menu reachability", () => {
  it("keeps long menus scrollable and keyboard navigable", async () => {
    const lastAction = vi.fn();
    const items = Array.from({ length: 40 }, (_, index) =>
      menuItem(`Action ${index + 1}`, index === 39 ? lastAction : () => {}),
    );

    openContextMenu(new MouseEvent("click", { clientX: 12, clientY: 12 }), items);
    render(() => <ContextMenuHost />);

    const menu = screen.getByRole("menu", { name: "Context menu" });
    expect(menu.classList.contains("overflow-y-auto")).toBe(true);
    expect(menu.className).toContain("max-h-[calc(100vh-8px)]");

    const actions = screen.getAllByRole("menuitem");
    await waitFor(() => expect(document.activeElement).toBe(actions[0]));

    await fireEvent.keyDown(window, { key: "End" });
    expect(document.activeElement).toBe(actions[actions.length - 1]);

    await fireEvent.click(actions[actions.length - 1]!);
    expect(lastAction).toHaveBeenCalledOnce();
    expect(screen.queryByRole("menu")).toBeNull();
  });
});
