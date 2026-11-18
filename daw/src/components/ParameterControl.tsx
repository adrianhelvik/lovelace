import { createEffect, createSignal, type JSX } from "solid-js";
import DecimalInput from "./DecimalInput";

export default function ParameterControl(props: { label: string; value: number; min: number; max: number; step: number; unit?: string; onInput: (value: number) => void; onReset?: () => void }): JSX.Element {
  const [editing, setEditing] = createSignal(false);
  const [draft, setDraft] = createSignal(String(props.value));
  const clamp = (value: number) => Math.min(props.max, Math.max(props.min, value));
  const normalize = (value: number) => {
    const step = props.step > 0 ? props.step : 1;
    return Number((props.min + Math.round((clamp(value) - props.min) / step) * step).toFixed(10));
  };
  const live = (value: number) => { if (Number.isFinite(value)) props.onInput(normalize(value)); };
  const commitDraft = () => {
    const value = Number(draft());
    if (draft().trim() !== "" && Number.isFinite(value)) props.onInput(normalize(value));
    else setDraft(String(props.value));
    setEditing(false);
  };
  createEffect(() => { const value = props.value; if (!editing()) setDraft(String(value)); });
  return <div class="grid grid-cols-[5rem_minmax(5rem,1fr)_5.5rem] items-center gap-2 font-mono text-[10px] text-(--color-text-muted)">
    <span class="truncate" title={props.label}>{props.label}</span>
    <input aria-label={`${props.label} slider`} class="h-1 w-full accent-(--color-accent)" type="range" min={props.min} max={props.max} step={props.step} value={props.value} onInput={(e) => live(Number(e.currentTarget.value))} onDblClick={() => props.onReset?.()} title="Drag or use arrow keys · double-click to reset" />
    <label class="flex items-center gap-1 rounded border border-(--color-border) bg-(--color-bg) px-1.5 focus-within:border-(--color-accent)"><DecimalInput aria-label={`${props.label} value`} class="min-w-0 flex-1 bg-transparent py-1 text-right text-(--color-text) outline-none" min={props.min} max={props.max} step={props.step} value={draft()} onFocus={(event) => { setEditing(true); setDraft(String(props.value)); event.currentTarget.select(); }} onInput={(e) => setDraft(e.currentTarget.value)} onBlur={() => { if (editing()) commitDraft(); }} onKeyDown={(event) => { if (event.key === "Enter") { event.preventDefault(); commitDraft(); event.currentTarget.blur(); } else if (event.key === "Escape") { event.preventDefault(); event.stopPropagation(); setDraft(String(props.value)); setEditing(false); event.currentTarget.blur(); } }} />{props.unit && <span>{props.unit}</span>}</label>
  </div>;
}
