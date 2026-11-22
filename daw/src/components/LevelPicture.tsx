import { For, Show, createMemo, type JSX } from "solid-js";
import { paramAutomated } from "../effects";
import { LEVEL_FRAME, levelDrag, levelPicture, levelTitle } from "../levelPicture";
import type { EffectSpec } from "../types";
import type { EffectMeter } from "./EffectPicture";
import ReductionMeter from "./ReductionMeter";
import { pictureDrag } from "./pictureDrag";

const F = LEVEL_FRAME;

/** What a dynamics effect does to a steady tone: input level across, output
 *  level up, with the 1:1 line behind. Beside it, the live gain reduction. */
export default function LevelPicture(props: { effect: EffectSpec; onParam: (param: number, value: number) => void; meter?: EffectMeter }): JSX.Element {
  const picture = createMemo(() => levelPicture(props.effect));
  const drag = pictureDrag<{ start: EffectSpec }>(F,
    () => ({ start: structuredClone(props.effect) }),
    ({ start }, dx, dy) => {
      const shown = picture();
      const change = shown && levelDrag(start, shown, dx, dy);
      if (change && props.effect.params[change[0]] !== change[1]) props.onParam(change[0], change[1]);
    });
  const locked = () => paramAutomated(props.effect, 0);
  return (
    <Show when={picture()}>
      {(p) => (
        <div class="flex items-start gap-2">
          <svg viewBox={`0 0 ${F.width} ${F.height}`} class="block min-w-0 flex-1 touch-none select-none"
            style={{ cursor: locked() ? undefined : p().handle.axis === "across" ? "ew-resize" : "ns-resize", "max-width": "200px" }}
            data-effect-picture="level" role="img" aria-label={`Level curve of ${props.effect.kind}`}
            on:pointerdown={drag.onPointerDown} on:pointermove={drag.onPointerMove} on:pointerup={drag.onPointerUp} on:pointercancel={drag.onPointerUp}>
            <title>{levelTitle(props.effect)}</title>
            <rect x={F.left} y={F.top} width={F.right - F.left} height={F.bottom - F.top} rx="3" fill="var(--color-meter-track)" />
            <For each={p().grid}>
              {(line) => <>
                <line x1={line.x} x2={line.x} y1={F.top} y2={F.bottom} stroke="var(--color-border)" />
                <line x1={F.left} x2={F.right} y1={line.y} y2={line.y} stroke="var(--color-border)" />
                <text x={F.left - 3} y={line.y + 3} font-size="8" text-anchor="end" fill="var(--color-text-muted)">{line.label}</text>
                <text x={line.x} y={F.height - 4} font-size="8" text-anchor="middle" fill="var(--color-text-muted)">{line.label}</text>
              </>}
            </For>
            <Show when={p().bend}>
              {(bend) => <rect x={bend().x} y={bend().y} width={Math.max(bend().width, 0)} height={Math.max(bend().height, 0)} fill="var(--color-accent)" fill-opacity="0.1" />}
            </Show>
            <path d={p().diagonal} fill="none" stroke="var(--color-text-muted)" stroke-opacity="0.45" stroke-dasharray="2 3" />
            <line x1={p().marker.x1} y1={p().marker.y1} x2={p().marker.x2} y2={p().marker.y2} stroke="var(--color-accent)" stroke-opacity="0.7" stroke-dasharray="4 3" />
            <path d={p().curve} fill="none" stroke="var(--color-accent-bright)" stroke-width="1.8" stroke-linejoin="round" />
            <circle aria-hidden="true" data-handle="level" cx={p().handle.x} cy={p().handle.y} r="5"
              fill={locked() ? "var(--color-text-muted)" : "var(--color-accent-bright)"} stroke="var(--color-bg)" stroke-width="1.5" />
            <text x={F.left + 3} y={F.top + 10} font-size="8" fill="var(--color-text-muted)">out</text>
            <text x={F.right - 3} y={F.bottom - 4} font-size="8" text-anchor="end" fill="var(--color-text-muted)">in</text>
          </svg>
          <Show when={props.meter}>
            {(meter) => <ReductionMeter reduction={meter().reduction()} peak={meter().peak()} height={96} label="GR" />}
          </Show>
        </div>
      )}
    </Show>
  );
}
