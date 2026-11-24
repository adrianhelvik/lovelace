import { Show, createEffect, createSignal, on, untrack, type JSX } from "solid-js";

interface Props {
  value: string;
  onCommit: (next: string) => void;
  class?: string;
  placeholder?: string;
  monospace?: boolean;
  fullWidth?: boolean;
  /** When set, render this instead of `value` while not editing. Useful for
   *  long expressions where the editable string is verbose but a short
   *  label reads better (e.g. `🎵 vocals.wav` for a `file(...) -> adsr(...)`
   *  instrument). Editing still operates on `value`. */
  displayLabel?: string;
  /** Each new value opens the field for typing, as a click does. A menu's
   *  Rename item raises it. */
  editRequest?: number;
}

export default function InlineEdit(props: Props): JSX.Element {
  const [editing, setEditing] = createSignal(false);
  // start() sets the draft from the value each time editing begins.
  const [draft, setDraft] = createSignal(untrack(() => props.value));

  function commit() {
    const v = draft().trim();
    if (v && v !== props.value) props.onCommit(v);
    setEditing(false);
  }

  function start() {
    setDraft(props.value);
    setEditing(true);
  }
  createEffect(on(() => props.editRequest, (request) => { if (request) start(); }, { defer: true }));

  return (
    <Show
      when={editing()}
      fallback={
        <span
          class={`${props.class ?? ""} ${props.monospace ? "font-mono" : ""} cursor-text hover:bg-(--color-hover) rounded px-1 py-0.5 -mx-1 truncate inline-block ${props.fullWidth ? "w-full" : ""}`}
          onClick={(e) => {
            e.stopPropagation();
            start();
          }}
          title="click to edit"
        >
          {(props.displayLabel ?? props.value) || (
            <span class="text-(--color-text-muted)">{props.placeholder}</span>
          )}
        </span>
      }
    >
      <input
        class={`${props.class ?? ""} ${props.monospace ? "font-mono" : ""} ${props.fullWidth ? "w-full" : ""} bg-(--color-bg) border border-(--color-accent) rounded px-1 py-0.5 outline-none`}
        ref={(el) => queueMicrotask(() => el.focus())}
        value={draft()}
        placeholder={props.placeholder}
        onInput={(e) => setDraft(e.currentTarget.value)}
        onBlur={commit}
        onKeyDown={(e) => {
          if (e.key === "Enter") commit();
          if (e.key === "Escape") setEditing(false);
          e.stopPropagation();
        }}
        onClick={(e) => e.stopPropagation()}
      />
    </Show>
  );
}
