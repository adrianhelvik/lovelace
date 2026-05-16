import { type JSX } from "solid-js";

interface Props {
  /** Left-channel peak (linear, 0..1+). */
  l: number;
  /** Right-channel peak (linear, 0..1+). */
  r: number;
  /** Width of each bar in px. */
  width?: number;
}

/**
 * Map a linear peak to a 0..1 bar position. `sqrt` gives a little more
 * resolution at quiet levels than a straight linear scale without going to a
 * full dB curve.
 */
function barPos(level: number): number {
  return Math.min(1, Math.sqrt(Math.max(0, level)));
}

/** A small stereo peak meter — two stacked bars that go green → amber → red. */
export default function Meter(props: Props): JSX.Element {
  const width = () => props.width ?? 56;
  const clipping = () => props.l > 0.999 || props.r > 0.999;

  const Bar = (p: { level: number }) => (
    <div
      class="relative h-1.5 rounded-sm overflow-hidden bg-black/45"
      style={{ width: `${width()}px` }}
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
  );

  return (
    <div
      class="flex items-center gap-1.5"
      title={`peak  L ${props.l.toFixed(2)}  R ${props.r.toFixed(2)}`}
    >
      <div class="flex flex-col gap-0.5">
        <Bar level={props.l} />
        <Bar level={props.r} />
      </div>
      <span
        class="w-1.5 h-1.5 rounded-full transition-colors"
        classList={{
          "bg-(--color-record)": clipping(),
          "bg-transparent": !clipping(),
        }}
        title={clipping() ? "clipping!" : ""}
      />
    </div>
  );
}

/** Linear amplitude → dBFS (peak), clamped to a -inf-friendly minimum. */
function linearToDb(level: number): string {
  if (level <= 1e-4) return "−∞";
  const db = 20 * Math.log10(level);
  return `${db >= 0 ? "+" : ""}${db.toFixed(1)}`;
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
      title={`peak ${props.level.toFixed(2)} (${linearToDb(props.level)} dB)`}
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

export { linearToDb };
