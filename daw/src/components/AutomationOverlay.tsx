import { For, Show, createSignal, type JSX } from "solid-js";
import type { AutoPoint, CurveKind } from "../types";
import { menuItem, menuSeparator, openContextMenu } from "../contextMenu";

/** The interpolation-shape choices, in picker order. */
const CURVE_SHAPES: ReadonlyArray<{ kind: CurveKind; glyph: string; label: string }> = [
  { kind: "linear", glyph: "╱", label: "Linear" },
  { kind: "exponential", glyph: "⌐", label: "Exponential" },
  { kind: "logarithmic", glyph: "⌎", label: "Logarithmic" },
  { kind: "step", glyph: "⊓", label: "Step (hold)" },
];

/** Shaped fraction 0..1 across a segment, ported verbatim from the runtime
 *  `CurveEnvelope::shape` (`src/stdlib/env.rs`) so the drawn curve matches what
 *  the engine renders. `step` is handled in the path builder (sample-and-hold),
 *  not here. `TAU = 5` exactly as the runtime. */
function shapeFrac(easing: CurveKind, t: number, rising: boolean): number {
  const TAU = 5.0;
  if (easing === "exponential") {
    return rising
      ? 1 - Math.exp(-t * TAU)
      : 1 - (1 / Math.exp(-(1 - t) * TAU)) * Math.exp(-t * TAU);
  }
  if (easing === "logarithmic") {
    if (rising) {
      const scaled = t * (Math.exp(TAU) - 1) + 1;
      return Math.log(scaled) / TAU;
    }
    const scaled = (1 - t) * (Math.exp(TAU) - 1) + 1;
    return 1 - Math.log(scaled) / TAU;
  }
  return t; // linear (step never reaches here)
}

/** The value range / labelling of an automatable parameter. */
export interface AutoRange {
  lo: number;
  hi: number;
  label: string;
  fmt: (v: number) => string;
}

/** Editable value range for the built-in track parameters (volume / pan). */
export function paramRange(param: string): AutoRange {
  switch (param) {
    case "pan":
      return {
        lo: -1,
        hi: 1,
        label: "Pan",
        fmt: (v) => (Math.abs(v) < 1e-3 ? "C" : (v < 0 ? "L" : "R") + Math.round(Math.abs(v) * 100)),
      };
    case "volume":
    default:
      return { lo: 0, hi: 1.5, label: "Volume", fmt: (v) => v.toFixed(2) };
  }
}

interface Props {
  /** Value range + label + display formatter for the curve being edited. */
  range: AutoRange;
  /** Current curve (any order; rendered sorted by beat). */
  points: AutoPoint[];
  /** The parameter's static value — shown as a flat baseline when there are
   *  fewer than two points (the emitter still uses the static value then). */
  staticValue: number;
  /** Total timeline length in beats (x clamp for dragged / added points). */
  songBeats: number;
  pixelsPerBeat: number;
  /** Lane height in px (the overlay fills it). */
  height: number;
  trackColor: string;
  /** Commit a new curve (already includes the edit). */
  onChange: (points: AutoPoint[]) => void;
  /** Turn the overlay off for this track. */
  onClose: () => void;
}

const PAD = 7; // px inset so points don't clip at the top / bottom edges

