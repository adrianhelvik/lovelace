import { For, Show, createEffect, createSignal, untrack, type JSX } from "solid-js";
import { leaveValueField } from "../leaveField";
import DecimalInput from "./DecimalInput";
import { VALUE_GAP, valueColumnsTemplate } from "../valueRowLayout";

/** The columns every value row shares. See `valueRowLayout`. */
const ROW_STYLE = { "grid-template-columns": valueColumnsTemplate(), "column-gap": `${VALUE_GAP}px` };

/** Slider resolution of a log-scale control: the thumb moves over positions 0..1. */
const LOG_POSITION_STEP = 0.001;

/** The width of a slider's thumb. The thumb's centre travels from half of it
 *  past the left edge to half of it before the right one. */
const THUMB_PX = 12;

/** The CSS left of `position` (0..1) along a slider, under the thumb's centre. */
const alongSlider = (position: number) => `calc(${(position * 100).toFixed(3)}% + ${((0.5 - position) * THUMB_PX).toFixed(2)}px)`;

/** A value as the range's tooltip writes it. */
const short = (value: number) => String(Number(value.toPrecision(3)));

/**
 * A labelled slider with a typed number field.
 *
 * With `scale: "log"` the slider spreads `min..max` by ratio, so each octave of
 * a frequency gets the same width. The number field always shows the value in
 * real units. A log scale needs `min > 0`, otherwise the slider stays linear.
 */
