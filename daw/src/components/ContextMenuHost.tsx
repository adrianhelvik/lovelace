import { For, Show, createEffect, createMemo, createSignal, onCleanup, onMount, untrack, type JSX } from "solid-js";
import { Portal } from "solid-js/web";
import { contextMenu, closeContextMenu, placeMenu, placeSubmenu, type MenuItem } from "../contextMenu";

/** Width used to place a menu before it has been measured. */
const MENU_WIDTH = 200;

/** Height used to place a menu before it has been measured. Swatch rows are
 *  taller than plain rows. */
function estimateHeight(items: readonly MenuItem[]): number {
  return items.reduce(
    (h, it) => h + (it.type === "swatches" ? 80 : it.type === "buttons" ? 56 : it.type === "separator" ? 8 : 32),
    8,
  );
}

function viewport() {
  return { width: window.innerWidth, height: window.innerHeight };
}

/** Renders the one active context menu (see `../contextMenu`). Mount once near
 *  the app root. The menu closes on an outside click, on Escape, when the page
 *  scrolls under it, and when the window resizes. It stays inside the window
 *  and scrolls inside itself when it is taller than the window. A submenu row
 *  opens its menu beside it on hover, on click, or on the right arrow key. */
export default function ContextMenuHost(): JSX.Element {
  let rootEl: HTMLDivElement | undefined;
  /** Each open submenu closes the ones deeper than it. */
  const [openPath, setOpenPath] = createSignal<number[]>([]);

  createEffect(() => {
    if (!contextMenu()) return;
    setOpenPath([]);
    const insideMenu = (target: EventTarget | null) =>
      !!rootEl && target instanceof Node && rootEl.contains(target);
    // Defer the listeners a tick so the same click/contextmenu event that
    // opened the menu doesn't immediately close it.
    const onPointerDown = (e: PointerEvent) => {
      if (insideMenu(e.target)) return;
      // Dismissal consumes the press; it must not also paint/erase a note or
      // start an underlying canvas gesture.
      e.preventDefault();
      e.stopImmediatePropagation();
      closeContextMenu();
    };
    const panelOf = (el: Element | null) => el?.closest<HTMLElement>("[data-menu-depth]") ?? null;
    const onKeyDown = (e: KeyboardEvent) => {
      const active = document.activeElement instanceof HTMLElement ? document.activeElement : null;
      const panel = insideMenu(active) ? panelOf(active) : null;
      const depth = Number(panel?.dataset.menuDepth ?? 0);
      if (e.key === "Escape") {
        e.stopPropagation();
        e.preventDefault();
        // Escape closes the innermost open menu only.
        const path = openPath();
        if (path.length > 0) {
          setOpenPath(path.slice(0, -1));
          focusSubmenuRow(path.length - 1);
          return;
        }
        const opener = contextMenu()?.opener;
        closeContextMenu();
        if (opener?.isConnected) opener.focus({ preventScroll: true });
        return;
      }
      if (e.key === "ArrowLeft" && depth > 0) {
        e.preventDefault();
        setOpenPath(openPath().slice(0, depth - 1));
        focusSubmenuRow(depth - 1);
        return;
      }
      if (e.key === "ArrowRight" && active?.dataset.submenuIndex != null) {
        e.preventDefault();
        setOpenPath([...openPath().slice(0, depth), Number(active.dataset.submenuIndex)]);
        queueMicrotask(() => focusFirst(depth + 1));
        return;
      }
      const target = panel ?? rootEl?.querySelector<HTMLElement>('[data-menu-depth="0"]');
      if (!target || !["ArrowDown", "ArrowUp", "Home", "End"].includes(e.key)) return;
      const buttons = [...target.querySelectorAll<HTMLButtonElement>("button:not(:disabled)")].filter(
        (b) => panelOf(b) === target,
      );
      if (buttons.length === 0) return;
      e.preventDefault();
      const current = buttons.indexOf(document.activeElement as HTMLButtonElement);
      const next = e.key === "Home"
        ? 0
        : e.key === "End"
          ? buttons.length - 1
          : e.key === "ArrowDown"
            ? (current + 1 + buttons.length) % buttons.length
            : (current - 1 + buttons.length) % buttons.length;
      buttons[next]?.focus();
    };
    // A scroll inside the menu moves its own rows. Only a scroll of the page
    // under the menu leaves it pointing at the wrong place.
    const onScroll = (e: Event) => {
      if (insideMenu(e.target)) return;
      closeContextMenu();
    };
    const onResize = () => closeContextMenu();
    const id = setTimeout(() => {
      focusFirst(0);
      window.addEventListener("pointerdown", onPointerDown, true);
      window.addEventListener("keydown", onKeyDown, true);
      window.addEventListener("resize", onResize);
      window.addEventListener("scroll", onScroll, true);
    }, 0);
    onCleanup(() => {
      clearTimeout(id);
      window.removeEventListener("pointerdown", onPointerDown, true);
      window.removeEventListener("keydown", onKeyDown, true);
      window.removeEventListener("resize", onResize);
      window.removeEventListener("scroll", onScroll, true);
    });
  });

  function focusFirst(depth: number) {
    rootEl
      ?.querySelector<HTMLElement>(`[data-menu-depth="${depth}"]`)
      ?.querySelector<HTMLButtonElement>("button:not(:disabled)")
      ?.focus();
  }

  function focusSubmenuRow(depth: number) {
    const index = openPath()[depth];
    rootEl
      ?.querySelector<HTMLElement>(`[data-menu-depth="${depth}"]`)
      ?.querySelector<HTMLButtonElement>(`[data-submenu-index="${index}"]`)
      ?.focus();
  }

  return (
    <Show when={contextMenu()}>
      {(m) => (
        <Portal>
          <div ref={rootEl}>
            <MenuPanel
              items={m().items}
              depth={0}
              place={(size) => placeMenu({ x: m().x, y: m().y }, size, viewport())}
              openPath={openPath}
              setOpenPath={setOpenPath}
            />
          </div>
        </Portal>
      )}
    </Show>
  );
}

