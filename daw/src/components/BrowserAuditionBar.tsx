import type { JSX } from "solid-js";
import UiIcon from "./UiIcon";

interface Props {
  itemName: string;
  trackName: string;
  message?: string;
  acceptLabel: string;
  onAccept: () => void;
  onCancel: () => void;
}

/** Explicit commit boundary shared by Browser sounds, effects, and patterns. */
export default function BrowserAuditionBar(props: Props): JSX.Element {
  return (
    <section
      class="shrink-0 flex items-center gap-2 px-3 py-1.5 border-b border-(--color-border) bg-(--color-accent)/10"
      aria-label="Browser audition"
    >
      <div
        class="min-w-0 flex-1 truncate text-[11px] text-(--color-text)"
        role="status"
        aria-live="polite"
      >
        <span class="sr-only">
          {props.message ?? "Previewing "}
        </span>
        <span class="font-medium">{props.itemName}</span>
        <span class="sr-only"> on {props.trackName}</span>
      </div>
      <div class="flex gap-1">
        <button
          class="h-7 w-7 flex items-center justify-center rounded text-(--color-text-dim) hover:bg-(--color-panel-hi) hover:text-(--color-text)"
          onClick={() => props.onCancel()}
          title="cancel preview (Escape)"
          aria-label="Cancel preview"
        >
          <UiIcon name="close" size={14} />
        </button>
        <button
          class="h-7 w-7 flex items-center justify-center rounded bg-(--color-accent) text-(--color-bg) hover:brightness-110"
          onClick={() => props.onAccept()}
          title={`${props.acceptLabel} · Enter`}
          aria-label={props.acceptLabel}
        >
          <UiIcon name="chevronRight" size={15} />
        </button>
      </div>
    </section>
  );
}
