import { For, Index, Show, createMemo, createSignal, type JSX } from "solid-js";
import { effectParamScale } from "../effects";
import {
  EQUALIZER_FRAME, bandAt, bandChips, bandEditor, bandSwitched, equalizerDrag, equalizerPicture, equalizerTitle, firstBand, shapeAfterWheel,
} from "../equalizerPicture";
import type { EffectSpec } from "../types";
import ParameterControl from "./ParameterControl";
import { pictureDrag, pointInPicture } from "./pictureDrag";
import UiIcon from "./UiIcon";

const F = EQUALIZER_FRAME;
let nextPanelId = 0;

/** The EQ: its curve with a numbered point per band, a row of chips to pick
 *  a band, and the picked band's values. */
export default function EqualizerPicture(props: {
  effect: EffectSpec;
  onParam: (param: number, value: number) => void;
  /** Without it there is no curve button, as for an effect inside a sound. */
  onAutomate?: (param: number) => void;
}): JSX.Element {
  const picture = createMemo(() => equalizerPicture(props.effect));
  const [selected, setSelected] = createSignal(firstBand(props.effect));
  const [hovered, setHovered] = createSignal<number | null>(null);
  const editor = createMemo(() => bandEditor(props.effect, selected()));
  const send = (changes: readonly (readonly [number, number])[]) => {
    for (const [param, value] of changes) if (props.effect.params[param] !== value) props.onParam(param, value);
  };
  const drag = pictureDrag<{ start: EffectSpec; band: number }>(F,
    (x, y) => {
      const band = bandAt(picture(), x, y);
      if (band == null) return null;
      setSelected(band);
      return { start: structuredClone(props.effect), band };
    },
    ({ start, band }, dx, dy, event) => send(equalizerDrag(start, band, dx, dy, event.altKey)));
  const at = (event: MouseEvent & { currentTarget: SVGSVGElement }) => {
    const point = pointInPicture(event, event.currentTarget, F);
    return bandAt(picture(), point.x, point.y);
  };
  const onWheel = (event: WheelEvent & { currentTarget: SVGSVGElement }) => {
    const band = at(event);
    if (band == null) return;
    const change = shapeAfterWheel(props.effect, band, event.deltaY);
    if (!change) return;
    event.preventDefault();
    setSelected(band);
    send([change]);
  };
  const onDoubleClick = (event: MouseEvent & { currentTarget: SVGSVGElement }) => {
    const band = at(event);
    if (band == null) return;
    const change = bandSwitched(props.effect, band);
    if (change) send([change]);
  };
  const switchSelected = () => { const change = bandSwitched(props.effect, selected()); if (change) send([change]); };
  const panelId = `eq-band-panel-${nextPanelId++}`;
  let tabList: HTMLDivElement | undefined;
  /** The band tabs: arrow keys, Home and End pick a band. Enter and Space
   *  switch the picked band on or off. */
  const onBandKey = (event: KeyboardEvent) => {
    const count = bandChips(props.effect).length;
    const moves: Record<string, number> = { ArrowRight: selected() + 1, ArrowDown: selected() + 1, ArrowLeft: selected() - 1, ArrowUp: selected() - 1, Home: 0, End: count - 1 };
    if (event.key in moves) {
      event.preventDefault();
      event.stopPropagation();
      const band = (moves[event.key]! + count) % count;
      setSelected(band);
      tabList?.querySelector<HTMLElement>(`[data-band-tab="${band}"]`)?.focus();
    } else if (event.key === "Enter" || event.key === " ") {
      event.preventDefault();
      event.stopPropagation();
      switchSelected();
    }
  };
  return (
    <div class="flex flex-col gap-1.5" data-equalizer>
      <svg viewBox={`0 0 ${F.width} ${F.height}`} class="block w-full touch-none select-none" style={{ cursor: hovered() != null ? "grab" : undefined }}
        data-effect-picture="equalizer" role="img" aria-label="Frequency response of the EQ"
        on:pointerdown={drag.onPointerDown} on:pointerup={drag.onPointerUp} on:pointercancel={drag.onPointerUp}
        on:pointermove={(event) => { drag.onPointerMove(event); setHovered(at(event)); }}
        on:pointerleave={() => setHovered(null)}
        on:wheel={onWheel} on:dblclick={onDoubleClick}>
        <title>{equalizerTitle(props.effect)}</title>
        <rect x={F.left} y={F.top} width={F.right - F.left} height={F.bottom - F.top} rx="3" fill="var(--color-meter-track)" />
        <For each={picture().freqGrid}>
          {(line) => <>
            <line x1={line.x} x2={line.x} y1={F.top} y2={F.bottom} stroke={line.label ? "var(--color-border-strong)" : "var(--color-border)"} />
            <Show when={line.label}><text x={line.x} y={F.height - 3} font-size="8" text-anchor="middle" fill="var(--color-text-muted)">{line.label}</text></Show>
          </>}
        </For>
        <For each={picture().levelGrid}>
          {(line) => <>
            <line x1={F.left} x2={F.right} y1={line.y} y2={line.y} stroke={line.label === "0" ? "var(--color-text-muted)" : "var(--color-border-strong)"} stroke-opacity={line.label === "0" ? 0.5 : 1} />
            <text x={F.left - 3} y={line.y + 3} font-size="8" text-anchor="end" fill="var(--color-text-muted)">{line.label}</text>
          </>}
        </For>
        <Show when={hovered()}>
          {(band) => <path data-band-curve={band() + 1} d={picture().bandCurves[band()]} fill="none" stroke={picture().handles[band()]!.color}
            stroke-width="1.2" stroke-opacity="0.55" stroke-dasharray="3 2" />}
        </Show>
        <path d={`${picture().curve} L${F.right} ${picture().zeroY} L${F.left} ${picture().zeroY} Z`} fill="var(--color-accent)" fill-opacity="0.16" />
        <path d={picture().curve} fill="none" stroke="var(--color-accent-bright)" stroke-width="1.6" stroke-linejoin="round" />
        <For each={picture().handles}>
          {(handle) => <g aria-hidden="true" data-band-handle={handle.number} data-on={handle.on ? "true" : "false"}>
            <Show when={handle.band === selected()}>
              <circle cx={handle.x} cy={handle.y} r="8.5" fill="none" stroke="var(--color-text)" stroke-width="1" stroke-opacity="0.7" />
            </Show>
            <circle cx={handle.x} cy={handle.y} r="6"
              fill={!handle.on ? "var(--color-bg)" : handle.locked ? "var(--color-text-muted)" : handle.color}
              stroke={handle.on ? "var(--color-bg)" : handle.color} stroke-width="1.5" />
            <text x={handle.x} y={handle.y + 2.6} font-size="7.5" font-weight="700" text-anchor="middle"
              fill={handle.on ? "#111" : handle.color}>{handle.number}</text>
          </g>}
        </For>
      </svg>
      <div class="grid grid-cols-7 gap-1" role="tablist" aria-label="Bands" ref={tabList} onKeyDown={onBandKey}>
        <Index each={bandChips(props.effect)}>
          {(chip) => <button class="flex min-w-0 flex-col items-center rounded border py-0.5 font-mono text-[9px] leading-tight transition-colors"
            classList={{
              "border-(--color-border-strong) bg-(--color-panel-hi) text-(--color-text)": chip().band === selected(),
              "border-(--color-border) text-(--color-text-muted) hover:bg-(--color-panel-hi)": chip().band !== selected(),
              "opacity-50": !chip().on,
            }}
            role="tab" aria-selected={chip().band === selected()} tabIndex={chip().band === selected() ? 0 : -1}
            aria-controls={panelId} data-band-tab={chip().band}
            aria-label={chip().title} title={`${chip().title}. Enter or Space switches it.`}
            onClick={() => setSelected(chip().band)}>
            <span class="text-[10px] font-bold" style={{ color: chip().color }}>{chip().number}</span>
            <span class="truncate">{chip().freq}</span>
          </button>}
        </Index>
      </div>
      <div class="flex flex-col gap-1.5" data-band-editor={editor().label} role="tabpanel" id={panelId} aria-label={editor().label}>
        <div class="flex items-center gap-1.5 text-[11px]">
          <span class="h-2.5 w-2.5 shrink-0 rounded-full" style={{ background: picture().handles[selected()]!.color }} />
          <span class="font-medium text-(--color-text)">{editor().label}</span>
          <button class="toggle ml-auto h-5 w-9 shrink-0 rounded text-[10px] font-semibold leading-none" aria-pressed={editor().on}
            classList={{ "opacity-40": editor().onAutomated }} disabled={editor().onAutomated}
            aria-label={`Turn ${editor().label} ${editor().on ? "off" : "on"}`}
            title={editor().onAutomated ? "A curve switches this band" : editor().on ? "On. Click to switch the band off." : "Off. Click to switch the band on."}
            onClick={switchSelected}>
            {editor().on ? "ON" : "OFF"}
          </button>
          <Show when={props.onAutomate}>
            <AutomateButton automated={editor().onAutomated} label={`${editor().label} on`} onClick={() => props.onAutomate!(editor().onParam)} />
          </Show>
        </div>
        <Index each={editor().controls}>
          {(control) => <div class="flex items-center gap-1.5">
            <div class="min-w-0 flex-1" classList={{ "opacity-40": control().automated }}
              title={control().automated ? "A curve sets this value" : undefined}>
              <ParameterControl label={control().label} value={props.effect.params[control().param] ?? control().spec.default}
                min={control().spec.min} max={control().spec.max} step={control().spec.step} unit={control().spec.unit}
                scale={effectParamScale(control().spec)} choices={control().spec.choices}
                onInput={(next) => props.onParam(control().param, next)}
                onReset={() => props.onParam(control().param, control().spec.default)} />
            </div>
            <Show when={props.onAutomate}>
              <AutomateButton automated={control().automated} label={`${editor().label} ${control().label.toLowerCase()}`}
                onClick={() => props.onAutomate!(control().param)} />
            </Show>
          </div>}
        </Index>
      </div>
    </div>
  );
}

/** The button that draws a curve for one value, or shows it. */
function AutomateButton(props: { automated: boolean; label: string; onClick: () => void }): JSX.Element {
  return (
    <button class="grid h-6 w-6 shrink-0 place-items-center rounded transition-colors"
      classList={{
        "bg-(--color-accent) text-(--color-on-accent)": props.automated,
        "text-(--color-text-muted) hover:bg-(--color-panel-hi) hover:text-(--color-text)": !props.automated,
      }}
      aria-label={props.automated ? `Show ${props.label} curve` : `Automate ${props.label}`}
      title={props.automated ? "Show this value's curve on the track" : "Draw a curve for this value on the track"}
      onClick={() => props.onClick()}>
      <UiIcon name="automation" size={12} />
    </button>
  );
}
