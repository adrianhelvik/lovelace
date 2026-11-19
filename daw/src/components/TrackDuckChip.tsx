import { Show, createSignal, onCleanup, type JSX } from "solid-js";
import { Portal } from "solid-js/web";
import { closeOnEscape } from "../escapeDismiss";
import { duckChipLabel, duckEndLabel } from "../trackDucks";
import type { Duck, Track } from "../types";
import { formatDb, formatDbNumber, parseDecimal } from "../units";
import DecimalInput from "./DecimalInput";
import UiIcon from "./UiIcon";

const POPOVER_WIDTH = 224;

/** A chip on a track that another track ducks: "ducked by Kick −8 dB". A
 *  click opens a small popover to set the amount, attack and release, and to
 *  remove the duck. */
export default function TrackDuckChip(props: {
  duck: Duck;
  tracks: readonly Track[];
  onChange: (patch: Partial<Pick<Duck, "amount_db" | "attack_ms" | "release_ms">>) => void;
  onRemove: () => void;
  /** Extra classes for the chip, such as a width limit. */
  class?: string;
  /** Let the words wrap onto a second line, for a narrow mixer strip. */
  wrap?: boolean;
  /** Let the duck icon stand for "ducked by" and drop the unit, for a track
   *  header with little room. The accessible name and the tooltip keep the
   *  words. */
  compact?: boolean;
}): JSX.Element {
  const [anchor, setAnchor] = createSignal<{ top: number; left: number } | null>(null);
  let chipRef: HTMLButtonElement | undefined;
  let popoverRef: HTMLDivElement | undefined;
  const trigger = () => duckEndLabel(props.duck.trigger, props.tracks);
  const target = () => duckEndLabel(props.duck.target, props.tracks);
  const label = () => duckChipLabel(props.duck, props.tracks);

  const close = () => setAnchor(null);
  closeOnEscape(close, () => anchor() != null);
  function closeOnOutsidePress(event: PointerEvent) {
    if (anchor() == null || !(event.target instanceof Node)) return;
    if (popoverRef?.contains(event.target) || chipRef?.contains(event.target)) return;
    close();
  }
  window.addEventListener("pointerdown", closeOnOutsidePress, true);
  onCleanup(() => window.removeEventListener("pointerdown", closeOnOutsidePress, true));

  function toggle() {
    if (anchor()) return close();
    const rect = chipRef!.getBoundingClientRect();
    const left = Math.max(8, Math.min(rect.left, window.innerWidth - POPOVER_WIDTH - 8));
    setAnchor({ top: rect.bottom + 4, left });
  }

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
    <>
      <button
        ref={chipRef}
        type="button"
        class={`flex min-w-0 items-center rounded font-mono text-[10px] leading-none text-(--color-warning) bg-(--color-panel) transition-colors hover:bg-(--color-hover) hover:text-(--color-text) focus-visible:outline focus-visible:outline-1 focus-visible:outline-(--color-accent) ${props.class ?? ""}`}
        classList={{ "gap-x-1 px-1": !props.compact, "h-5": !props.wrap, "flex-wrap justify-center py-0.5": !!props.wrap, "gap-x-0.5 px-0.5": !!props.compact }}
        aria-label={`${label()}. Open the duck settings.`}
        aria-expanded={anchor() != null}
        aria-haspopup="dialog"
        title={`While ${trigger()} plays, ${target()} gets ${formatDb(props.duck.amount_db)} quieter. Click to change.`}
        data-track-duck={props.duck.trigger}
        onClick={(event) => {
          event.stopPropagation();
          toggle();
        }}
      >
        {/* The trigger name truncates before "ducked by" and the amount do. */}
        <span class="flex shrink-0 items-center gap-0.5" aria-hidden="true">
          <UiIcon name="duck" size={11} />
          <Show when={!props.compact}>ducked by</Show>
        </span>
        <span class="min-w-0 truncate leading-[14px] text-(--color-text-dim)" aria-hidden="true">{trigger()}</span>
        <span class="shrink-0 tabular" aria-hidden="true">{props.compact ? formatDbNumber(props.duck.amount_db) : formatDb(props.duck.amount_db)}</span>
      </button>
      <Show when={anchor()}>
        {(at) => (
          <Portal>
            <div
              ref={popoverRef}
              role="dialog"
              aria-label={`Duck from ${trigger()}`}
              class="fixed z-50 flex flex-col gap-2 rounded-lg border border-(--color-border-strong) bg-(--color-surface) p-3 text-xs shadow-2xl"
              style={{ top: `${at().top}px`, left: `${at().left}px`, width: `${POPOVER_WIDTH}px` }}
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
                  close();
                  props.onRemove();
                }}
              >
                <UiIcon name="trash" size={12} />
                Remove duck
              </button>
            </div>
          </Portal>
        )}
      </Show>
    </>
  );
}