function MenuPanel(props: {
  items: MenuItem[];
  depth: number;
  place: (size: { width: number; height: number }) => { left: number; top: number };
  openPath: () => number[];
  setOpenPath: (path: number[]) => void;
}): JSX.Element {
  let panelEl: HTMLDivElement | undefined;
  // A first guess from the items; onMount measures the real size.
  const [size, setSize] = createSignal({ width: MENU_WIDTH, height: untrack(() => estimateHeight(props.items)) });
  const position = () => props.place(size());
  onMount(() => {
    // Place again with the real size once the panel has been laid out.
    const rect = panelEl?.getBoundingClientRect();
    if (rect && rect.height > 0) setSize({ width: rect.width, height: rect.height });
  });
  const openIndex = () => props.openPath()[props.depth];
  const openSubmenuIndex = createMemo(() => {
    const index = openIndex();
    return index != null && props.items[index]?.type === "submenu" ? index : undefined;
  });
  const openSubmenu = (index: number) => {
    if (openIndex() === index && props.openPath().length === props.depth + 1) return;
    props.setOpenPath([...props.openPath().slice(0, props.depth), index]);
  };
  const closeDeeper = () => {
    if (props.openPath().length > props.depth) props.setOpenPath(props.openPath().slice(0, props.depth));
  };
  const submenuRows = new Map<number, HTMLButtonElement>();

  return (
    <>
      <div
        ref={panelEl}
        data-menu-depth={props.depth}
        class="fixed z-[100] min-w-[180px] max-h-[calc(100vh-8px)] overflow-y-auto overscroll-contain py-1 rounded-md bg-(--color-surface) border border-(--color-border-strong) shadow-2xl text-xs select-none"
        style={{ top: `${position().top}px`, left: `${position().left}px` }}
        onContextMenu={(e) => e.preventDefault()}
        onScroll={closeDeeper}
        role="menu"
        aria-label={props.depth === 0 ? "Context menu" : "Submenu"}
      >
        <For each={props.items}>
          {(it, index) => {
            if (it.type === "separator")
              return <div class="my-1 border-t border-(--color-border)" onPointerEnter={closeDeeper} />;
            if (it.type === "submenu") {
              return (
                <button
                  ref={(el) => submenuRows.set(index(), el)}
                  class="w-full min-h-8 flex items-center gap-4 px-3 py-1.5 text-left transition-colors text-(--color-text) hover:bg-(--color-panel-hi)"
                  classList={{ "bg-(--color-panel-hi)": openIndex() === index() }}
                  role="menuitem"
                  aria-haspopup="menu"
                  aria-expanded={openIndex() === index()}
                  data-submenu-index={index()}
                  onPointerEnter={() => openSubmenu(index())}
                  onClick={() => openSubmenu(index())}
                >
                  <span class="flex-1">{it.label}</span>
                  <Show when={it.hint}>
                    <span class="text-[10px] text-(--color-text-muted) font-mono">{it.hint}</span>
                  </Show>
                  <span aria-hidden="true" class="text-(--color-text-muted)">▸</span>
                </button>
              );
            }
            if (it.type === "buttons") {
              const bs = it;
              return (
                <div class="px-3 py-1.5" onPointerEnter={closeDeeper}>
                  <div class="flex items-center gap-2 mb-1">
                    <span class="text-[10px] uppercase tracking-wider text-(--color-text-muted)">
                      {bs.label}
                    </span>
                    <Show when={bs.hint}>
                      <span class="ml-auto text-[10px] text-(--color-text-muted) font-mono">
                        {bs.hint}
                      </span>
                    </Show>
                  </div>
                  <div class="flex gap-1 flex-wrap">
                    <For each={bs.buttons}>
                      {(b) => (
                        <button
                          class="min-w-7 min-h-7 text-[10px] font-mono px-2 py-1 rounded bg-(--color-panel) hover:bg-(--color-panel-hi) text-(--color-text-muted) hover:text-(--color-text)"
                          onClick={() => {
                            closeContextMenu();
                            b.onSelect();
                          }}
                          title={b.title}
                          role="menuitem"
                        >
                          {b.label}
                        </button>
                      )}
                    </For>
                  </div>
                </div>
              );
            }
            if (it.type === "swatches") {
              // Narrow once so the closures below don't keep re-narrowing.
              const sw = it;
              return (
                <div class="px-3 py-1.5" onPointerEnter={closeDeeper}>
                  <div class="text-[10px] uppercase tracking-wider text-(--color-text-muted) mb-1">
                    {sw.label}
                  </div>
                  <div class="grid grid-cols-8 gap-1">
                    <For each={sw.colors}>
                      {(c) => (
                        <button
                          class="w-6 h-6 rounded-sm border border-black/30"
                          classList={{
                            "ring-2 ring-(--color-text)": sw.selected === c,
                          }}
                          style={{ "background-color": c }}
                          onClick={() => {
                            closeContextMenu();
                            sw.onSelect(c);
                          }}
                          title={c}
                          role="menuitem"
                        />
                      )}
                    </For>
                  </div>
                  <Show when={sw.clearLabel}>
                    <button
                      class="mt-1.5 w-full min-h-8 text-[10px] font-mono px-2 py-1 rounded bg-(--color-panel) hover:bg-(--color-panel-hi) text-(--color-text-muted) hover:text-(--color-text)"
                      classList={{
                        "ring-1 ring-(--color-text)": sw.selected == null,
                      }}
                      onClick={() => {
                        closeContextMenu();
                        sw.onSelect(undefined);
                      }}
                      role="menuitem"
                    >
                      {sw.clearLabel}
                    </button>
                  </Show>
                </div>
              );
            }
            return (
              <button
                class="w-full min-h-8 flex items-center gap-4 px-3 py-1.5 text-left transition-colors"
                classList={{
                  "text-(--color-text-muted) cursor-default": !!it.disabled,
                  "text-(--color-danger) hover:bg-(--color-danger-tint)": !it.disabled && !!it.danger,
                  "text-(--color-text) hover:bg-(--color-panel-hi)":
                    !it.disabled && !it.danger,
                }}
                disabled={it.disabled}
                role="menuitem"
                onPointerEnter={closeDeeper}
                onClick={() => {
                  closeContextMenu();
                  it.onSelect();
                }}
              >
                <span class="flex-1">{it.label}</span>
                <Show when={it.hint}>
                  <span class="text-[10px] text-(--color-text-muted) font-mono">
                    {it.hint}
                  </span>
                </Show>
              </button>
            );
          }}
        </For>
      </div>
      {/* A list of at most one index, so the open submenu mounts once per
          index. `Show` would treat index 0 as false. */}
      <For each={openSubmenuIndex() === undefined ? [] : [openSubmenuIndex()!]}>
        {(index) => {
          const sub = props.items[index] as Extract<MenuItem, { type: "submenu" }>;
          return (
            <MenuPanel
              items={sub.items}
              depth={props.depth + 1}
              place={(size) => {
                const row = submenuRows.get(index)?.getBoundingClientRect();
                const panel = panelEl?.getBoundingClientRect();
                return placeSubmenu(
                  { left: panel?.left ?? 0, right: panel?.right ?? MENU_WIDTH, top: (row?.top ?? 0) - 4 },
                  size,
                  viewport(),
                );
              }}
              openPath={props.openPath}
              setOpenPath={props.setOpenPath}
            />
          );
        }}
      </For>
    </>
  );
}
