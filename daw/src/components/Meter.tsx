import { Show, createEffect, createSignal, type JSX } from "solid-js";
import { formatGainDb, gainToDb } from "../units";

interface Props {
  /** Left-channel peak (linear, 0..1+). */
  l: number;
  /** Right-channel peak (linear, 0..1+). */
  r: number;
  /** Width of each bar in px. */
  width?: number;
  /** Show the louder channel's peak in dB next to the bars. Default true. */
  showPeak?: boolean;
}

/** The engine clamps the output to ±1 before it measures the peak, so a level
 *  never goes above 1.0. A peak this close to 1.0 means the signal hit 0 dBFS. */
const CLIP_LEVEL = 0.999;

/** The bottom of the meters' dB range, for `aria-valuenow`. */
const METER_FLOOR_DB = -60;

/**
 * Map a linear peak to a 0..1 bar position. `sqrt` gives a little more
 * resolution at quiet levels than a straight linear scale without going to a
 * full dB curve.
 */
function barPos(level: number): number {
  return Math.min(1, Math.sqrt(Math.max(0, level)));
}

/** A small stereo peak meter: two bars marked L and R that go green → amber →
 *  red, the peak in dB, and a clip light. The clip light stays on after the
 *  signal hits 0 dBFS until it is clicked. */
export default function Meter(props: Props): JSX.Element {
  const width = () => props.width ?? 56;
  const peak = () => Math.max(props.l, props.r);
  const [clipped, setClipped] = createSignal(false);
  createEffect(() => {
    if (props.l > CLIP_LEVEL || props.r > CLIP_LEVEL) setClipped(true);
  });

  const Bar = (p: { channel: "L" | "R"; level: number }) => (
    <div class="flex items-center gap-0.5">
      <span class="text-[7px] font-mono leading-none text-(--color-text-muted)" aria-hidden="true">
        {p.channel}
      </span>
      <div
        class="relative h-1.5 rounded-sm overflow-hidden bg-black/45"
        style={{ width: `${width()}px` }}
        role="meter"
        aria-label={p.channel}
        aria-valuemin={METER_FLOOR_DB}
        aria-valuemax={0}
        aria-valuenow={Math.max(METER_FLOOR_DB, Math.min(0, gainToDb(p.level)))}
        aria-valuetext={formatGainDb(p.level)}
      >
        <div
          class="absolute inset-y-0 left-0"
          style={{
            width: `${barPos(p.level) * 100}%`,
            background:
              "linear-gradient(to right, #4ade80 0%, #4ade80 58%, #f0d061 78%, #ef4444 96%)",
            transition: "width 70ms linear",
          }}
        />
      </div>
    </div>
  );

  return (
    <div
      class="flex items-center gap-1.5"
      role="group"
      aria-label={`Master level, peak ${formatGainDb(peak())}`}
      title={`Peak L ${formatGainDb(props.l)}, R ${formatGainDb(props.r)}`}
    >
      <div class="flex flex-col gap-0.5">
        <Bar channel="L" level={props.l} />
        <Bar channel="R" level={props.r} />
      </div>
      <Show when={props.showPeak ?? true}>
        <span
          class="w-[7.5ch] text-right text-[9px] font-mono tabular leading-none text-(--color-text-muted)"
          title="Master peak level"
        >
          {formatGainDb(peak())}
        </span>
      </Show>
      <Show
        when={clipped()}
        fallback={<span class="w-1.5 h-1.5 shrink-0" aria-hidden="true" />}
      >
        <button
          class="-m-1 grid place-items-center p-1 shrink-0 rounded-full focus-visible:outline focus-visible:outline-2 focus-visible:outline-(--color-accent)"
          aria-label="Clipped. Click to reset"
          title="Clipped. Click to reset"
          onClick={() => setClipped(false)}
        >
          <span class="w-1.5 h-1.5 rounded-full bg-(--color-record)" />
        </button>
      </Show>
    </div>
  );
}

/** A thin vertical meter that sits beside a fader / inside a track header. The
 *  fill height tracks the peak (sqrt-scaled for a touch more low-level
 *  resolution); near clipping it goes solid red. */
export function MeterBarV(props: { level: number; class?: string }): JSX.Element {
  const pos = () => Math.min(1, Math.sqrt(Math.max(0, props.level)));
  const danger = () => props.level > 0.98;
  return (
    <div
      class={`relative w-1.5 h-full rounded-full overflow-hidden bg-black/45 shrink-0 ${props.class ?? ""}`}
      title={`Peak ${formatGainDb(props.level)}`}
    >
      <div
        class="absolute left-0 right-0 bottom-0 rounded-full pointer-events-none"
        style={{
          height: `${pos() * 100}%`,
          background: danger()
            ? "#ef4444"
            : "linear-gradient(to top, #4ade80, #65d989 70%, #f0d061 92%, #ef4444)",
          transition: "height 80ms linear",
        }}
      />
    </div>
  );
}

