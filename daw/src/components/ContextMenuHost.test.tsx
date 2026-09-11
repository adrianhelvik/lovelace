// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@solidjs/testing-library";
import { afterEach, expect, it, vi } from "vitest";
import ContextMenuHost from "./ContextMenuHost";
import { closeContextMenu, contextMenu, menuItem, openContextMenu } from "../contextMenu";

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
