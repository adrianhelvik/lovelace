import { For, Show, createMemo, type JSX } from "solid-js";
import { paramAutomated } from "../effects";
import { TIME_FRAME, delayDrag, delayPicture, delayTitle, noteLengthSeconds, reverbPicture, secondsText } from "../timePicture";
import type { EffectSpec } from "../types";
import { pictureDrag } from "./pictureDrag";

const F = TIME_FRAME;

/** The echoes of a delay as bars, with the time as a note length at the
 *  song's tempo and buttons for the common note lengths. */
export function DelayPicture(props: { effect: EffectSpec; onParam: (param: number, value: number) => void; bpm?: number; beatsPerBar?: number }): JSX.Element {
  const picture = createMemo(() => delayPicture(props.effect, props.bpm ?? 0, props.beatsPerBar ?? 4));
  const drag = pictureDrag<{ start: EffectSpec }>(F,
    () => ({ start: structuredClone(props.effect) }),
    ({ start }, dx, dy) => {
      for (const [param, value] of delayDrag(start, dx, dy)) if (props.effect.params[param] !== value) props.onParam(param, value);
    });
  const timeLocked = () => paramAutomated(props.effect, 0);
  return (
    <div class="flex flex-col gap-1">
      <svg viewBox={`0 0 ${F.width} ${F.height}`} class="block w-full touch-none select-none" style={{ cursor: "grab" }}
        data-effect-picture="delay" role="img" aria-label={`Echoes every ${picture().time}`}
        on:pointerdown={drag.onPointerDown} on:pointermove={drag.onPointerMove} on:pointerup={drag.onPointerUp} on:pointercancel={drag.onPointerUp}>
        <title>{delayTitle(props.effect)}</title>
        <rect x={F.left} y={F.top} width={F.right - F.left} height={F.bottom - F.top} rx="3" fill="var(--color-meter-track)" />
        <For each={picture().beats}>
          {(beat) => <line x1={beat.x} x2={beat.x} y1={F.top} y2={F.bottom} stroke={beat.bar ? "var(--color-border-strong)" : "var(--color-border)"} />}
        </For>
        <Show when={picture().dry}>
          {(dry) => <rect x={dry().x + 1} y={dry().y} width="4" height={F.bottom - dry().y} rx="1" fill="var(--color-text-muted)" />}
        </Show>
        <For each={picture().echoes}>
          {(echo, i) => <rect x={echo.x - 2} y={echo.y} width="4" height={F.bottom - echo.y} rx="1" fill="var(--color-accent-bright)" fill-opacity={i() === 0 ? 1 : 0.75} />}
        </For>
        <text x={F.left + 3} y={F.height - 2} font-size="8" fill="var(--color-text-muted)">0</text>
        <text x={F.right - 3} y={F.height - 2} font-size="8" text-anchor="end" fill="var(--color-text-muted)">3 s</text>
      </svg>
      <div class="flex flex-wrap items-center gap-1">
        <span class="mr-auto font-mono text-[10px] tabular text-(--color-text)" data-delay-time>
          {picture().time}<Show when={picture().noteLength}>{(label) => <span class="text-(--color-accent-bright)"> · {label()}</span>}</Show>
        </span>
        <For each={picture().quick}>
          {(length) => (
            <button class="rounded border px-1.5 py-0.5 font-mono text-[10px] transition-colors disabled:opacity-40"
              classList={{
                "border-(--color-accent) bg-(--color-accent)/20 text-(--color-accent-bright)": length.current,
                "border-(--color-border) text-(--color-text-muted) hover:bg-(--color-panel-hi)": !length.current,
              }}
              aria-pressed={length.current} aria-label={`Echo every ${length.label} note`} disabled={timeLocked()}
              title={timeLocked() ? "A curve sets the time" : `${secondsText(length.seconds)} at the song's tempo`}
              onClick={() => props.onParam(0, noteLengthSeconds(length.seconds))}>
              {length.label}
            </button>
          )}
        </For>
      </div>
    </div>
  );
}

/** How the tail of a reverb dies away: the low end, and the top end that
 *  the damping shortens. */
export function ReverbPicture(props: { effect: EffectSpec }): JSX.Element {
  const picture = createMemo(() => reverbPicture(props.effect));
  return (
    <svg viewBox={`0 0 ${F.width} ${F.height}`} class="block w-full" data-effect-picture="reverb" role="img"
      aria-label={`The tail falls by 60 dB in ${secondsText(picture().lowSeconds)}`}>
      <title>How the tail of one short sound dies away. The orange line is the low end, the blue line the top end. The size sets the length, the damping shortens the top end.</title>
      <rect x={F.left} y={F.top} width={F.right - F.left} height={F.bottom - F.top} rx="3" fill="var(--color-meter-track)" />
      <For each={picture().ticks}>
        {(tick) => <>
          <line x1={tick.x} x2={tick.x} y1={F.top} y2={F.bottom} stroke="var(--color-border)" />
          <text x={tick.x} y={F.height - 2} font-size="8" text-anchor="middle" fill="var(--color-text-muted)">{tick.label}</text>
        </>}
      </For>
      <path d={picture().low} fill="var(--color-accent)" fill-opacity="0.18" stroke="var(--color-accent-bright)" stroke-width="1.5" stroke-linejoin="round" />
      <path d={picture().high} fill="var(--color-bus)" fill-opacity="0.12" stroke="var(--color-bus)" stroke-width="1" stroke-linejoin="round" />
      <text x={F.right - 4} y={F.top + 10} font-size="8" text-anchor="end" fill="var(--color-text)">
        {`lows ${secondsText(picture().lowSeconds)} · highs ${secondsText(picture().highSeconds)}`}
      </text>
    </svg>
  );
}