export default function ParameterControl(props: { label: string; value: number; min: number; max: number; step: number; unit?: string; scale?: "linear" | "log"; choices?: readonly { value: number; label: string }[]; onInput: (value: number) => void; onReset?: () => void;
  /** The lowest and highest value a modulator moves the value to. The slider
   *  shows it as a band. */
  range?: { low: number; high: number } | null;
  /** The value the effect plays at while the song plays. The slider shows
   *  it as a mark. */
  live?: number | null }): JSX.Element {
  const [editing, setEditing] = createSignal(false);
  // The effect below keeps the draft on the value while it is not being edited.
  const [draft, setDraft] = createSignal(String(untrack(() => props.value)));
  const clamp = (value: number) => Math.min(props.max, Math.max(props.min, value));
  const normalize = (value: number) => {
    const step = props.step > 0 ? props.step : 1;
    return Number((props.min + Math.round((clamp(value) - props.min) / step) * step).toFixed(10));
  };
  const live = (value: number) => { if (Number.isFinite(value)) props.onInput(normalize(value)); };
  const isLog = () => props.scale === "log" && props.min > 0 && props.max > props.min;
  const positionOf = (value: number) => Math.log(clamp(value) / props.min) / Math.log(props.max / props.min);
  const sliderPosition = (value: number) => {
    if (isLog()) return positionOf(value);
    return props.max > props.min ? (clamp(value) - props.min) / (props.max - props.min) : 0;
  };
  const valueAt = (position: number) => props.min * (props.max / props.min) ** position;
  const fromLogSlider = (position: number) => {
    const target = valueAt(position);
    const snapped = normalize(target);
    // Near `min` one slider position is smaller than one step. Without this, the
    // value snaps back and the arrow keys can never leave the bottom of the range.
    if (snapped === props.value && Math.abs(target - props.value) > 1e-9) live(props.value + Math.sign(target - props.value) * props.step);
    else live(target);
  };
  const commitDraft = () => {
    const value = Number(draft());
    if (draft().trim() !== "" && Number.isFinite(value)) props.onInput(normalize(value));
    else setDraft(String(props.value));
    setEditing(false);
  };
  createEffect(() => { const value = props.value; if (!editing()) setDraft(String(value)); });
  /** After Enter the focus stays in the field, with the value selected, so
   *  the next number can be typed over it. */
  const keepTyping = (field: HTMLInputElement) => queueMicrotask(() => {
    setEditing(true);
    setDraft(String(props.value));
    field.select();
  });
  // The same control can show a value with choices and then one without,
  // such as the EQ's slope and then its Q, so the kind follows the props.
  const choiceList = () => <div class="grid items-center font-mono text-[10px] text-(--color-text-muted)" style={ROW_STYLE}>
    <span class="truncate" title={props.label}>{props.label}</span>
    <select aria-label={props.label} class="col-span-2 rounded border border-(--color-border) bg-(--color-bg) px-1.5 py-1 text-(--color-text)"
      value={String(props.value)} onChange={(e) => props.onInput(Number(e.currentTarget.value))}>
      <For each={props.choices}>{(c) => <option value={String(c.value)} selected={c.value === props.value}>{c.label}</option>}</For>
    </select>
  </div>;
  return <Show when={(props.choices?.length ?? 0) > 0} fallback={<div class="value-row-box"><div class="value-row grid items-center font-mono text-[10px] text-(--color-text-muted)" style={ROW_STYLE}>
    <span class="truncate" title={props.label}>{props.label}</span>
    <div class="value-slider relative flex min-w-0 items-center">
      <input aria-label={`${props.label} slider`} class="h-1 w-full accent-(--color-accent)" type="range"
        min={isLog() ? 0 : props.min} max={isLog() ? 1 : props.max} step={isLog() ? LOG_POSITION_STEP : props.step}
        value={isLog() ? positionOf(props.value) : props.value}
        aria-valuetext={isLog() ? `${props.value}${props.unit ? ` ${props.unit}` : ""}` : undefined}
        onInput={(e) => { const raw = Number(e.currentTarget.value); if (isLog()) fromLogSlider(raw); else live(raw); }}
        onDblClick={() => props.onReset?.()} title="Drag or use arrow keys · double-click to reset" />
      <Show when={props.range}>
        {(range) => {
          const from = () => sliderPosition(Math.min(range().low, range().high));
          const to = () => sliderPosition(Math.max(range().low, range().high));
          const unit = props.unit ? ` ${props.unit}` : "";
          return <div data-mod-range data-from={from()} data-to={to()}
            title={`Moves from ${short(range().low)}${unit} to ${short(range().high)}${unit}`}
            class="pointer-events-none absolute top-1/2 h-1.5 -translate-y-1/2 rounded-full border border-(--color-accent-bright) bg-(--color-accent-bright)/35"
            style={{ left: alongSlider(from()), width: `calc(${((to() - from()) * 100).toFixed(3)}% - ${((to() - from()) * THUMB_PX).toFixed(2)}px)`, "min-width": "2px" }} />;
        }}
      </Show>
      <Show when={props.live != null && Number.isFinite(props.live)}>
        <div data-mod-live data-at={sliderPosition(props.live!)} aria-hidden="true"
          class="pointer-events-none absolute top-1/2 h-3 w-0.5 -translate-x-1/2 -translate-y-1/2 rounded-full bg-(--color-text) shadow-[0_0_0_1px_var(--color-bg)]"
          style={{ left: alongSlider(sliderPosition(props.live!)) }} />
      </Show>
    </div>
    <label class="flex items-center gap-1 rounded border border-(--color-border) bg-(--color-bg) px-1.5 focus-within:border-(--color-accent)"><DecimalInput aria-label={`${props.label} value`} class="min-w-0 flex-1 bg-transparent py-1 text-right text-(--color-text) outline-none" min={props.min} max={props.max} step={props.step} value={draft()} onFocus={(event) => { setEditing(true); setDraft(String(props.value)); event.currentTarget.select(); }} onInput={(e) => setDraft(e.currentTarget.value)} onBlur={() => { if (editing()) commitDraft(); }} onKeyDown={(event) => { const field = event.currentTarget; if (event.key === "Enter") { event.preventDefault(); commitDraft(); keepTyping(field); } else if (event.key === "Escape") { event.preventDefault(); event.stopPropagation(); setDraft(String(props.value)); setEditing(false); leaveValueField(field); } }} />{props.unit && <span>{props.unit}</span>}</label>
  </div></div>}>{choiceList()}</Show>;
}
