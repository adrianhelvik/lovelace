import { createSignal, onCleanup, Show, type JSX } from "solid-js";
import DecimalInput from "./DecimalInput";

interface ScrubValueProps {
  value: number;
  min: number;
  max: number;
  step: number;
  label: string;
  format: (value: number) => string;
  onBegin: () => void;
  onChange: (value: number) => void;
  /** Called once a change from `onBegin` is complete: at the end of a drag,
   *  after a typed value and after an arrow key. */
  onEnd?: () => void;
  onCancel?: () => void;
}

/** One value, three paths: drag to feel, click to type, arrows to nudge. */
export default function ScrubValue(props: ScrubValueProps): JSX.Element {
  const [editing, setEditing] = createSignal(false);
  let input: HTMLInputElement | undefined;
  let stop: (() => void) | undefined;
  let suppressClick = false;
  const clamp = (value: number) => Math.max(props.min, Math.min(props.max, Math.round(value / props.step) * props.step));
  const commit = () => {
    if (!editing()) return;
    const value = Number(input?.value);
    setEditing(false);
    if (Number.isFinite(value) && value !== props.value) { props.onBegin(); props.onChange(clamp(value)); props.onEnd?.(); }
  };
  function start(event: PointerEvent) {
    if (event.button !== 0) return;
    stop?.();
    const owner = (event.currentTarget as HTMLElement).ownerDocument.defaultView!;
    const initial = props.value;
    let moved = false;
    let previousY = event.clientY;
    let value = initial;
    const cleanup = () => {
      owner.removeEventListener("pointermove", move);
      owner.removeEventListener("pointerup", end);
      owner.removeEventListener("pointercancel", cancel);
      owner.removeEventListener("blur", cancel);
      owner.removeEventListener("keydown", key, true);
      stop = undefined;
    };
    const move = (next: PointerEvent) => {
      if (next.pointerId !== event.pointerId) return;
      if (!moved && Math.abs(next.clientY - event.clientY) < 3) return;
      if (!moved) { moved = true; props.onBegin(); }
      value = Math.max(props.min, Math.min(props.max, value + (previousY - next.clientY) * props.step * (next.shiftKey ? .1 : 1)));
      previousY = next.clientY;
      props.onChange(clamp(value));
      next.preventDefault();
    };
    const end = (next: PointerEvent) => {
      if (next.pointerId !== event.pointerId) return;
      if (moved) { suppressClick = true; setTimeout(() => { suppressClick = false; }, 0); props.onEnd?.(); }
      cleanup();
    };
    const cancel = () => { if (moved) { if (props.onCancel) props.onCancel(); else props.onChange(initial); props.onEnd?.(); } cleanup(); };
    const key = (next: KeyboardEvent) => { if (next.key === "Escape") { next.preventDefault(); next.stopImmediatePropagation(); cancel(); } };
    stop = cleanup;
    owner.addEventListener("pointermove", move);
    owner.addEventListener("pointerup", end);
    owner.addEventListener("pointercancel", cancel);
    owner.addEventListener("blur", cancel);
    owner.addEventListener("keydown", key, true);
  }
  onCleanup(() => stop?.());
  return <Show when={editing()} fallback={
    <button type="button" aria-label={props.label} title={`${props.label} · drag vertically · click to type · Shift for fine adjustment`}
      class="h-6 min-w-12 rounded px-1 font-mono text-[10px] tabular-nums text-(--color-text-dim) hover:bg-(--color-hover) hover:text-(--color-text) focus-visible:outline focus-visible:outline-1 focus-visible:outline-(--color-accent) cursor-ns-resize touch-none"
      onPointerDown={start}
      onClick={() => { if (!suppressClick) { setEditing(true); queueMicrotask(() => { input?.focus(); input?.select(); }); } }}
      onKeyDown={(event) => {
        if (!["ArrowUp", "ArrowDown"].includes(event.key)) return;
        event.preventDefault(); event.stopPropagation(); props.onBegin();
        props.onChange(clamp(props.value + (event.key === "ArrowUp" ? 1 : -1) * props.step * (event.shiftKey ? 10 : 1)));
        props.onEnd?.();
      }}>{props.format(props.value)}</button>
  }>
    <DecimalInput ref={input} aria-label={props.label} min={props.min} max={props.max} step={props.step} value={props.value}
      class="h-6 w-16 rounded bg-(--color-bg) px-1 font-mono text-[10px] text-(--color-text) outline-1 outline-(--color-accent)"
      onBlur={commit} onKeyDown={(event) => {
        event.stopPropagation();
        if (event.key === "Enter") { event.preventDefault(); commit(); }
        if (event.key === "Escape") { event.preventDefault(); event.stopPropagation(); setEditing(false); }
      }} />
  </Show>;
}
