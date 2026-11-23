import { For, Show, createMemo, type JSX } from "solid-js";
import { FREQUENCY_FRAME, frequencyDrag, frequencyPicture, frequencyRange, frequencyTitle, grabAt, widthAfterWheel, type FrequencyGrab } from "../frequencyPicture";
import { paramAutomated } from "../effects";
import type { EffectSpec } from "../types";
import type { EffectMeter } from "./EffectPicture";
import { pictureDrag } from "./pictureDrag";

const F = FREQUENCY_FRAME;

/** The frequency response of a filter or an EQ, with a handle to drag. For
 *  a multiband compressor: its crossovers, and a meter hanging in each band. */
export default function FrequencyPicture(props: { effect: EffectSpec; onParam: (param: number, value: number) => void; meter?: EffectMeter }): JSX.Element {
  const picture = createMemo(() => frequencyPicture(props.effect));
  /** Where the modulators swing the response, drawn faint behind it. */
  const swing = createMemo(() => frequencyRange(props.effect));
  const send = (changes: readonly (readonly [number, number])[]) => {
    for (const [param, value] of changes) if (props.effect.params[param] !== value) props.onParam(param, value);
  };
  const drag = pictureDrag<{ start: EffectSpec; grab: FrequencyGrab }>(F,
    (x, y) => { const grab = grabAt(picture(), x, y); return grab ? { start: structuredClone(props.effect), grab } : null; },
    ({ start, grab }, dx, dy, event) => send(frequencyDrag(start, grab, dx, dy, event.altKey)));
  const onWheel = (event: WheelEvent) => {
    const change = widthAfterWheel(props.effect, event.deltaY);
    if (!change) return;
    event.preventDefault();
    send([change]);
  };
  const locked = (param: number | null) => param != null && paramAutomated(props.effect, param);
  const bandMeterHeight = (F.bottom - F.top) * 0.6;
  return (
    <svg viewBox={`0 0 ${F.width} ${F.height}`} class="block w-full touch-none select-none" style={{ cursor: picture().handles.length + picture().lines.length > 0 ? "grab" : undefined }}
      data-effect-picture="frequency" role="img" aria-label={`Frequency response of ${props.effect.kind}`}
      on:pointerdown={drag.onPointerDown} on:pointermove={drag.onPointerMove} on:pointerup={drag.onPointerUp} on:pointercancel={drag.onPointerUp}
      on:wheel={onWheel}>
      <title>{frequencyTitle(props.effect)}</title>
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
      <For each={picture().bands}>
        {(band, i) => <>
          <rect x={band.left} y={F.top} width={band.right - band.left} height={F.bottom - F.top} fill={i() % 2 ? "var(--color-bus)" : "var(--color-accent)"} fill-opacity="0.07" />
          <text x={(band.left + band.right) / 2} y={F.bottom - 4} font-size="8" text-anchor="middle" fill="var(--color-text-muted)">{band.label}</text>
          <Show when={props.meter}>
            {(meter) => {
              const db = () => meter().reduction(i());
              const peak = () => meter().peak(i());
              const centre = () => (band.left + band.right) / 2;
              const y = (value: number) => F.top + (Math.min(value, 12) / 12) * bandMeterHeight;
              return <g data-band-meter={band.label}>
                <rect x={centre() - 5} y={F.top} width="10" height={bandMeterHeight} fill="var(--color-bg)" fill-opacity="0.6" />
                <rect x={centre() - 4} y={F.top} width="8" height={y(db()) - F.top} fill="var(--color-accent-bright)" />
                <Show when={peak() > 0.05}><line x1={centre() - 6} x2={centre() + 6} y1={y(peak())} y2={y(peak())} stroke="var(--color-text)" /></Show>
                <text x={centre()} y={F.top + bandMeterHeight + 10} font-size="8" text-anchor="middle" fill={peak() > 0.05 ? "var(--color-text)" : "var(--color-text-muted)"}>
                  {peak() > 0.05 ? `−${peak().toFixed(1)}` : "0.0"}
                </text>
              </g>;
            }}
          </Show>
        </>}
      </For>
      <Show when={swing()}>
        {(range) => <g data-mod-swing aria-hidden="true">
          <path d={range().area} fill="var(--color-accent-bright)" fill-opacity="0.12" stroke="none" />
          <path d={range().low} fill="none" stroke="var(--color-accent-bright)" stroke-width="1" stroke-dasharray="3 2" stroke-opacity="0.55" />
          <path d={range().high} fill="none" stroke="var(--color-accent-bright)" stroke-width="1" stroke-dasharray="3 2" stroke-opacity="0.55" />
        </g>}
      </Show>
      <Show when={picture().curve}>
        {(curve) => <>
          <path d={`${curve()} L${F.right} ${picture().fillToY} L${F.left} ${picture().fillToY} Z`} fill="var(--color-accent)" fill-opacity="0.18" />
          <path d={curve()} fill="none" stroke="var(--color-accent-bright)" stroke-width="1.6" stroke-linejoin="round" />
        </>}
      </Show>
      <For each={picture().lines}>
        {(line) => <g aria-hidden="true">
          <line x1={line.x} x2={line.x} y1={F.top} y2={F.bottom} stroke={locked(line.freqParam) ? "var(--color-text-muted)" : "var(--color-accent-bright)"} stroke-width="2"
            stroke-dasharray={locked(line.freqParam) ? "3 3" : undefined} />
          <Show when={props.effect.kind !== "multiband"}>
            <text x={line.x + 3} y={F.top + 9} font-size="8" fill="var(--color-text)">{line.label}</text>
          </Show>
        </g>}
      </For>
      <For each={picture().handles}>
        {(handle) => {
          const fixed = () => locked(handle.freqParam) && (handle.levelParam == null || locked(handle.levelParam));
          return <circle aria-hidden="true" data-handle={handle.id} cx={handle.x} cy={handle.y} r="5"
            fill={fixed() ? "var(--color-text-muted)" : "var(--color-accent-bright)"} stroke="var(--color-bg)" stroke-width="1.5" />;
        }}
      </For>
    </svg>
  );
}
