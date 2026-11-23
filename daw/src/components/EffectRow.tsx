import { Index, Show, type JSX } from "solid-js";
import { effectDef, effectLabel, effectParamScale, paramAutomated } from "../effects";
import { EQUALIZER_KIND } from "../equalizer";
import { delayHidesParam } from "../timePicture";
import type { EffectSpec } from "../types";
import EffectPicture, { type EffectMeter } from "./EffectPicture";
import ParameterControl from "./ParameterControl";
import UiIcon from "./UiIcon";

/** The controls of one effect: every value, a curve button per value, and
 *  Replace, Reset and Remove. The Track panel shows them in an open row and
 *  the patch canvas in its popover, so an effect looks the same in both. */
export function EffectControls(props: {
  effect: EffectSpec;
  onParam: (param: number, value: number) => void;
  /** Without it there is no curve button, as for an effect inside a sound. */
  onAutomate?: (param: number) => void;
  onReplace: () => void;
  onReset: () => void;
  onRemove: () => void;
  /** A line above the values, such as a warning that the sound is shared. */
  note?: JSX.Element;
  /** The live gain reduction, for an effect on a track, a bus or the master.
   *  An effect inside a sound has none. */
  meter?: EffectMeter;
  /** The song's tempo, for a delay's note lengths. */
  bpm?: number;
  beatsPerBar?: number;
  /** True when the effect does not play, such as when its whole list is
   *  bypassed. An effect switched off never plays. */
  off?: boolean;
}): JSX.Element {
  const def = () => effectDef(props.effect.kind);
  const name = () => effectLabel(props.effect.kind);
  return (
    <div class="flex flex-col gap-1.5" data-effect-controls={props.effect.kind}>
      <Show when={def()?.description}><p class="text-[11px] leading-snug text-(--color-text-dim)">{def()!.description}</p></Show>
      {props.note}
      <EffectPicture effect={props.effect} onParam={props.onParam} meter={props.meter} bpm={props.bpm} beatsPerBar={props.beatsPerBar}
        onAutomate={props.onAutomate} off={props.off || props.effect.enabled === false} />
      <Index each={props.effect.params}>
        {(value, param) => {
          const spec = () => def()?.params[param];
          const label = () => spec()?.name ?? `value ${param + 1}`;
          const automated = () => paramAutomated(props.effect, param);
          // A delay's picture sets its note length. A delay that follows the
          // tempo has no free time to set.
          // The EQ's picture holds the values of its selected band.
          const hidden = () => (props.effect.kind === "delay" && delayHidesParam(props.effect, param)) || props.effect.kind === EQUALIZER_KIND;
          return (
            <Show when={!hidden()}>
              <div class="flex items-center gap-1.5">
                <div class="min-w-0 flex-1" classList={{ "opacity-40": automated() }} title={automated() ? "A curve sets this value" : undefined}>
                  <ParameterControl label={label()} value={value()} min={spec()?.min ?? 0} max={spec()?.max ?? 1} step={spec()?.step ?? 0.01}
                    unit={spec()?.unit} scale={effectParamScale(spec())} choices={spec()?.choices}
                    onInput={(next) => props.onParam(param, next)}
                    onReset={() => { const fallback = spec()?.default; if (fallback != null) props.onParam(param, fallback); }} />
                </div>
                <Show when={props.onAutomate}>
                  <button class="grid h-6 w-6 shrink-0 place-items-center rounded transition-colors"
                    classList={{
                      "bg-(--color-accent) text-(--color-on-accent)": automated(),
                      "text-(--color-text-muted) hover:bg-(--color-panel-hi) hover:text-(--color-text)": !automated(),
                    }}
                    aria-label={automated() ? `Show ${label()} curve` : `Automate ${label()}`}
                    title={automated() ? "Show this value's curve on the track" : "Draw a curve for this value on the track"}
                    onClick={() => props.onAutomate!(param)}>
                    <UiIcon name="automation" size={12} />
                  </button>
                </Show>
              </div>
            </Show>
          );
        }}
      </Index>
      <div class="mt-1 flex flex-wrap items-center gap-1.5">
        <button class="chip-button hover:chip-button-hover flex items-center gap-1 text-[11px]" aria-label={`Replace ${name()}`} title="Swap in another effect" onClick={() => props.onReplace()}>
          <UiIcon name="swap" size={12} /> Replace
        </button>
        <button class="chip-button hover:chip-button-hover flex items-center gap-1 text-[11px]" aria-label={`Reset ${name()}`} title="Set every value back to its default. Curves stay." onClick={() => props.onReset()}>
          <UiIcon name="reset" size={12} /> Reset
        </button>
        <button class="chip-button ml-auto flex items-center gap-1 text-[11px] hover:bg-(--color-danger-tint) hover:text-(--color-danger)" aria-label={`Remove ${name()}`} onClick={() => props.onRemove()}>
          <UiIcon name="trash" size={12} /> Remove
        </button>
      </div>
    </div>
  );
}

