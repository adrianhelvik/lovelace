// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from "@solidjs/testing-library";
import { afterEach, describe, expect, it, vi } from "vitest";

import ContextMenuHost from "./components/ContextMenuHost";
import { closeContextMenu, contextMenu, menuItem, menuSeparator, menuSubmenu, openContextMenu, placeMenu, placeSubmenu } from "./contextMenu";

afterEach(() => { closeContextMenu(); cleanup(); });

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

describe("focus after a menu", () => {
  it("goes back to the button that opened the menu when Escape closes it", async () => {
    render(() => <><button onClick={(event) => openContextMenu(event, [menuItem("One", () => {}), menuItem("Two", () => {})])}>Open</button><ContextMenuHost /></>);
    const opener = screen.getByRole("button", { name: "Open" });
    opener.focus();
    await fireEvent.click(opener);
    const first = await screen.findByRole("menuitem", { name: "One" });
    await waitFor(() => expect(document.activeElement).toBe(first));
    await fireEvent.keyDown(window, { key: "Escape" });
    expect(screen.queryByRole("menu")).toBeNull();
    expect(document.activeElement).toBe(opener);
  });
});

describe("menu position", () => {
  function buttonAt(rect: { left: number; top: number; width: number; height: number }) {
    const button = document.createElement("button");
    button.getBoundingClientRect = () => DOMRect.fromRect({ x: rect.left, y: rect.top, width: rect.width, height: rect.height });
    document.body.append(button);
    return button;
  }

  it("opens a menu under its button when the click comes from the keyboard", () => {
    const button = buttonAt({ left: 300, top: 200, width: 60, height: 20 });
    button.addEventListener("click", (e) => openContextMenu(e, [menuItem("New bus", () => {})]));
    button.click();
    expect(contextMenu()).toMatchObject({ x: 300, y: 222 });
    button.remove();
  });

  it("opens a menu at the pointer when the click has a pointer position", () => {
    const button = buttonAt({ left: 300, top: 200, width: 60, height: 20 });
    button.addEventListener("click", (e) => openContextMenu(e, [menuItem("New bus", () => {})]));
    button.dispatchEvent(new MouseEvent("click", { clientX: 320, clientY: 210, bubbles: true }));
    expect(contextMenu()).toMatchObject({ x: 320, y: 210 });
    button.remove();
  });
});

describe("menu placement", () => {
  const viewport = { width: 1440, height: 900 };

  it("keeps a menu inside the window", () => {
    expect(placeMenu({ x: 1400, y: 800 }, { width: 200, height: 300 }, viewport)).toEqual({ left: 1236, top: 596 });
  });

  it("starts a menu taller than the window at the top edge", () => {
    expect(placeMenu({ x: 200, y: 400 }, { width: 480, height: 1470 }, viewport).top).toBe(4);
  });

  it("opens a submenu to the right of its menu, or to the left when the right has no room", () => {
    expect(placeSubmenu({ left: 200, right: 400, top: 100 }, { width: 200, height: 100 }, viewport)).toEqual({ left: 400, top: 100 });
    expect(placeSubmenu({ left: 1100, right: 1300, top: 100 }, { width: 200, height: 100 }, viewport)).toEqual({ left: 900, top: 100 });
  });

  it("drops a submenu with no rows", () => {
    expect(menuSubmenu("Clips", [false, menuSeparator])).toBe(false);
  });
});
