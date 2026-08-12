import type { JSX } from "solid-js";

interface Props {
  presetName: string;
  trackName: string;
  onAccept: () => void;
  onCancel: () => void;
}

/** The small, explicit commit boundary for Browser sound auditioning. */
export default function PresetAuditionBar(props: Props): JSX.Element {
  return (
    <section
      class="shrink-0 px-3 py-2 border-b border-(--color-border) bg-(--color-accent)/10"
      aria-label="Preset audition"
    >
      <div
        class="min-w-0 text-[11px] text-(--color-text)"
        role="status"
        aria-live="polite"
      >
        <span class="text-(--color-text-muted)">Previewing </span>
        <span class="font-medium">{props.presetName}</span>
        <span class="text-(--color-text-muted)"> on {props.trackName}</span>
      </div>
      <div class="mt-1.5 flex gap-1.5">
        <button
          class="h-7 flex-1 rounded border border-(--color-border) text-[11px] text-(--color-text-dim) hover:bg-(--color-panel-hi) hover:text-(--color-text)"
          onClick={props.onCancel}
          title="cancel preview (Escape)"
        >
          Cancel
        </button>
        <button
          class="h-7 flex-1 rounded bg-(--color-accent) text-[11px] font-medium text-(--color-bg) hover:brightness-110"
          onClick={props.onAccept}
          title="use this sound (Enter)"
        >
          Use sound
        </button>
      </div>
    </section>
  );
}
