import { formatGainDb, gainToDb, parseDecimal } from "../units";
import { For, Show, createMemo, createSignal, onCleanup, type JSX } from "solid-js";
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
      ? (1 - Math.exp(-t * TAU)) / (1 - Math.exp(-TAU))
      : (Math.exp(t * TAU) - 1) / (Math.exp(TAU) - 1);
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
  /** A value as the number a person types, without the unit. Default: the
   *  value itself. */
  toText?: (v: number) => string;
  /** The value of a typed number, or null when it is not one. Default: the
   *  number itself. */
  fromText?: (text: string) => number | null;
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
        toText: (v) => String(Math.round(v * 100)),
        fromText: (text) => { const v = parseDecimal(text); return Number.isFinite(v) ? v / 100 : null; },
      };
    case "volume":
    default:
      return {
        lo: 0, hi: 1.5, label: "Volume", fmt: formatGainDb,
        toText: (v) => { const db = gainToDb(v); return Number.isFinite(db) ? db.toFixed(1) : "-inf"; },
        fromText: (text) => { const db = parseDecimal(text); return Number.isFinite(db) ? 10 ** (db / 20) : null; },
      };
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
  hideClose?: boolean;
  onBeginEdit?: () => void;
  /** The grid new and dragged points snap to, in beats. Alt places a point
   *  freely. No snap without it. */
  snapBeats?: number;
  /** Beats per bar, for the bar a point sits on. Default 4. */
  beatsPerBar?: number;
}

const PAD = 7; // px inset so points don't clip at the top / bottom edges

/** Half the width of a point's value label, in pixels. */
const LABEL_ROOM = 64;

