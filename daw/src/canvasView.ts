import type { CanvasView } from "./components/PhraseCanvas";

const STORAGE_KEY = "lovelace-daw:canvas-views:v1";
const MAX_SAVED_PROJECTS = 24;

export interface CanvasItemBounds { x: number; y: number; width: number; height: number }

function validView(value: unknown): value is CanvasView {
  if (!value || typeof value !== "object") return false;
  const view = value as Partial<CanvasView>;
  return Number.isFinite(view.x) && Number.isFinite(view.y) &&
    typeof view.zoom === "number" && Number.isFinite(view.zoom) && view.zoom >= .1 && view.zoom <= 1.8;
}

/** Keep canvas navigation local to the app, without marking a project as edited. */
export function loadCanvasView(path: string): CanvasView | null {
  try {
    const saved = JSON.parse(window.localStorage.getItem(STORAGE_KEY) ?? "[]") as unknown;
    if (!Array.isArray(saved)) return null;
    const entry: unknown = saved.find((item) => Array.isArray(item) && item[0] === path);
    const view: unknown = Array.isArray(entry) ? entry[1] : undefined;
    return validView(view) ? view : null;
  } catch {
    return null;
  }
}

export function saveCanvasView(path: string, view: CanvasView): void {
  if (!validView(view)) return;
  try {
    const saved = JSON.parse(window.localStorage.getItem(STORAGE_KEY) ?? "[]") as unknown;
    const entries: [string, CanvasView][] = Array.isArray(saved)
      ? saved.filter((item): item is [string, CanvasView] => Array.isArray(item) &&
        typeof item[0] === "string" && item[0] !== path && validView(item[1]))
      : [];
    entries.unshift([path, view]);
    window.localStorage.setItem(STORAGE_KEY, JSON.stringify(entries.slice(0, MAX_SAVED_PROJECTS)));
  } catch {
    // Storage can be unavailable in the web shell or full; the canvas still works.
  }
}

/** Preserve a saved view whenever it sees content; otherwise reveal the nearest item. */
export function boundCanvasView(view: CanvasView, items: readonly CanvasItemBounds[], width: number, height: number): CanvasView {
  const [first] = items;
  if (!validView(view) || width <= 0 || height <= 0 || first === undefined) return view;
  const left = -view.x / view.zoom;
  const top = -view.y / view.zoom;
  const right = left + width / view.zoom;
  const bottom = top + height / view.zoom;
  if (items.some((item) => item.x < right && item.x + item.width > left &&
    item.y < bottom && item.y + item.height > top)) return view;

  const centerX = (left + right) / 2;
  const centerY = (top + bottom) / 2;
  const nearest = items.reduce((best, item) => {
    const dx = centerX - Math.max(item.x, Math.min(centerX, item.x + item.width));
    const dy = centerY - Math.max(item.y, Math.min(centerY, item.y + item.height));
    const distance = dx * dx + dy * dy;
    return distance < best.distance ? { item, distance } : best;
  }, { item: first, distance: Infinity }).item;
  return { ...view, x: width / 2 - (nearest.x + nearest.width / 2) * view.zoom,
    y: height / 2 - (nearest.y + nearest.height / 2) * view.zoom };
}

export interface CanvasSize { width: number; height: number }

/** The first free spot for a new card, starting at the preferred one. When the
 * nearby spots are all covered, the card goes below everything. */
export function freeCardPosition(preferred: { x: number; y: number }, occupied: readonly CanvasItemBounds[], card: CanvasSize, step = { x: 32, y: 24 }): { x: number; y: number } {
  const gap = 12;
  const covered = (candidate: { x: number; y: number }) => occupied.some((item) => candidate.x < item.x + item.width + gap
    && candidate.x + card.width + gap > item.x && candidate.y < item.y + item.height + gap && candidate.y + card.height + gap > item.y);
  let candidate = preferred;
  for (let attempt = 0; attempt < 16; attempt++) {
    if (!covered(candidate)) return candidate;
    candidate = { x: candidate.x + step.x, y: candidate.y + step.y };
  }
  return { x: preferred.x, y: Math.max(...occupied.map((item) => item.y + item.height)) + gap * 2 };
}

/** The view that frames every item, with a margin, at no more than 100 %. */
export function fitCanvasView(items: readonly CanvasItemBounds[], width: number, height: number, margin = 24): CanvasView | null {
  if (items.length === 0 || width <= 0 || height <= 0) return null;
  const left = Math.min(...items.map((item) => item.x));
  const top = Math.min(...items.map((item) => item.y));
  const right = Math.max(...items.map((item) => item.x + item.width));
  const bottom = Math.max(...items.map((item) => item.y + item.height));
  const inner = { width: width - margin * 2, height: height - margin * 2 };
  const zoom = Math.max(.1, Math.min(1, inner.width / (right - left), inner.height / (bottom - top)));
  return {
    zoom,
    x: margin + (inner.width - (right - left) * zoom) / 2 - left * zoom,
    y: margin + (inner.height - (bottom - top) * zoom) / 2 - top * zoom,
  };
}
