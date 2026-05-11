import { createSignal } from "solid-js";

/** One row of a context menu: a clickable item, a divider, or a colour-swatch
 *  row (a small palette rendered inline so a setting like clip colour can be
 *  picked in one click instead of opening a sub-popover). */
export type MenuItem =
  | {
      type: "item";
      label: string;
      /** Run when the row is chosen (the menu closes first). */
      onSelect: () => void;
      /** Greyed-out and unclickable when true. */
      disabled?: boolean;
      /** Renders in the danger colour (e.g. "Delete"). */
      danger?: boolean;
      /** Optional right-aligned hint (a keyboard shortcut, a value, …). */
      hint?: string;
    }
  | { type: "separator" }
  | {
      type: "swatches";
      /** Section heading shown above the colour grid. */
      label: string;
      /** Colours to render as buttons (any CSS colour string). */
      colors: readonly string[];
      /** Currently-selected colour (gets a ring) or `undefined` if the
       *  fallback / clear option is in effect. */
      selected?: string;
      /** Optional "clear" button label (e.g. "Track colour"). When set, a
       *  reset row is rendered that calls `onSelect(undefined)`. */
      clearLabel?: string;
      onSelect: (color: string | undefined) => void;
    };

/** Build a clickable menu item without spelling out `type: "item"` every time. */
export function menuItem(
  label: string,
  onSelect: () => void,
  opts?: { disabled?: boolean; danger?: boolean; hint?: string },
): MenuItem {
  return { type: "item", label, onSelect, ...opts };
}

/** Build a colour-swatch row. */
export function menuSwatches(
  label: string,
  colors: readonly string[],
  selected: string | undefined,
  onSelect: (color: string | undefined) => void,
  opts?: { clearLabel?: string },
): MenuItem {
  return { type: "swatches", label, colors, selected, onSelect, ...opts };
}

export const menuSeparator: MenuItem = { type: "separator" };

interface OpenMenu {
  x: number;
  y: number;
  items: MenuItem[];
}

const [openMenu, setOpenMenu] = createSignal<OpenMenu | null>(null);

/** The currently open context menu (or `null`). Read by `<ContextMenuHost>`. */
export const contextMenu = openMenu;

/** Drop falsy entries and leading/trailing/duplicate separators, so callers
 *  can build item lists with conditional `cond && menuItem(...)` entries
 *  without worrying about stray dividers. */
function tidy(items: Array<MenuItem | false | null | undefined>): MenuItem[] {
  const out: MenuItem[] = [];
  for (const it of items) {
    if (!it) continue;
    if (it.type === "separator") {
      if (out.length === 0 || out[out.length - 1]!.type === "separator") continue;
    }
    out.push(it);
  }
  while (out.length > 0 && out[out.length - 1]!.type === "separator") out.pop();
  return out;
}

/** Open a context menu at the mouse position. Call from an `oncontextmenu`
 *  handler; it `preventDefault`s for you so the browser menu doesn't show.
 *  Falsy items are dropped, so `cond && menuItem(...)` works. */
export function openContextMenu(
  e: MouseEvent,
  items: Array<MenuItem | false | null | undefined>,
): void {
  e.preventDefault();
  e.stopPropagation();
  const tidied = tidy(items);
  if (tidied.length === 0) return;
  setOpenMenu({ x: e.clientX, y: e.clientY, items: tidied });
}

export function closeContextMenu(): void {
  setOpenMenu(null);
}
