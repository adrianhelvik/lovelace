// Escape during a drag puts the dragged thing back and ends the drag.
//
// While a pointer button is held, Escape sends a `pointercancel` to the
// element that took the press. Each drag already ends on `pointercancel`.
// Then the document goes back to how it was at the press, which also undoes
// a drag that saved its change when it ended. Escape then does nothing else,
// so it does not also close the panel under the drag.

const ESCAPE_CANCEL = "lovelaceEscapeCancel";

/** True for the `pointercancel` that Escape sends. A drag whose change does
 *  not live in the document, such as a preview, can check it. */
export function isEscapeCancel(event: Event): boolean {
  return (event as Event & { [ESCAPE_CANCEL]?: boolean })[ESCAPE_CANCEL] === true;
}

/** Listen on `win` for presses and Escape. `mark` keeps the document at the
 *  press, and `revert` puts it back. Returns a function that stops it. */
export function listenForEscapeDuringDrags<Mark>(
  win: Window,
  document: { mark: () => Mark; revert: (mark: Mark) => void },
): () => void {
  let press: { target: EventTarget | null; pointerId: number; mark: Mark } | null = null;
  const down = (event: PointerEvent) => {
    if (event.button !== 0) return;
    press = { target: event.target, pointerId: event.pointerId, mark: document.mark() };
  };
  const up = (event: PointerEvent) => {
    if (isEscapeCancel(event) || event.pointerId !== press?.pointerId) return;
    press = null;
  };
  const key = (event: KeyboardEvent) => {
    if (event.key !== "Escape" || !press) return;
    const held = press;
    press = null;
    event.preventDefault();
    event.stopImmediatePropagation();
    const cancel = typeof PointerEvent === "function"
      ? new PointerEvent("pointercancel", { bubbles: true })
      : new MouseEvent("pointercancel", { bubbles: true });
    Object.defineProperty(cancel, "pointerId", { value: held.pointerId });
    Object.defineProperty(cancel, ESCAPE_CANCEL, { value: true });
    const element = held.target instanceof Element && held.target.isConnected ? held.target : null;
    (element ?? win).dispatchEvent(cancel);
    if (element?.hasPointerCapture?.(held.pointerId)) element.releasePointerCapture(held.pointerId);
    document.revert(held.mark);
  };
  win.addEventListener("pointerdown", down, true);
  win.addEventListener("pointerup", up, true);
  win.addEventListener("pointercancel", up, true);
  win.addEventListener("keydown", key, true);
  return () => {
    win.removeEventListener("pointerdown", down, true);
    win.removeEventListener("pointerup", up, true);
    win.removeEventListener("pointercancel", up, true);
    win.removeEventListener("keydown", key, true);
  };
}
