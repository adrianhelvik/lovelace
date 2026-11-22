import { createSignal } from "solid-js";

/** One row of a context menu: a clickable item, a divider, a colour-swatch
 *  row, or a button strip (small inline buttons for one-click adjustments
 *  like ±transpose nudges that don't deserve a full menu item each). */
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
    }
  | {
      type: "buttons";
      /** Section heading shown above the button strip. */
      label: string;
      /** Buttons to render in a flex row. Each carries its own onSelect. */
      buttons: ReadonlyArray<{ label: string; title?: string; onSelect: () => void }>;
      /** Optional right-aligned hint shown next to the label (e.g. the
       *  current parameter value). */
      hint?: string;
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

/** Build a button-strip row. */
export function menuButtons(
  label: string,
  buttons: ReadonlyArray<{ label: string; title?: string; onSelect: () => void }>,
  opts?: { hint?: string },
): MenuItem {
  return { type: "buttons", label, buttons, ...opts };
}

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

/** The gap between a button and the menu it opens, in pixels. */
const MENU_GAP = 2;

/** Where a menu opened by `e` stands. A click from Enter or Space, or one a
 *  script sends, has no pointer position and reads 0,0. Then the menu opens
 *  under the element that received the event, along its left edge. */
export function menuPosition(e: MouseEvent): { x: number; y: number } {
  if (e.clientX !== 0 || e.clientY !== 0) return { x: e.clientX, y: e.clientY };
  const anchor = e.currentTarget instanceof Element ? e.currentTarget : e.target instanceof Element ? e.target : null;
  if (!anchor) return { x: e.clientX, y: e.clientY };
  const rect = anchor.getBoundingClientRect();
  return { x: rect.left, y: rect.bottom + MENU_GAP };
}

/** Open a context menu at the mouse position, or under the element that
 *  received the event when it has no mouse position. Call from an
 *  `oncontextmenu` or `onclick` handler. It `preventDefault`s for you so the
 *  browser menu doesn't show. Falsy items are dropped, so
 *  `cond && menuItem(...)` works. */
export function openContextMenu(
  e: MouseEvent,
  items: Array<MenuItem | false | null | undefined>,
): void {
  e.preventDefault();
  e.stopPropagation();
  const tidied = tidy(items);
  if (tidied.length === 0) return;
  setOpenMenu({ ...menuPosition(e), items: tidied });
}

/** Open a context menu at a screen point, such as where an earlier menu
 *  stood. A menu row uses this to open a second menu with its choices. */
export function openContextMenuAt(
  x: number,
  y: number,
  items: Array<MenuItem | false | null | undefined>,
): void {
  const tidied = tidy(items);
  if (tidied.length === 0) return;
  setOpenMenu({ x, y, items: tidied });
}

export function closeContextMenu(): void {
  setOpenMenu(null);
}
