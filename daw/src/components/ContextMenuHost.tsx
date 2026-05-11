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
      closeContextMenu();
    };
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.stopPropagation();
        closeContextMenu();
      }
    };
    const onScrollOrResize = () => closeContextMenu();
    const id = setTimeout(() => {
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
        // after layout, so estimate from the item count (28px rows + padding).
        const estHeight = () => m().items.length * 28 + 8;
        const top = () => Math.max(4, Math.min(m().y, window.innerHeight - estHeight() - 4));
        const left = () => Math.max(4, Math.min(m().x, window.innerWidth - MENU_WIDTH - 4));
        return (
          <Portal>
            <div
              ref={menuEl}
              class="fixed z-[100] min-w-[180px] py-1 rounded-md bg-(--color-surface) border border-(--color-border-strong) shadow-2xl text-xs select-none"
              style={{ top: `${top()}px`, left: `${left()}px` }}
              onContextMenu={(e) => e.preventDefault()}
            >
              <For each={m().items}>
                {(it) =>
                  it.type === "separator" ? (
                    <div class="my-1 border-t border-(--color-border)" />
                  ) : (
                    <button
                      class="w-full flex items-center gap-4 px-3 py-1 text-left transition-colors"
                      classList={{
                        "text-(--color-text-muted) cursor-default": !!it.disabled,
                        "text-red-300 hover:bg-red-900/40": !it.disabled && !!it.danger,
                        "text-(--color-text) hover:bg-(--color-panel-hi)":
                          !it.disabled && !it.danger,
                      }}
                      disabled={it.disabled}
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
                  )
                }
              </For>
            </div>
          </Portal>
        );
      }}
    </Show>
  );
}
