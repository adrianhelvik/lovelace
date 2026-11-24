import { formatBars } from "../units";
import { For, Show, type JSX } from "solid-js";
import { closeOnEscape } from "../escapeDismiss";
import { patternNameTaken, type UserPattern } from "../patterns";
import { confirmAction, enterText } from "../choiceDialog";
import { asHandler } from "../asHandler";

interface Props {
  patterns: UserPattern[];
  onClose: () => void;
  onRename: (oldName: string, newName: string) => void;
  onRemove: (name: string) => void;
  /** Apply the pattern to the *current* clip selection in the App. Closes the
   *  modal on apply so the user can see the result. The App handles the
   *  resize confirmation. */
  onApply: (pattern: UserPattern) => void;
}

function timeAgo(ts: number): string {
  const diff = Date.now() - ts;
  const m = Math.round(diff / 60_000);
  if (m < 1) return "just now";
  if (m < 60) return `${m}m ago`;
  const h = Math.round(m / 60);
  if (h < 24) return `${h}h ago`;
  const d = Math.round(h / 24);
  return `${d}d ago`;
}

/** A modal listing every saved user pattern with rename / delete / apply
 *  actions. Backed by the same store the inline clip-menu items use. */
export default function PatternManager(props: Props): JSX.Element {
  closeOnEscape(() => props.onClose());

  return (
    <div
      class="absolute inset-0 z-50 flex items-start justify-center bg-(--color-scrim) backdrop-blur-sm px-4 pb-4 pt-[min(8vh,72px)]"
      onClick={() => props.onClose()}
      role="dialog"
      aria-modal="true"
      aria-labelledby="pattern-manager-title"
    >
      <div
        class="w-full max-w-[600px] max-h-[80vh] flex flex-col bg-(--color-surface) rounded-lg border border-(--color-border-strong) shadow-2xl overflow-hidden"
        onClick={(e) => e.stopPropagation()}
      >
        <header class="flex items-center px-5 py-3 border-b border-(--color-border) shrink-0">
          <h2 id="pattern-manager-title" class="text-sm font-semibold">Saved phrases</h2>
          <span class="ml-2 text-xs text-(--color-text-muted) font-mono">
            {props.patterns.length} saved
          </span>
          <button
            class="ml-auto chip-button hover:chip-button-hover"
            onClick={() => props.onClose()}
            aria-label="Close saved phrases (Esc)"
          >
            Close
          </button>
        </header>
        <div class="flex-1 overflow-y-auto">
          <Show
            when={props.patterns.length > 0}
            fallback={
              <div class="px-5 py-6 text-xs text-(--color-text-muted)">
                No saved phrases yet. To save one, right-click a clip and choose
                "Save as phrase…".
              </div>
            }
          >
            <For each={props.patterns}>
              {(p) => (
                <div class="flex items-center gap-3 px-5 py-2 border-b border-(--color-border)">
                  <div class="flex-1 min-w-0">
                    <div class="text-xs text-(--color-text) font-medium truncate">
                      {p.name}
                    </div>
                    <div class="text-[10px] text-(--color-text-muted) font-mono tabular">
                      {formatBars(p.length_bars)} ·{" "}
                      {p.notes.length} note{p.notes.length === 1 ? "" : "s"} ·{" "}
                      {timeAgo(p.saved_at)}
                    </div>
                  </div>
                  <button
                    class="chip-button hover:chip-button-hover text-[10px]"
                    onClick={() => props.onApply(p)}
                    title="Put these notes into the selected clips"
                  >
                    Apply
                  </button>
                  <button
                    class="chip-button hover:chip-button-hover text-[10px]"
                    onClick={asHandler(async () => {
                      const next = await enterText({ title: "Rename saved phrase", label: "Name", value: p.name, submitLabel: "Rename", validate: (value) => value.trim() ? patternNameTaken(props.patterns, value, p.name) : "Enter a name." });
                      if (next != null && next.trim() !== "" && next.trim() !== p.name) {
                        props.onRename(p.name, next.trim());
                      }
                    })}
                  >
                    Rename
                  </button>
                  <button
                    class="chip-button hover:chip-button-hover text-[10px] hover:bg-(--color-danger-tint) hover:text-(--color-danger)"
                    onClick={asHandler(async () => {
                      if (await confirmAction({ title: `Delete the saved phrase "${p.name}"?`, message: "You can't undo this.", confirmLabel: "Delete" })) props.onRemove(p.name);
                    })}
                  >
                    Delete
                  </button>
                </div>
              )}
            </For>
          </Show>
        </div>
      </div>
    </div>
  );
}