/** Where a dragged row would land on this row: above it or below it. */
export type DropMark = "before" | "after" | null;

/** One effect in the Track panel's list. Closed, it is one line: the switch,
 *  the name, its telling values, a menu and a drag handle. A click on the
 *  line opens it, and the open row shows `children` below the line. */
export default function EffectRow(props: {
  /** The row's place in the list, such as "own:2". */
  rowKey?: string;
  label: string;
  summary: string;
  on: boolean;
  /** Without it the row has no switch, as for an effect inside a sound. */
  onSwitch?: (on: boolean) => void;
  open: boolean;
  onToggleOpen: () => void;
  onMenu: (event: MouseEvent) => void;
  /** The colour of the row's group, for its left edge. */
  color: string;
  dropMark?: DropMark;
  /** True while the row is dragged. It then shows faded. */
  lifted?: boolean;
  /** A press on the row's line, which may become a drag. */
  onGrab: (event: PointerEvent) => void;
  onDragOver: (event: DragEvent, mark: Exclude<DropMark, null>) => void;
  onDrop: (event: DragEvent, mark: Exclude<DropMark, null>) => void;
  children?: JSX.Element;
}): JSX.Element {
  const markOf = (event: DragEvent): Exclude<DropMark, null> => {
    const rect = (event.currentTarget as HTMLElement).getBoundingClientRect();
    return event.clientY < rect.top + rect.height / 2 ? "before" : "after";
  };
  return (
    <li class="effect-row-box relative list-none" data-effect-row={props.label} data-effect-key={props.rowKey}
      onDragOver={(event) => props.onDragOver(event, markOf(event))}
      onDrop={(event) => props.onDrop(event, markOf(event))}>
      <Show when={props.dropMark}>
        <div class="pointer-events-none absolute inset-x-0 z-10 h-[3px] rounded bg-(--color-accent-bright) shadow-[0_0_6px_var(--color-accent-bright)]"
          data-drop-line={props.dropMark}
          classList={{ "-top-[3px]": props.dropMark === "before", "-bottom-[3px]": props.dropMark === "after" }} />
      </Show>
      <div class="rounded-md border bg-(--color-bg)/60 transition-colors"
        classList={{ "border-(--color-border-strong)": props.open, "border-(--color-border)": !props.open, "opacity-40": props.lifted }}
        style={{ "border-left-color": props.color }}>
        <div class="effect-line group flex h-9 cursor-pointer select-none items-center gap-1.5 pl-1.5 pr-1"
          onPointerDown={(event) => props.onGrab(event)}
          onClick={() => props.onToggleOpen()}>
          <Show when={props.onSwitch} fallback={
            <span class="grid h-5 w-7 shrink-0 place-items-center text-[10px] text-(--color-text-muted)" title="An effect inside the sound always plays">·</span>
          }>
            <button class="toggle h-5 w-7 shrink-0 rounded text-[10px] font-semibold leading-none" data-no-drag aria-pressed={props.on}
              aria-label={`Turn ${props.label} ${props.on ? "off" : "on"}`} title={props.on ? "On. Click to switch it off." : "Off. Click to switch it on."}
              onClick={(event) => { event.stopPropagation(); props.onSwitch!(!props.on); }}>
              {props.on ? "ON" : "OFF"}
            </button>
          </Show>
          <button class="effect-line-text flex min-w-0 flex-1 items-baseline gap-2 text-left outline-none focus-visible:underline" aria-expanded={props.open}
            aria-label={`${props.label}${props.summary ? `, ${props.summary}` : ""}`}
            onClick={(event) => { event.stopPropagation(); props.onToggleOpen(); }}>
            <span class="truncate text-xs font-medium" classList={{ "line-through text-(--color-text-muted)": !props.on }}>{props.label}</span>
            <span class="effect-line-summary min-w-0 flex-1 truncate text-right font-mono text-[10px] tabular text-(--color-text-muted)">{props.summary}</span>
          </button>
          <button class="icon-button h-6 w-6 shrink-0" data-no-drag aria-label={`More for ${props.label}`} aria-haspopup="menu"
            onClick={(event) => { event.stopPropagation(); props.onMenu(event); }}>
            <UiIcon name="more" size={13} />
          </button>
          <span class="grid h-6 w-4 shrink-0 cursor-grab place-items-center text-(--color-text-muted) opacity-60 group-hover:opacity-100" title="Drag to move" aria-hidden="true">
            <UiIcon name="grip" size={13} />
          </span>
        </div>
        <Show when={props.open}>
          <div class="border-t border-(--color-border) px-2 pb-2 pt-1.5">{props.children}</div>
        </Show>
      </div>
    </li>
  );
}
