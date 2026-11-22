import { For, Show } from "solid-js";
import { dismissToast, toastList, type Toast } from "../toasts";

const KIND_CLASS: Record<Toast["kind"], string> = {
  info: "bg-(--color-surface) text-(--color-text) border-(--color-border-strong)",
  success: "bg-(--color-surface) text-(--color-accent-bright) border-(--color-accent)",
  warn: "bg-(--color-surface) text-(--color-warning) border-(--color-warning)/50",
  error: "bg-(--color-surface) text-(--color-danger) border-(--color-danger-border)",
};

export default function ToastHost() {
  return (
    <div
      class="fixed bottom-14 left-1/2 z-[120] flex -translate-x-1/2 flex-col items-center gap-1.5 pointer-events-none"
      aria-live="polite"
      role="status"
    >
      <For each={toastList()}>
        {(t) => (
          <button
            type="button"
            class={`pointer-events-auto px-3 py-1.5 rounded border shadow-lg text-xs font-mono min-w-[180px] max-w-[420px] text-left cursor-default hover:brightness-110 transition-opacity ${KIND_CLASS[t.kind]}`}
            onClick={() => dismissToast(t.id)}
            title="click to dismiss"
            aria-label={`dismiss notification: ${t.message}`}
          >
            {t.message}
            <Show when={t.count > 1}>
              <span class="ml-2 opacity-70" aria-label={`shown ${t.count} times`}>×{t.count}</span>
            </Show>
          </button>
        )}
      </For>
    </div>
  );
}
