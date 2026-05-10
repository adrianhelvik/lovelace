import { createSignal, type JSX } from "solid-js";

interface Props {
  value: string;
  onCommit: (next: string) => void;
  class?: string;
  placeholder?: string;
  monospace?: boolean;
  fullWidth?: boolean;
}

export default function InlineEdit(props: Props): JSX.Element {
  const [editing, setEditing] = createSignal(false);
  const [draft, setDraft] = createSignal(props.value);

  function commit() {
    const v = draft().trim();
    if (v && v !== props.value) props.onCommit(v);
    setEditing(false);
  }

  function start() {
    setDraft(props.value);
    setEditing(true);
  }

  return editing() ? (
    <input
      class={`${props.class ?? ""} ${props.monospace ? "font-mono" : ""} ${props.fullWidth ? "w-full" : ""} bg-(--color-bg) border border-(--color-accent) rounded px-1 py-0.5 outline-none`}
      autofocus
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
  ) : (
    <span
      class={`${props.class ?? ""} ${props.monospace ? "font-mono" : ""} cursor-text hover:bg-white/5 rounded px-1 py-0.5 -mx-1 truncate inline-block ${props.fullWidth ? "w-full" : ""}`}
      onClick={(e) => {
        e.stopPropagation();
        start();
      }}
      title="click to edit"
    >
      {props.value || (
        <span class="text-(--color-text-muted)">{props.placeholder}</span>
      )}
    </span>
  );
}