export default function AutomationOverlay(props: Props): JSX.Element {
  const range = () => props.range;

  const xOf = (beat: number) => beat * props.pixelsPerBeat;
  const yOf = (value: number) => {
    const { lo, hi } = range();
    const f = (value - lo) / (hi - lo || 1);
    return PAD + (1 - Math.max(0, Math.min(1, f))) * (props.height - 2 * PAD);
  };
  const beatFromX = (px: number) => Math.max(0, Math.min(props.songBeats, px / props.pixelsPerBeat));
  const valueFromY = (py: number) => {
    const { lo, hi } = range();
    const f = 1 - (py - PAD) / (props.height - 2 * PAD || 1);
    return lo + Math.max(0, Math.min(1, f)) * (hi - lo);
  };

  // Drag state: which point (by its index in the *committed* `points` array)
  // is being moved, plus its live position. `null` when idle.
  const [drag, setDrag] = createSignal<{ key: number; beat: number; value: number } | null>(null);

  /** The single easing shared by the whole envelope. The emitter collapses to
   *  one envelope-level easing (first non-Linear point wins — see the Tier 2.4
   *  doc), so the honest UI is a per-curve shape, not per-point. We keep every
   *  point's `curve` in lockstep, so reading the first non-Linear is exact. */
  const activeCurve = (): CurveKind =>
    props.points.find((p) => p.curve && p.curve !== "linear")?.curve ?? "linear";

  /** Set the envelope shape — writes it to every point (Linear stored as absent
   *  so the JSON / emit stays byte-identical to a plain linear curve). */
  const setShape = (kind: CurveKind) => {
    props.onChange(
      props.points.map((p) => ({ beat: p.beat, value: p.value, curve: kind === "linear" ? undefined : kind })),
    );
  };

  /** The points to render — the committed curve, with the dragged one replaced
   *  by its live position, re-sorted. `curve` is preserved through the drag. */
  const livePoints = (): Array<AutoPoint & { key: number }> => {
    const d = drag();
    const out = props.points.map((p, i) => ({ ...p, key: i }));
    if (d) {
      const idx = out.findIndex((p) => p.key === d.key);
      if (idx >= 0) out[idx] = { beat: d.beat, value: d.value, curve: out[idx]!.curve, key: d.key };
    }
    return out.sort((a, b) => a.beat - b.beat);
  };
  const commitLive = () => {
    const d = drag();
    if (!d) return;
    props.onChange(livePoints().map(({ beat, value, curve }) => ({ beat, value, curve })));
    setDrag(null);
  };

  const localXY = (e: PointerEvent | MouseEvent, el: SVGSVGElement) => {
    const r = el.getBoundingClientRect();
    return { x: e.clientX - r.left, y: e.clientY - r.top };
  };

  function onPointerDown(e: PointerEvent) {
    if (e.button !== 0) return; // right-click → context menu (separate handler)
    e.preventDefault();
    e.stopPropagation();
    const svg = e.currentTarget as SVGSVGElement;
    const { x, y } = localXY(e, svg);
    const target = e.target as Element;
    const ptKey = target.getAttribute?.("data-pt");
    svg.setPointerCapture(e.pointerId);
    if (ptKey != null) {
      const key = Number(ptKey);
      const p = props.points[key];
      if (p) setDrag({ key, beat: p.beat, value: p.value });
      return;
    }
    // Empty space → add a new point here, then drag it. The new point inherits
    // the envelope's active shape so the whole curve stays in lockstep.
    const beat = beatFromX(x);
    const value = valueFromY(y);
    const cur = activeCurve();
    const stamp = cur === "linear" ? undefined : cur;
    const next = [...props.points, { beat, value, curve: stamp }];
    props.onChange(next.slice().sort((a, b) => a.beat - b.beat));
    // The new point's index after sorting:
    const sortedNext = next.slice().sort((a, b) => a.beat - b.beat);
    const key = sortedNext.findIndex((q) => q.beat === beat && q.value === value);
    setDrag({ key: key < 0 ? next.length - 1 : key, beat, value });
  }
  function onPointerMove(e: PointerEvent) {
    const d = drag();
    if (!d) return;
    const svg = e.currentTarget as SVGSVGElement;
    const { x, y } = localXY(e, svg);
    setDrag({ key: d.key, beat: beatFromX(x), value: valueFromY(y) });
  }
  function onPointerUp(e: PointerEvent) {
    const svg = e.currentTarget as SVGSVGElement;
    if (svg.hasPointerCapture(e.pointerId)) svg.releasePointerCapture(e.pointerId);
    commitLive();
  }

  function onPointContextMenu(e: MouseEvent, key: number) {
    e.preventDefault();
    e.stopPropagation();
    openContextMenu(e, [
      menuItem("Delete point", () => props.onChange(props.points.filter((_, i) => i !== key))),
      menuSeparator,
      menuItem("Clear automation", () => props.onChange([])),
      menuItem(`Hide ${range().label.toLowerCase()} automation`, () => props.onClose()),
    ]);
  }
  function onLaneContextMenu(e: MouseEvent) {
    e.preventDefault();
    e.stopPropagation();
    const svg = e.currentTarget as SVGSVGElement;
    const { x, y } = localXY(e, svg);
    openContextMenu(e, [
      menuItem("Add point here", () => {
        const cur = activeCurve();
        const stamp = cur === "linear" ? undefined : cur;
        props.onChange([...props.points, { beat: beatFromX(x), value: valueFromY(y), curve: stamp }].sort((a, b) => a.beat - b.beat));
      }),
      menuSeparator,
      ...CURVE_SHAPES.map((s) =>
        menuItem(`${s.glyph}  ${s.label}${activeCurve() === s.kind ? "  ✓" : ""}`, () => setShape(s.kind), {
          disabled: props.points.length < 2,
        }),
      ),
      menuSeparator,
      menuItem("Clear automation", () => props.onChange([]), { disabled: props.points.length === 0 }),
      menuItem(`Hide ${range().label.toLowerCase()} automation`, () => props.onClose()),
    ]);
  }

  const pts = () => livePoints();
  /** Render the curve as a polyline, sampling the active easing so exp/log read
   *  as real curves and step reads as a staircase. Matches `shapeFrac` (and
   *  hence the runtime). The pre-first / post-last holds are flat, exactly as
   *  the runtime clamps outside the breakpoint range. */
  const polyPoints = () => {
    const p = pts();
    if (p.length === 0) return `0,${yOf(props.staticValue)} ${xOf(props.songBeats)},${yOf(props.staticValue)}`;
    const easing = activeCurve();
    const segs: string[] = [`0,${yOf(p[0]!.value)}`, `${xOf(p[0]!.beat)},${yOf(p[0]!.value)}`];
    for (let i = 0; i < p.length - 1; i++) {
      const a = p[i]!;
      const b = p[i + 1]!;
      if (easing === "step") {
        // Hold a's value across the segment, then jump at b's beat.
        segs.push(`${xOf(b.beat)},${yOf(a.value)}`);
        segs.push(`${xOf(b.beat)},${yOf(b.value)}`);
        continue;
      }
      if (easing === "linear") {
        segs.push(`${xOf(b.beat)},${yOf(b.value)}`);
        continue;
      }
      // exp / log: sample the shaped fraction across the segment.
      const rising = b.value >= a.value;
      const STEPS = 18;
      for (let k = 1; k <= STEPS; k++) {
        const t = k / STEPS;
        const beat = a.beat + t * (b.beat - a.beat);
        const value = a.value + (b.value - a.value) * shapeFrac(easing, t, rising);
        segs.push(`${xOf(beat)},${yOf(value)}`);
      }
    }
    segs.push(`${xOf(props.songBeats)},${yOf(p[p.length - 1]!.value)}`);
    return segs.join(" ");
  };
  const liveLabel = () => {
    const d = drag();
    if (!d) return null;
    return `${range().fmt(d.value)} @ ${(d.beat / 1).toFixed(2)} beats`;
  };

  return (
    <div class="absolute inset-0 z-20" style={{ "touch-action": "none" }}>
      <svg
        class="absolute left-0 top-0 cursor-crosshair"
        width={xOf(props.songBeats)}
        height={props.height}
        onPointerDown={onPointerDown}
        onPointerMove={onPointerMove}
        onPointerUp={onPointerUp}
        onPointerCancel={onPointerUp}
        onContextMenu={onLaneContextMenu}
      >
        {/* faint band so the editable area reads as "active" */}
        <rect x="0" y="0" width="100%" height="100%" fill="rgba(20,22,28,0.45)" />
        {/* mid / baseline guide */}
        <line x1="0" y1={yOf((range().lo + range().hi) / 2)} x2="100%" y2={yOf((range().lo + range().hi) / 2)} stroke="rgba(255,255,255,0.08)" stroke-dasharray="2 4" />
        <polyline
          points={polyPoints()}
          fill="none"
          stroke={props.trackColor}
          stroke-width="1.5"
          stroke-dasharray={pts().length === 0 ? "4 3" : undefined}
          opacity={pts().length === 0 ? 0.5 : 0.95}
        />
        <For each={pts()}>
          {(q) => (
            <circle
              data-pt={q.key}
              cx={xOf(q.beat)}
              cy={yOf(q.value)}
              r="4.5"
              fill={props.trackColor}
              stroke="#0c0e12"
              stroke-width="1.25"
              class="cursor-grab"
              onContextMenu={(e) => onPointContextMenu(e, q.key)}
            />
          )}
        </For>
      </svg>
      {/* top-left label / shape picker / close affordance */}
      <div class="absolute top-0.5 left-1 flex items-center gap-1 pointer-events-auto">
        <span class="text-[9px] font-mono px-1 rounded bg-(--color-bg)/70" style={{ color: props.trackColor }}>
          {range().label}
        </span>
        <Show when={pts().length >= 2}>
          <div class="flex items-center rounded bg-(--color-bg)/70 overflow-hidden" title="curve shape (applies to the whole envelope)">
            <For each={CURVE_SHAPES}>
              {(s) => (
                <button
                  class="text-[10px] leading-none w-4 h-3.5 font-mono"
                  classList={{
                    "bg-(--color-accent) text-[#18130a]": activeCurve() === s.kind,
                    "text-(--color-text-muted) hover:text-(--color-text) hover:bg-(--color-panel-hi)": activeCurve() !== s.kind,
                  }}
                  onClick={(e) => {
                    e.stopPropagation();
                    setShape(s.kind);
                  }}
                  title={s.label}
                >
                  {s.glyph}
                </button>
              )}
            </For>
          </div>
        </Show>
        <button
          class="text-[9px] leading-none w-3.5 h-3.5 rounded bg-(--color-bg)/70 text-(--color-text-muted) hover:text-(--color-text) hover:bg-(--color-panel-hi)"
          onClick={(e) => {
            e.stopPropagation();
            props.onClose();
          }}
          title="hide automation"
        >
          ✕
        </button>
      </div>
      <Show when={liveLabel()}>
        <span class="absolute bottom-0.5 left-1 text-[9px] font-mono px-1 rounded bg-(--color-bg)/80 text-(--color-text-dim) pointer-events-none">
          {liveLabel()}
        </span>
      </Show>
    </div>
  );
}
