import { createSignal, type JSX } from "solid-js";
import { leaveValueField } from "../leaveField";

/** A mix value as text a person can type over: a volume in dB or a pan.
 *  It shows `format(value)`. A focus selects the text, Enter or leaving the
 *  field sets the typed value, and Escape keeps the old one. Text that is
 *  not a value keeps the old one too. */
export default function MixValueField(props: {
  /** The accessible name, such as "Volume value". */
  label: string;
  value: number;
  format: (value: number) => string;
  parse: (text: string) => number | null;
  onCommit: (value: number) => void;
  disabled?: boolean;
  /** Shown instead of the value while `disabled`, such as "curve". */
  disabledText?: string;
  title?: string;
  class?: string;
}): JSX.Element {
  const [draft, setDraft] = createSignal<string | null>(null);
  const commit = () => {
    const text = draft();
    setDraft(null);
    if (text == null) return;
    const value = props.parse(text);
    if (value != null && Number.isFinite(value) && value !== props.value) props.onCommit(value);
  };
  return (
    <input
      type="text"
      inputMode="decimal"
      spellcheck={false}
      aria-label={props.label}
      title={props.title ?? "Type a value and press Enter"}
      disabled={props.disabled}
      class={`min-w-0 rounded border border-transparent bg-transparent px-1 text-right font-mono text-[10px] tabular outline-none hover:border-(--color-border) focus:border-(--color-accent) focus:bg-(--color-bg) disabled:hover:border-transparent ${props.class ?? ""}`}
      value={props.disabled && props.disabledText ? props.disabledText : draft() ?? props.format(props.value)}
      onFocus={(event) => { setDraft(props.format(props.value)); event.currentTarget.select(); }}
      onInput={(event) => setDraft(event.currentTarget.value)}
      onBlur={commit}
      onKeyDown={(event) => {
        event.stopPropagation();
        // After Enter the focus stays here, with the value selected, so the
        // next value can be typed over it. Escape goes to the slider beside it.
        const field = event.currentTarget;
        const keepTyping = () => queueMicrotask(() => { setDraft(props.format(props.value)); field.select(); });
        if (event.key === "Enter") { event.preventDefault(); commit(); keepTyping(); }
        else if (event.key === "Escape") { event.preventDefault(); setDraft(null); leaveValueField(field); }
      }}
    />
  );
}
