import { createEffect, onCleanup } from "solid-js";

/**
 * Escape for overlays and popovers.
 *
 * Every open overlay pushes a layer. Escape closes the newest layer and calls
 * `preventDefault()`, so the workspace Escape shortcuts in App (which skip a
 * key with `defaultPrevented`) do not also stop playback.
 *
 * The listener sits on `document` in the bubbling phase. A control inside the
 * overlay (a text field, a slider drag) handles Escape first and can keep it
 * with `stopPropagation()`. The workspace listener on `window` runs last.
 */
interface EscapeLayer { close: () => void }

const layers: EscapeLayer[] = [];

function closeNewestLayer(event: KeyboardEvent) {
  if (event.key !== "Escape" || event.defaultPrevented) return;
  const newest = layers[layers.length - 1];
  if (!newest) return;
  event.preventDefault();
  newest.close();
}

/** Opens a layer. Returns the function that removes it. */
export function pushEscapeLayer(close: () => void): () => void {
  const layer: EscapeLayer = { close };
  layers.push(layer);
  if (layers.length === 1) document.addEventListener("keydown", closeNewestLayer);
  return () => {
    const index = layers.indexOf(layer);
    if (index >= 0) layers.splice(index, 1);
    if (layers.length === 0) document.removeEventListener("keydown", closeNewestLayer);
  };
}

/** Closes this component's overlay on Escape while `isOpen()` is true. */
export function closeOnEscape(close: () => void, isOpen: () => boolean = () => true): void {
  createEffect(() => {
    if (!isOpen()) return;
    onCleanup(pushEscapeLayer(close));
  });
}
