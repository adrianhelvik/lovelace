import { createSignal } from "solid-js";

/** One row of a context menu: either a clickable item or a divider. */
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
  | { type: "separator" };

/** Build a clickable menu item without spelling out `type: "item"` every time. */
export function menuItem(
  label: string,
  onSelect: () => void,
  opts?: { disabled?: boolean; danger?: boolean; hint?: string },
): MenuItem {
  return { type: "item", label, onSelect, ...opts };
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
