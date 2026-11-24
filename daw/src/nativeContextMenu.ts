/**
 * The webview's own right-click menu ("Reload", "Inspect Element") belongs to a
 * web page, not an instrument. Lovelace components that use right-click
 * (erase a note, open a note menu) call `preventDefault()` themselves; any
 * right-click nobody claimed would otherwise fall through to that menu.
 *
 * This listener sits on `window` in the bubbling phase, so it runs after every
 * component handler, and only suppresses the menu when nothing else did. Text
 * fields keep theirs: cut, copy, paste and spelling live there.
 */

function isTextEditing(target: EventTarget | null): boolean {
  if (!(target instanceof Element)) return false;
  const field = target.closest("input, textarea, [contenteditable]:not([contenteditable='false'])");
  if (!field) return false;
  if (field instanceof HTMLInputElement) {
    // Buttons, checkboxes and sliders are inputs too, but have no text to copy.
    return !["button", "checkbox", "radio", "range", "color", "file", "submit", "reset", "image"].includes(field.type);
  }
  return true;
}

export function suppressNativeContextMenu(event: MouseEvent): void {
  if (event.defaultPrevented || isTextEditing(event.target)) return;
  event.preventDefault();
}

/** Installs the guard on `target`. Returns the function that removes it. */
export function listenForUnclaimedContextMenu(target: Window): () => void {
  target.addEventListener("contextmenu", suppressNativeContextMenu);
  return () => target.removeEventListener("contextmenu", suppressNativeContextMenu);
}
