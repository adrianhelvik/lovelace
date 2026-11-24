// Where a floating panel stands next to the control that opens it.

import { createMemo, createSignal, onCleanup, onMount, type Accessor } from "solid-js";

/** A control's box in window coordinates. */
export interface AnchorRect { left: number; top: number; right: number; bottom: number }

export interface Placement { left: number; top: number; maxHeight: number }

/** The gap kept between a popover and the window edge, in pixels. */
const EDGE = 8;

export function anchorOf(element: Element): AnchorRect {
  const rect = element.getBoundingClientRect();
  return { left: rect.left, top: rect.top, right: rect.right, bottom: rect.bottom };
}

/** Where a popover of `size` stands next to `anchor`. It opens below the
 *  control, or above it when only above has room. When neither side has
 *  room, it moves up until it fits in the window. A popover taller than the
 *  window gets `maxHeight` and scrolls inside itself. It also moves left to
 *  stay inside the right edge. */
export function placePopover(
  anchor: AnchorRect,
  size: { width: number; height: number },
  viewport: { width: number; height: number },
  gap = 4,
): Placement {
  const room = Math.max(0, viewport.height - 2 * EDGE);
  const height = Math.min(size.height, room);
  const below = viewport.height - EDGE - (anchor.bottom + gap);
  const above = anchor.top - gap - EDGE;
  const top = height <= below ? anchor.bottom + gap
    : height <= above ? anchor.top - gap - height
    : Math.max(EDGE, viewport.height - EDGE - height);
  const left = Math.max(EDGE, Math.min(anchor.left, viewport.width - size.width - EDGE));
  return { left, top, maxHeight: room };
}

/** The placement of a mounted popover. It measures the popover, and places
 *  it again when the popover or the window changes size. Until it is
 *  measured, it uses `estimate`. */
export function createPopoverPlacement(
  anchor: Accessor<AnchorRect>,
  element: () => HTMLElement | undefined,
  estimate: { width: number; height: number },
): Accessor<Placement> {
  const [size, setSize] = createSignal(estimate);
  const [viewport, setViewport] = createSignal({ width: window.innerWidth, height: window.innerHeight });
  onMount(() => {
    const onResize = () => setViewport({ width: window.innerWidth, height: window.innerHeight });
    window.addEventListener("resize", onResize);
    onCleanup(() => window.removeEventListener("resize", onResize));
    const el = element();
    if (!el) return;
    const measure = () => setSize({ width: el.offsetWidth || estimate.width, height: el.scrollHeight || estimate.height });
    measure();
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(measure);
    observer.observe(el);
    for (const child of Array.from(el.children)) observer.observe(child);
    onCleanup(() => observer.disconnect());
  });
  const placement = createMemo(() => placePopover(anchor(), size(), viewport()));
  return placement;
}