export default function AutomationOverlay(props: Props): JSX.Element {
  const range = () => props.range;

  const xOf = (beat: number) => beat * props.pixelsPerBeat;
  const yOf = (value: number) => {
    const { lo, hi } = range();
    const f = (value - lo) / (hi - lo || 1);
    return PAD + (1 - Math.max(0, Math.min(1, f))) * (props.height - 2 * PAD);
  };
  const beatFromX = (px: number, free = false) => {
    const raw = px / props.pixelsPerBeat;
    const grid = props.snapBeats ?? 0;
    const beat = !free && grid > 0 ? Math.round(raw / grid) * grid : raw;
    return Math.max(0, Math.min(props.songBeats, Number(beat.toFixed(9))));
  };
  /** Where a point sits: "bar 2" on a bar line, "bar 2.3" on a beat. */
  const barText = (beat: number) => {
    const perBar = Math.max(1, props.beatsPerBar ?? 4);
    const bar = Math.floor(beat / perBar + 1e-9);
    const inBar = beat - bar * perBar;
    if (Math.abs(inBar) < 1e-6) return `bar ${bar + 1}`;
    const beatNumber = Math.floor(inBar + 1e-9) + 1;
    const rest = inBar - (beatNumber - 1);
    return Math.abs(rest) < 1e-6 ? `bar ${bar + 1}.${beatNumber}` : `bar ${bar + 1}.${beatNumber}.${Math.round(rest * 24)}`;
  };
  /** How a point's label sits on the point: centred, or pushed in from the
   *  lane's edge so the whole label shows. "" starts it at the lane's left. */
  const labelShift = (beat: number) => {
    const x = xOf(beat);
    if (x < LABEL_ROOM) return "";
    return xOf(props.songBeats) - x < LABEL_ROOM ? "-translate-x-full" : "-translate-x-1/2";
  };
  const pointText = (point: { beat: number; value: number }) => `${range().fmt(point.value)} · ${barText(point.beat)}`;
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
    props.onBeginEdit?.();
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
    return {
      x: (e.clientX - r.left) * (r.width ? xOf(props.songBeats) / r.width : 1),
      y: (e.clientY - r.top) * (r.height ? props.height / r.height : 1),
    };
  };

  /** The curve with one more point. Only the points a person makes are
   *  stored. Before the first point the value is the first point's, and after
   *  the last it is the last point's. */
  function pointsWithNewPoint(beat: number, value: number): AutoPoint[] {
    const cur = activeCurve();
    const curve = cur === "linear" ? undefined : cur;
    return [...props.points.filter((point) => point.beat !== beat), { beat, value, curve }]
      .sort((a, b) => a.beat - b.beat);
  }

  let stopTracking: (() => void) | undefined;
  onCleanup(() => stopTracking?.());

  /** The point a click or the keyboard picked, by its index in `points`. */
  const [selectedKey, setSelectedKey] = createSignal<number | null>(null);
  const selected = () => { const key = selectedKey(); return key != null && props.points[key] ? key : null; };
  /** The point that takes the lane's one Tab stop: the selected one, else the
   *  first in time. */
  const tabStop = () => selected() ?? livePoints()[0]?.key ?? null;
  let svgEl: SVGSVGElement | undefined;
  const focusPoint = (key: number) => queueMicrotask(() => svgEl?.querySelector<SVGCircleElement>(`[data-pt="${key}"]`)?.focus());
  /** The last press on a point, to tell a double press from two clicks. */
  let lastPress: { key: number; at: number } | null = null;
  const DOUBLE_PRESS_MS = 400;

  function onPointerDown(e: PointerEvent) {
    if (e.button !== 0 || drag()) return;
    e.preventDefault();
    e.stopPropagation();
    const svg = e.currentTarget as SVGSVGElement;
    const ownerWindow = svg.ownerDocument.defaultView;
    if (!ownerWindow) return;
    const { x, y } = localXY(e, svg);
    const ptKey = (e.target as Element).closest?.("[data-pt]")?.getAttribute("data-pt");
    let key: number;
    let beat: number;
    let value: number;
    if (ptKey == null) props.onBeginEdit?.();
    if (ptKey != null) {
      key = Number(ptKey);
      const point = props.points[key];
      if (!point) return;
      setSelectedKey(key);
      ((e.target as Element).closest("[data-pt]") as SVGElement | null)?.focus();
      const now = performance.now();
      const double = e.detail >= 2 || (lastPress?.key === key && now - lastPress.at < DOUBLE_PRESS_MS);
      lastPress = double ? null : { key, at: now };
      if (double) { startTyping(key); return; }
      beat = point.beat;
      value = point.value;
    } else {
      beat = beatFromX(x, e.altKey);
      value = valueFromY(y);
      const next = pointsWithNewPoint(beat, value);
      props.onChange(next);
      key = next.findIndex((point) => point.beat === beat && point.value === value);
      setSelectedKey(key);
    }
    // Keep the initial grab offset: grabbing the edge of a handle must not
    // jump its center to the mouse. Track on the actual owning window, since
    // reactive point handles can be replaced and the pointer can leave the SVG.
    const offsetX = x - xOf(beat);
    const offsetY = y - yOf(value);
    const pointerId = e.pointerId;
    setDrag({ key, beat, value });
    const move = (event: PointerEvent) => {
      if (event.pointerId !== pointerId) return;
      event.preventDefault();
      event.stopPropagation();
      const position = localXY(event, svg);
      const next = { key, beat: beatFromX(position.x - offsetX, event.altKey), value: valueFromY(position.y - offsetY) };
      const d = drag();
      if (d && d.beat === next.beat && d.value === next.value) return;
      if (!moved && ptKey != null) props.onBeginEdit?.();
      moved = true;
      setDrag(next);
    };
    let moved = false;
    const cleanup = () => {
      ownerWindow.removeEventListener("pointermove", move, true);
      ownerWindow.removeEventListener("pointerup", finish, true);
      ownerWindow.removeEventListener("pointercancel", cancelPointer, true);
      ownerWindow.removeEventListener("blur", cancel);
      svg.removeEventListener("lostpointercapture", cancelPointer);
      stopTracking = undefined;
      if (svg.hasPointerCapture?.(pointerId)) svg.releasePointerCapture(pointerId);
    };
    const cancel = () => { cleanup(); setDrag(null); };
    const cancelPointer = (event: PointerEvent) => {
      if (event.pointerId === pointerId) cancel();
    };
    const finish = (event: PointerEvent) => {
      if (event.pointerId !== pointerId) return;
      move(event);
      cleanup();
      // A click that did not move the point leaves the curve as it was.
      if (moved || ptKey == null) commitLive();
      else setDrag(null);
    };
    stopTracking = cancel;
    ownerWindow.addEventListener("pointermove", move, true);
    ownerWindow.addEventListener("pointerup", finish, true);
    ownerWindow.addEventListener("pointercancel", cancelPointer, true);
    ownerWindow.addEventListener("blur", cancel);
    svg.addEventListener("lostpointercapture", cancelPointer);
    try { svg.setPointerCapture?.(pointerId); } catch { /* Window tracking also works without capture. */ }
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

  function onPointKeyDown(e: KeyboardEvent, key: number) {
    const point = props.points[key];
    if (!point || !["ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown", "Delete", "Backspace"].includes(e.key)) return;
    e.preventDefault();
    e.stopPropagation();
    const svg = (e.currentTarget as SVGCircleElement).ownerSVGElement;
    if (e.key.startsWith("Arrow") && !(e.shiftKey || e.key === "ArrowUp" || e.key === "ArrowDown")) {
      // Handled below as a move between points, which is no edit.
    } else props.onBeginEdit?.();
    if (e.key === "Delete" || e.key === "Backspace") {
      props.onChange(props.points.filter((_, i) => i !== key));
      return;
    }
    if ((e.key === "ArrowLeft" || e.key === "ArrowRight") && !e.shiftKey) {
      // The side arrows go to the point before or after this one.
      const order = livePoints();
      const at = order.findIndex((p) => p.key === key);
      const next = order[at + (e.key === "ArrowLeft" ? -1 : 1)];
      if (next) { setSelectedKey(next.key); focusPoint(next.key); }
      return;
    }
    const fine = e.altKey ? 0.1 : 1;
    const beatStep = 0.25 * fine;
    const valueStep = (range().hi - range().lo) / 100 * fine;
    const beat = Math.max(0, Math.min(props.songBeats, point.beat + (e.key === "ArrowLeft" ? -beatStep : e.key === "ArrowRight" ? beatStep : 0)));
    const value = Math.max(range().lo, Math.min(range().hi, point.value + (e.key === "ArrowDown" ? -valueStep : e.key === "ArrowUp" ? valueStep : 0)));
    props.onChange(props.points.map((p, i) => i === key ? { ...p, beat, value } : p));
    queueMicrotask(() => svg?.querySelector<SVGCircleElement>(`[data-pt="${key}"]`)?.focus());
  }
  function onLaneContextMenu(e: MouseEvent) {
    e.preventDefault();
    e.stopPropagation();
    const svg = e.currentTarget as SVGSVGElement;
    const { x, y } = localXY(e, svg);
    openContextMenu(e, [
      menuItem("Add point here", () => {
        props.onBeginEdit?.();
        props.onChange(pointsWithNewPoint(beatFromX(x, e.altKey), valueFromY(y)));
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
  const pointKeys = createMemo(() => props.points.map((_, i) => i));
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
  const [hovered, setHovered] = createSignal<number | null>(null);
  /** The point whose value shows: the dragged one, else the one under the
   *  pointer or with focus. */
  const shownPoint = () => {
    const d = drag();
    if (d) return { beat: d.beat, value: d.value };
    const key = hovered();
    return key == null ? null : props.points[key] ?? null;
  };
  const [typing, setTyping] = createSignal<{ key: number; text: string } | null>(null);
  function startTyping(key: number) {
    const point = props.points[key];
    if (!point) return;
    setTyping({ key, text: range().toText ? range().toText!(point.value) : String(Number(point.value.toFixed(4))) });
  }
  function commitTyping() {
    const t = typing();
    setTyping(null);
    if (!t) return;
    const parsed = range().fromText ? range().fromText!(t.text) : parseDecimal(t.text);
    if (parsed == null || !Number.isFinite(parsed)) return;
    const value = Math.max(range().lo, Math.min(range().hi, parsed));
    props.onBeginEdit?.();
    props.onChange(props.points.map((p, i) => (i === t.key ? { ...p, value } : p)));
  }

  return (
    <div class="absolute inset-0 z-20" style={{ "touch-action": "none" }}>
      <svg
        ref={svgEl}
        class="absolute left-0 top-0 cursor-crosshair"
        width={xOf(props.songBeats)}
        height={props.height}
        onPointerDown={onPointerDown}
        onContextMenu={onLaneContextMenu}
      >
        {/* faint band so the editable area reads as "active" */}
        <rect x="0" y="0" width="100%" height="100%" fill="var(--color-scrim)" />
        {/* mid / baseline guide */}
        <line x1="0" y1={yOf((range().lo + range().hi) / 2)} x2="100%" y2={yOf((range().lo + range().hi) / 2)} stroke="var(--color-border)" stroke-dasharray="2 4" />
        <polyline
          points={polyPoints()}
          fill="none"
          stroke={props.trackColor}
          stroke-width="1.5"
          stroke-dasharray={pts().length === 0 ? "4 3" : undefined}
          opacity={pts().length === 0 ? 0.5 : 0.95}
        />
        {/* One circle per point index, so a circle stays the same element
            while it moves, and keeps the focus and a double-click. */}
        <For each={pointKeys()}>
          {(key) => {
            const q = () => pts().find((p) => p.key === key) ?? { beat: 0, value: 0, key };
            return (
            <circle
              data-pt={key}
              tabindex={key === tabStop() ? 0 : -1}
              role="button"
              aria-pressed={selected() === key}
              aria-label={`${range().label}: ${pointText(q())}. Left and right go to the next point. Up and down change its value. Shift with left or right moves it. Enter types a value. Delete removes it.`}
              cx={xOf(q().beat)}
              cy={yOf(q().value)}
              r={selected() === key ? 5.5 : 4.5}
              fill={props.trackColor}
              stroke={selected() === key ? "var(--color-text)" : "var(--color-bg)"}
              stroke-width={selected() === key ? 2 : 1.25}
              class="cursor-grab focus:stroke-white focus:stroke-2 focus:outline-none"
              onKeyDown={(e) => { if (e.key === "Enter") { e.preventDefault(); e.stopPropagation(); startTyping(key); } else onPointKeyDown(e, key); }}
              onContextMenu={(e) => onPointContextMenu(e, key)}
              onPointerEnter={() => setHovered(key)}
              onPointerLeave={() => setHovered((key) => (key === key ? null : key))}
              onFocus={() => { setHovered(key); setSelectedKey(key); }}
              onBlur={() => setHovered((key) => (key === key ? null : key))}
              onDblClick={(e) => { e.stopPropagation(); startTyping(key); }}
            />
            );
          }}
        </For>
      </svg>
      {/* top-left label / shape picker / close affordance */}
      <div class="absolute top-0.5 left-1 flex items-center gap-1 pointer-events-auto">
        <span class="text-[10px] font-mono px-1 rounded bg-(--color-bg)/70" style={{ color: props.trackColor }}>
          {range().label}
        </span>
        <Show when={pts().length >= 2}>
          <div class="flex items-center rounded bg-(--color-bg)/70 overflow-hidden" title="curve shape (applies to the whole envelope)">
            <For each={CURVE_SHAPES}>
              {(s) => (
                <button
                  class="toggle text-[10px] leading-none w-4 h-3.5 font-mono"
                  aria-label={s.label}
                  aria-pressed={activeCurve() === s.kind}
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
        <Show when={!props.hideClose}><button
          class="text-[10px] leading-none w-3.5 h-3.5 rounded bg-(--color-bg)/70 text-(--color-text-muted) hover:text-(--color-text) hover:bg-(--color-panel-hi)"
          onClick={(e) => {
            e.stopPropagation();
            props.onClose();
          }}
          title="hide automation"
        >
          ✕
        </button></Show>
      </div>
      <Show when={selected() != null && !typing() && !drag()}>
        <span class="pointer-events-none absolute bottom-0.5 left-1 rounded bg-(--color-bg)/85 px-1 text-[11px] text-(--color-text-dim)">
          Double-click a point to type its value
        </span>
      </Show>
      <Show when={shownPoint()}>
        {(point) => (
          <span class={`absolute z-10 whitespace-nowrap rounded bg-(--color-bg)/90 px-1 font-mono text-[10px] text-(--color-text) pointer-events-none ${labelShift(point().beat)}`}
            style={{ left: `${labelShift(point().beat) === "" ? 0 : xOf(point().beat)}px`, top: `${yOf(point().value) < 30 ? yOf(point().value) + 8 : yOf(point().value) - 20}px` }}>
            {pointText(point())}
          </span>
        )}
      </Show>
      <Show when={typing()}>
        {(t) => {
          const point = () => props.points[t().key];
          return (
            <Show when={point()}>
              <input
                ref={(el) => queueMicrotask(() => { el.focus(); el.select(); })}
                type="text" inputMode="decimal"
                aria-label={`${range().label} at ${barText(point()!.beat)}`}
                class="absolute z-30 w-16 -translate-x-1/2 rounded border border-(--color-accent) bg-(--color-bg) px-1 text-right font-mono text-[10px] text-(--color-text) outline-none"
                style={{ left: `${xOf(point()!.beat)}px`, top: `${Math.max(0, yOf(point()!.value) - 22)}px` }}
                value={t().text}
                onInput={(e) => setTyping({ key: t().key, text: e.currentTarget.value })}
                onPointerDown={(e) => e.stopPropagation()}
                onKeyDown={(e) => {
                  e.stopPropagation();
                  if (e.key === "Enter") { e.preventDefault(); commitTyping(); }
                  else if (e.key === "Escape") { e.preventDefault(); setTyping(null); }
                }}
                onBlur={() => { if (typing()) commitTyping(); }}
              />
            </Show>
          );
        }}
      </Show>
    </div>
  );
}
