// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@solidjs/testing-library";
import { afterEach, expect, it, vi } from "vitest";
import ContextMenuHost from "./ContextMenuHost";
import { closeContextMenu, contextMenu, menuItem, menuSubmenu, openContextMenu } from "../contextMenu";

afterEach(() => { closeContextMenu(); cleanup(); vi.useRealTimers(); });

it("consumes a menu dismissal before the underlying canvas can handle the press", () => {
  vi.useFakeTimers();
  const paint = vi.fn();
  render(() => <><div data-testid="canvas" onPointerDown={paint} /><ContextMenuHost /></>);
  openContextMenu(new MouseEvent("contextmenu", { clientX: 20, clientY: 20 }), [menuItem("Edit", () => {})]);
  vi.runOnlyPendingTimers();
  fireEvent.pointerDown(screen.getByTestId("canvas"), { button: 0 });
  expect(contextMenu()).toBeNull();
  expect(paint).not.toHaveBeenCalled();
  fireEvent.pointerDown(screen.getByTestId("canvas"), { button: 0 });
  expect(paint).toHaveBeenCalledOnce();
});

it("stays open when the menu scrolls inside itself", () => {
  vi.useFakeTimers();
  render(() => <ContextMenuHost />);
  openContextMenu(new MouseEvent("contextmenu", { clientX: 20, clientY: 20 }), [menuItem("Edit", () => {})]);
  vi.runOnlyPendingTimers();
  fireEvent.scroll(screen.getByRole("menu", { name: "Context menu" }));
  expect(contextMenu()).not.toBeNull();
});

it("closes when the page scrolls under the menu", () => {
  vi.useFakeTimers();
  render(() => <><div data-testid="lanes" /><ContextMenuHost /></>);
  openContextMenu(new MouseEvent("contextmenu", { clientX: 20, clientY: 20 }), [menuItem("Edit", () => {})]);
  vi.runOnlyPendingTimers();
  fireEvent.scroll(screen.getByTestId("lanes"));
  expect(contextMenu()).toBeNull();
});

it("opens a submenu beside its row and runs the chosen row", () => {
  vi.useFakeTimers();
  const remove = vi.fn();
  render(() => <ContextMenuHost />);
  openContextMenu(new MouseEvent("contextmenu", { clientX: 20, clientY: 20 }), [
    menuItem("Rename…", () => {}),
    menuSubmenu("Clips", [menuItem("Clear 2 clips", remove)]),
  ]);
  vi.runOnlyPendingTimers();
  expect(screen.queryByRole("menuitem", { name: "Clear 2 clips" })).toBeNull();
  fireEvent.click(screen.getByRole("menuitem", { name: /Clips/ }));
  fireEvent.click(screen.getByRole("menuitem", { name: "Clear 2 clips" }));
  expect(remove).toHaveBeenCalledOnce();
  expect(contextMenu()).toBeNull();
});

it("opens a submenu with the right arrow and closes only the submenu on Escape", () => {
  vi.useFakeTimers();
  render(() => <ContextMenuHost />);
  openContextMenu(new MouseEvent("contextmenu", { clientX: 20, clientY: 20 }), [
    menuSubmenu("Clips", [menuItem("Clear 2 clips", () => {})]),
  ]);
  vi.runOnlyPendingTimers();
  const row = screen.getByRole("menuitem", { name: /Clips/ });
  expect(document.activeElement).toBe(row);
  fireEvent.keyDown(window, { key: "ArrowRight" });
  expect(screen.getByRole("menu", { name: "Submenu" })).not.toBeNull();
  fireEvent.keyDown(window, { key: "Escape" });
  expect(screen.queryByRole("menu", { name: "Submenu" })).toBeNull();
  expect(contextMenu()).not.toBeNull();
  expect(document.activeElement).toBe(row);
  fireEvent.keyDown(window, { key: "Escape" });
  expect(contextMenu()).toBeNull();
});
