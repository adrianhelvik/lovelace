import { Show, onCleanup, type JSX } from "solid-js";
import { Portal } from "solid-js/web";
import { closeOnEscape } from "../escapeDismiss";
import { createPopoverPlacement, type AnchorRect } from "../popoverPlacement";
import { duckEndLabel, duckTriggerLabel, type PadsOf } from "../trackDucks";
import type { Duck, Track } from "../types";
import { parseDecimal } from "../units";
import DecimalInput from "./DecimalInput";
import UiIcon from "./UiIcon";

export const DUCK_POPOVER_WIDTH = 224;

/** The settings of one duck in a small floating panel: the amount, the attack
 *  and the release, and a button that removes the duck. Escape or a press
 *  outside the panel and outside `keepOpenFor` closes it. */
export default function DuckPopover(props: {
  duck: Duck;
  tracks: readonly Track[];
  /** The pads of each track's kit, to name a pad the duck listens to. */
  padsOf?: PadsOf;
  /** The box of the control that opened the panel. The panel opens below
   *  it, or above it, and always whole inside the window. */
  anchor: AnchorRect;
  onChange: (patch: Partial<Pick<Duck, "amount_db" | "attack_ms" | "release_ms">>) => void;
  onRemove: () => void;
  onClose: () => void;
  /** An element whose presses leave the panel open, such as the chip that
   *  opened it and closes it again on its own click. */
  keepOpenFor?: () => Element | undefined;
}): JSX.Element {
  let popoverRef: HTMLDivElement | undefined;
  const place = createPopoverPlacement(() => props.anchor, () => popoverRef, { width: DUCK_POPOVER_WIDTH, height: 220 });
  const trigger = () => duckTriggerLabel(props.duck, props.tracks, props.padsOf);
  const target = () => duckEndLabel(props.duck.target, props.tracks);

  closeOnEscape(() => props.onClose());
  function closeOnOutsidePress(event: PointerEvent) {
    if (!(event.target instanceof Node)) return;
    if (popoverRef?.contains(event.target) || props.keepOpenFor?.()?.contains(event.target)) return;
    props.onClose();
  }
  window.addEventListener("pointerdown", closeOnOutsidePress, true);
  onCleanup(() => window.removeEventListener("pointerdown", closeOnOutsidePress, true));

  /** Commits a field. An empty attack or release falls back to the
   *  engine's own default. */
  const commit = (key: "amount_db" | "attack_ms" | "release_ms", text: string) => {
    const value = parseDecimal(text);
    if (key === "amount_db") {
      if (Number.isFinite(value)) props.onChange({ amount_db: value });
      return;
    }
    if (text.trim() === "") props.onChange({ [key]: undefined });
    else if (Number.isFinite(value) && value >= 0) props.onChange({ [key]: value });
  };

  const field = (title: string, unit: string, key: "amount_db" | "attack_ms" | "release_ms", step: string, min?: string) => (
    <label class="flex items-center gap-2 font-mono text-(--color-text-dim)">
      <span class="w-14">{title}</span>
      <DecimalInput
        step={step}
        min={min}
        class="w-16 bg-(--color-panel) border border-(--color-border) rounded px-1 text-right tabular text-(--color-text)"
        aria-label={`${title} of the duck from ${trigger()}, in ${unit}`}
        value={props.duck[key] ?? ""}
        placeholder={key === "amount_db" ? undefined : "auto"}
        onChange={(event) => commit(key, event.currentTarget.value)}
      />
      <span>{unit}</span>
    </label>
  );

  return (
    <Portal>
      <div
        ref={popoverRef}
        role="dialog"
        aria-label={`Duck from ${trigger()}`}
        class="fixed z-50 flex flex-col gap-2 overflow-y-auto rounded-lg border border-(--color-border-strong) bg-(--color-surface) p-3 text-xs shadow-2xl"
        style={{ top: `${place().top}px`, left: `${place().left}px`, "max-height": `${place().maxHeight}px`, width: `${DUCK_POPOVER_WIDTH}px` }}
        onClick={(event) => event.stopPropagation()}
      >
        <p class="text-[11px] leading-snug text-(--color-text)">
          While <strong>{trigger()}</strong> plays, <strong>{target()}</strong> gets quieter.
        </p>
        {field("Amount", "dB", "amount_db", "0.5")}
        {field("Attack", "ms", "attack_ms", "1", "0")}
        {field("Release", "ms", "release_ms", "10", "0")}
        <Show when={props.duck.attack_ms == null || props.duck.release_ms == null}>
          <p class="text-[10px] text-(--color-text-muted)">An empty time uses the engine's own.</p>
        </Show>
        <button
          type="button"
          class="mt-1 flex h-7 items-center justify-center gap-1.5 rounded border border-(--color-border) text-[11px] text-(--color-text-muted) transition-colors hover:border-(--color-danger-border) hover:text-(--color-danger)"
          onClick={() => {
            props.onClose();
            props.onRemove();
          }}
        >
          <UiIcon name="trash" size={12} />
          Remove duck
        </button>
      </div>
    </Portal>
  );
}
