import { For, Show, createEffect, onCleanup, type JSX } from "solid-js";
import { Portal } from "solid-js/web";
import { contextMenu, closeContextMenu } from "../contextMenu";

const MENU_WIDTH = 200; // for off-screen flipping; the actual element is min-w

/** Renders the one active context menu (see `../contextMenu`). Mount once near
 *  the app root. Dismisses on outside-click, Escape, scroll, or resize; clamps
 *  itself inside the viewport. */
export default function ContextMenuHost(): JSX.Element {
  let menuEl: HTMLDivElement | undefined;

  createEffect(() => {
    if (!contextMenu()) return;
    // Defer the listeners a tick so the same click/contextmenu event that
    // opened the menu doesn't immediately close it.
    const onPointerDown = (e: PointerEvent) => {
      if (menuEl && e.target instanceof Node && menuEl.contains(e.target)) return;
      // Dismissal consumes the press; it must not also paint/erase a note or
      // start an underlying canvas gesture.
      e.preventDefault();
      e.stopImmediatePropagation();
      closeContextMenu();
    };
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.stopPropagation();
        closeContextMenu();
        return;
      }
      if (!menuEl || !["ArrowDown", "ArrowUp", "Home", "End"].includes(e.key)) return;
      const buttons = [...menuEl.querySelectorAll<HTMLButtonElement>("button:not(:disabled)")];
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
    const onScrollOrResize = () => closeContextMenu();
    const id = setTimeout(() => {
      menuEl?.querySelector<HTMLButtonElement>("button:not(:disabled)")?.focus();
      window.addEventListener("pointerdown", onPointerDown, true);
      window.addEventListener("keydown", onKeyDown, true);
      window.addEventListener("resize", onScrollOrResize);
      window.addEventListener("scroll", onScrollOrResize, true);
    }, 0);
    onCleanup(() => {
      clearTimeout(id);
      window.removeEventListener("pointerdown", onPointerDown, true);
      window.removeEventListener("keydown", onKeyDown, true);
      window.removeEventListener("resize", onScrollOrResize);
      window.removeEventListener("scroll", onScrollOrResize, true);
    });
  });

  return (
    <Show when={contextMenu()}>
      {(m) => {
        // Flip up/left if the menu would overflow. Height isn't known until
        // after layout, so estimate per item type (swatches rows are taller).
        const estHeight = () =>
          m().items.reduce(
            (h, it) =>
              h +
              (it.type === "swatches"
                ? 80
                : it.type === "buttons"
                  ? 56
                  : it.type === "separator"
                    ? 8
                    : 28),
            8,
          );
        const top = () => Math.max(4, Math.min(m().y, window.innerHeight - estHeight() - 4));
        const left = () => Math.max(4, Math.min(m().x, window.innerWidth - MENU_WIDTH - 4));
        return (
          <Portal>
            <div
              ref={menuEl}
              class="fixed z-[100] min-w-[180px] max-h-[calc(100vh-8px)] overflow-y-auto overscroll-contain py-1 rounded-md bg-(--color-surface) border border-(--color-border-strong) shadow-2xl text-xs select-none"
              style={{ top: `${top()}px`, left: `${left()}px` }}
              onContextMenu={(e) => e.preventDefault()}
              role="menu"
              aria-label="Context menu"
            >
              <For each={m().items}>
                {(it) => {
                  if (it.type === "separator")
                    return <div class="my-1 border-t border-(--color-border)" />;
                  if (it.type === "buttons") {
                    const bs = it;
                    return (
                      <div class="px-3 py-1.5">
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
                      <div class="px-3 py-1.5">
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
          </Portal>
        );
      }}
    </Show>
  );
}
