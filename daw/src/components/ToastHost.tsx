import { For, Show } from "solid-js";
import { dismissToast, toastList, type Toast } from "../toasts";

const KIND_CLASS: Record<Toast["kind"], string> = {
  info: "bg-(--color-surface) text-(--color-text) border-(--color-border-strong)",
  success: "bg-(--color-surface) text-(--color-accent-bright) border-(--color-accent)",
  warn: "bg-(--color-surface) text-(--color-warning) border-(--color-warning)/50",
  error: "bg-(--color-surface) text-(--color-danger) border-(--color-danger-border)",
};

/** Where the notices stand: above the bottom edge, or under the transport
 *  bar while a full-height view, such as the mixer, keeps its controls at the
 *  bottom. */
export default function ToastHost(props: { placement?: "top" | "bottom" }) {
  return (
    <div
      class={`fixed ${props.placement === "top" ? "top-20" : "bottom-14"} left-1/2 z-[120] flex -translate-x-1/2 flex-col items-center gap-1.5 pointer-events-none`}
      aria-live="polite"
      role="status"
    >
      <For each={toastList()}>
        {(t) => (
          <Show when={t.action} fallback={<button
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
          </button>}>
            {(action) => (
              <div
                role="group"
                aria-label={t.message}
                class={`pointer-events-auto flex items-center gap-2 pl-3 pr-1 py-1 rounded border shadow-lg text-xs font-mono min-w-[180px] max-w-[420px] ${KIND_CLASS[t.kind]}`}
              >
                <span class="flex-1">{t.message}</span>
                <button
                  type="button"
                  class="px-2 py-0.5 rounded border border-(--color-border-strong) hover:bg-(--color-hover) cursor-pointer"
                  onClick={() => { dismissToast(t.id); action().run(); }}
                >
                  {action().label}
                </button>
                <button
                  type="button"
                  class="px-1.5 py-0.5 opacity-70 hover:opacity-100 cursor-pointer"
                  onClick={() => dismissToast(t.id)}
                  aria-label={`dismiss notification: ${t.message}`}
                  title="dismiss"
                >
                  ×
                </button>
              </div>
            )}
          </Show>
        )}
      </For>
    </div>
  );
}
