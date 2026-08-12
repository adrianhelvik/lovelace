import {
  For,
  createEffect,
  createSignal,
  onCleanup,
  type JSX,
} from "solid-js";

interface Props {
  onAddDrums: () => void;
  onAddAudio: () => void;
  onOpenDsl: () => void;
}

/** Secondary creation intents stay one compact disclosure away without making
 * the recurrent Instrument and Sample buttons surrender their direct path. */
export default function AddIntentMenu(props: Props): JSX.Element {
  const [open, setOpen] = createSignal(false);
  let root: HTMLDivElement | undefined;
  let trigger: HTMLButtonElement | undefined;

  const buttons = () =>
    root
      ? Array.from(root.querySelectorAll<HTMLButtonElement>("[role=menuitem]"))
      : [];

  function openAndFocus() {
    setOpen(true);
    queueMicrotask(() => buttons()[0]?.focus());
  }

  function closeAndFocus() {
    setOpen(false);
    queueMicrotask(() => trigger?.focus());
  }

  function choose(action: () => void) {
    setOpen(false);
    action();
  }

  const choices = [
    {
      label: "Drums",
      detail: "One-bar kick grid",
      action: props.onAddDrums,
    },
    {
      label: "Audio / mic",
      detail: "Armed capture track",
      action: props.onAddAudio,
    },
    {
      label: "Lovelace DSL",
      detail: "Focused source workspace",
      action: props.onOpenDsl,
    },
  ] as const;

  createEffect(() => {
    if (!open()) return;
    const closeOutside = (event: PointerEvent) => {
      if (!root?.contains(event.target as Node)) setOpen(false);
    };
    window.addEventListener("pointerdown", closeOutside);
    onCleanup(() => window.removeEventListener("pointerdown", closeOutside));
  });

  return (
    <div ref={root} class="relative shrink-0">
      <button
        ref={trigger}
        class="min-h-8 rounded border border-(--color-border) bg-(--color-panel) px-2.5 text-[11px] font-medium text-(--color-text-dim) transition-colors hover:border-(--color-border-strong) hover:bg-(--color-panel-hi) hover:text-(--color-text)"
        onClick={() => (open() ? setOpen(false) : openAndFocus())}
        onKeyDown={(event) => {
          if (event.key !== "ArrowDown") return;
          event.preventDefault();
          openAndFocus();
        }}
        aria-expanded={open()}
        aria-haspopup="menu"
      >
        More ▾
      </button>
      {open() && (
        <div
          class="absolute right-0 top-full z-50 mt-1 w-52 overflow-hidden rounded-lg border border-(--color-border-strong) bg-(--color-surface) p-1 shadow-2xl"
          role="menu"
          aria-label="More ways to add"
          onKeyDown={(event) => {
            if (event.key === "Escape") {
              event.preventDefault();
              closeAndFocus();
              return;
            }
            if (event.key !== "ArrowDown" && event.key !== "ArrowUp") return;
            event.preventDefault();
            const items = buttons();
            const current = items.indexOf(
              event.target as HTMLButtonElement,
            );
            const delta = event.key === "ArrowDown" ? 1 : -1;
            items[(current + delta + items.length) % items.length]?.focus();
          }}
        >
          <For each={choices}>
            {(choice) => (
              <button
                class="flex min-h-10 w-full items-center gap-3 rounded px-2.5 py-1.5 text-left hover:bg-(--color-panel-hi)"
                role="menuitem"
                onClick={() => choose(choice.action)}
              >
                <span class="flex-1 text-xs font-medium text-(--color-text)">
                  {choice.label}
                </span>
                <span class="text-[9px] text-(--color-text-muted)">
                  {choice.detail}
                </span>
              </button>
            )}
          </For>
        </div>
      )}
    </div>
  );
}
