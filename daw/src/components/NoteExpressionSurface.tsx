import { For, Show, createEffect, createMemo, createSignal, onCleanup, type JSX } from "solid-js";
import {
  DEFAULT_TREMOLO,
  DEFAULT_VIBRATO,
  expressionValueAt,
  withBend,
  withExpressionPoints,
  withPeriodicExpression,
} from "../noteExpression";
import type { Note, NoteExpressionCurve, NoteExpressionRange, NoteExpressionRate, PeriodicNoteExpression } from "../types";
import UiIcon from "./UiIcon";
import ScrubValue from "./ScrubValue";
import DecimalInput from "./DecimalInput";
import { formatBeats, formatSemitones } from "../units";

type ExpressionKind = "bend" | "vibrato" | "tremolo" | "velocity";
type ExpressionPoint = NonNullable<NoteExpressionRange["points"]>[number];

export interface NoteExpressionSurfaceProps {
  note: Note;
  notes: Note[];
  bpm: number;
  color: string;
  initialKind?: ExpressionKind;
  onTransform: (edit: (note: Note) => Note) => void;
  onBeginEdit: () => void;
  onClose: () => void;
}

const KINDS: ReadonlyArray<{ kind: ExpressionKind; label: string; icon: string }> = [
  { kind: "bend", label: "Pitch", icon: "rise" },
  { kind: "vibrato", label: "Vibrato", icon: "wave" },
  { kind: "tremolo", label: "Tremolo", icon: "pulse" },
  { kind: "velocity", label: "Velocity", icon: "velocity" },
];
const SHAPES: ReadonlyArray<{ label: string; icon: string; positions: number[] }> = [
  { label: "Constant", icon: "constant", positions: [1, 1] },
  { label: "Rise", icon: "rise", positions: [0, 1] },
  { label: "Fall", icon: "fall", positions: [1, 0] },
  { label: "Swell", icon: "wave", positions: [0, 1, 0] },
];
const CURVES: ReadonlyArray<{ value: NoteExpressionCurve; label: string; glyph: string }> = [
  { value: "linear", label: "Linear", glyph: "╱" },
  { value: "ease_in", label: "Ease in", glyph: "⌒" },
  { value: "ease_out", label: "Ease out", glyph: "⌢" },
  { value: "ease_in_out", label: "Ease in and out", glyph: "∿" },
];
const BEAT_RATES = [4, 2, 1, 0.5, 0.25] as const;
const beatRateLabel = (value: number) => value === 4 ? "1/1" : value === 2 ? "1/2" : value === 1 ? "1/4" : value === 0.5 ? "1/8" : "1/16";
const iconButton = "grid h-6 w-6 shrink-0 place-items-center rounded text-(--color-text-muted) transition-colors hover:bg-(--color-hover) hover:text-(--color-text) focus-visible:outline focus-visible:outline-1 focus-visible:outline-(--color-accent)";

function limits(kind: ExpressionKind): { min: number; max: number; neutral: number; shaped: number } {
  if (kind === "bend") return { min: -24, max: 24, neutral: 0, shaped: 7 };
  if (kind === "vibrato") return { min: 0, max: 200, neutral: 0, shaped: 30 };
  if (kind === "tremolo") return { min: 0, max: 1, neutral: 0, shaped: 0.65 };
  return { min: 0, max: 1, neutral: 0.8, shaped: 0.8 };
}

function expressionFor(note: Note, kind: ExpressionKind): NoteExpressionRange | PeriodicNoteExpression | undefined {
  if (kind === "velocity") return undefined;
  return kind === "bend" ? note.expression?.bend : note.expression?.[kind];
}

function neutralRange(kind: ExpressionKind): NoteExpressionRange {
  const neutral = limits(kind).neutral;
  return { from: neutral, to: neutral, curve: "linear" };
}

function defaultPeriodic(kind: "vibrato" | "tremolo"): PeriodicNoteExpression {
  const source = kind === "vibrato" ? DEFAULT_VIBRATO : DEFAULT_TREMOLO;
  return { ...source, depth: neutralRange(kind) };
}

function pointsFor(range: NoteExpressionRange): ExpressionPoint[] {
  const source = range.points && range.points.length >= 2
    ? range.points
    : [{ position: 0, value: range.from }, { position: 1, value: range.to }];
  return [...source].sort((a, b) => a.position - b.position);
}

function formatValue(kind: ExpressionKind, value: number): string {
  if (kind === "tremolo" || kind === "velocity") return `${Math.round(value * 100)}%`;
  if (kind === "vibrato") return `${Math.round(value)} ct`;
  return formatSemitones(value);
}

export default function NoteExpressionSurface(props: NoteExpressionSurfaceProps): JSX.Element {
  const [kind, setKind] = createSignal<ExpressionKind>(props.initialKind ?? "bend");
  let svgRef: SVGSVGElement | undefined;
  let levelRef: HTMLDivElement | undefined;
  let stopDrag: (() => void) | undefined;

  createEffect(() => setKind(props.initialKind ?? "bend"));

  const selectedRange = createMemo(() => {
    const active = kind();
    if (active === "velocity") return neutralRange(active);
    const expression = expressionFor(props.note, active);
    return expression
      ? active === "bend" ? expression as NoteExpressionRange : (expression as PeriodicNoteExpression).depth
      : neutralRange(active);
  });
  const selectedPoints = createMemo(() => pointsFor(selectedRange()));
  const activeExpression = createMemo(() => expressionFor(props.note, kind()));
  const periodic = createMemo(() => kind() === "vibrato" || kind() === "tremolo"
    ? activeExpression() as PeriodicNoteExpression | undefined
    : undefined);
  const rate = createMemo<NoteExpressionRate>(() => periodic()?.rate ?? { kind: "beats", value: 0.5 });
  const cycles = createMemo(() => rate().kind === "beats"
    ? props.note.length_beats / Math.max(0.125, rate().value)
    : props.note.length_beats * 60 / Math.max(1, props.bpm) * rate().value);
  const amount = createMemo(() => kind() === "velocity" ? props.note.velocity
    : Math.max(0, ...selectedPoints().map((point) => Math.abs(point.value))));
  const amountScale = () => kind() === "velocity" || kind() === "tremolo" ? 100 : 1;
  let amountNotes: Note[] = [];
  let amountStart = 0;
  function beginAmount() {
    amountNotes = (props.notes.length ? props.notes : [props.note]).slice();
    amountStart = amount();
    props.onBeginEdit();
  }
  function changeAmount(display: number) {
    const value = display / amountScale();
    const active = kind();
    let index = 0;
    props.onTransform((note) => {
      const original = amountNotes[index++] ?? note;
      if (active === "velocity") return { ...note, velocity: value };
      const expression = expressionFor(original, active);
      const range = expression ? active === "bend" ? expression as NoteExpressionRange : (expression as PeriodicNoteExpression).depth : neutralRange(active);
      const points = pointsFor(range).map((point) => ({ ...point, value: amountStart > 0
        ? Math.max(limits(active).min, Math.min(limits(active).max, point.value * value / amountStart)) : value }));
      const next = withExpressionPoints(range, points);
      return active === "bend" ? withBend(note, next)
        : withPeriodicExpression(note, active, { ...(original.expression?.[active] ?? defaultPeriodic(active)), depth: next });
    });
  }

  function applyRange(points: ExpressionPoint[], curve = selectedRange().curve) {
    const active = kind();
    if (active === "velocity") return;
    props.onTransform((note) => {
      if (active === "bend") {
        const current = note.expression?.bend ?? neutralRange(active);
        return withBend(note, withExpressionPoints({ ...current, curve }, points));
      }
      const current = note.expression?.[active] ?? defaultPeriodic(active);
      return withPeriodicExpression(note, active, {
        ...current,
        depth: withExpressionPoints({ ...current.depth, curve }, points),
      });
    });
  }

  function applyVelocity(value: number) {
    // Whole percents, as the readout shows them.
    const clamped = Math.round(Math.max(0, Math.min(1, value)) * 100) / 100;
    props.onTransform((note) => ({ ...note, velocity: clamped }));
  }

  function coordinates(clientX: number, clientY: number) {
    const rect = svgRef?.getBoundingClientRect();
    if (!rect) return { position: 0, value: limits(kind()).neutral };
    const viewX = (clientX - rect.left) / Math.max(1, rect.width) * 400;
    const viewY = (clientY - rect.top) / Math.max(1, rect.height) * 84;
    const position = Math.max(0, Math.min(1, (viewX - 8) / 384));
    const bounds = limits(kind());
    const fraction = Math.max(0, Math.min(1, (viewY - 8) / 68));
    return { position, value: bounds.max - fraction * (bounds.max - bounds.min) };
  }

  function x(position: number) { return 8 + position * 384; }
  function y(value: number) {
    const bounds = limits(kind());
    return 8 + (bounds.max - value) / Math.max(0.0001, bounds.max - bounds.min) * 68;
  }

  function path(): string {
    return Array.from({ length: 101 }).map((_, index) => {
      const position = index / 100;
      return `${index === 0 ? "M" : "L"}${x(position)},${y(expressionValueAt(selectedRange(), position))}`;
    }).join(" ");
  }

  const tremoloVolume = createMemo(() => {
    if (kind() !== "tremolo") return "";
    const count = Math.min(800, Math.max(100, Math.ceil(cycles() * 24)));
    const points = Array.from({ length: count + 1 }).map((_, index) => {
      const t = index / count;
      const depth = Math.max(0, Math.min(1, expressionValueAt(selectedRange(), t)));
      const gain = 1 - depth * (0.5 - 0.5 * Math.sin(t * cycles() * Math.PI * 2));
      return { x: x(t), amplitude: gain * 30 };
    });
    return points.map((point, index) => `${index ? "L" : "M"}${point.x},${42 - point.amplitude}`).join(" ")
      + points.slice().reverse().map((point) => `L${point.x},${42 + point.amplitude}`).join(" ") + "Z";
  });

  function addPoint(event: MouseEvent) {
    if (event.target !== event.currentTarget || kind() === "velocity") return;
    event.preventDefault();
    event.stopPropagation();
    const point = coordinates(event.clientX, event.clientY);
    const next = selectedPoints().filter((candidate) => Math.abs(candidate.position - point.position) > 0.012);
    next.push(point);
    props.onBeginEdit();
    applyRange(next);
  }

  function beginPointDrag(event: PointerEvent, index: number) {
    if (event.button !== 0 || kind() === "velocity" || !svgRef) return;
    event.preventDefault();
    event.stopPropagation();
    const ownerWindow = svgRef.ownerDocument.defaultView;
    if (!ownerWindow) return;
    stopDrag?.();
    props.onBeginEdit();
    const pointerId = event.pointerId;
    const base = selectedPoints();
    const grabbedPoint = base[index];
    if (!grabbedPoint) return;
    const grabbed = coordinates(event.clientX, event.clientY);
    const grabPosition = grabbed.position - grabbedPoint.position;
    const grabValue = grabbed.value - grabbedPoint.value;
    try { svgRef.setPointerCapture?.(pointerId); } catch { /* window tracking remains active */ }
    const write = (clientX: number, clientY: number) => {
      const raw = coordinates(clientX, clientY);
      const bounds = limits(kind());
      const previous = base[index - 1];
      const following = base[index + 1];
      const position = index === 0
        ? 0
        : index === base.length - 1
          ? 1
          : Math.max((previous?.position ?? 0) + 0.005, Math.min((following?.position ?? 1) - 0.005, raw.position - grabPosition));
      const value = Math.max(bounds.min, Math.min(bounds.max, raw.value - grabValue));
      const next = base.map((point, pointIndex) => pointIndex === index ? { position, value } : point);
      applyRange(next);
    };
    const move = (next: PointerEvent) => {
      if (next.pointerId === pointerId) write(next.clientX, next.clientY);
    };
    const end = (next: PointerEvent) => {
      if (next.pointerId === pointerId) stopDrag?.();
    };
    // eslint-disable-next-line solid/reactivity -- it only removes the drag's listeners; it reads nothing reactive
    stopDrag = () => {
      ownerWindow.removeEventListener("pointermove", move, true);
      ownerWindow.removeEventListener("pointerup", end, true);
      ownerWindow.removeEventListener("pointercancel", end, true);
      ownerWindow.removeEventListener("blur", stopDrag!);
      try { if (svgRef?.hasPointerCapture?.(pointerId)) svgRef.releasePointerCapture?.(pointerId); } catch { /* detached SVG */ }
      stopDrag = undefined;
    };
    ownerWindow.addEventListener("pointermove", move, true);
    ownerWindow.addEventListener("pointerup", end, true);
    ownerWindow.addEventListener("pointercancel", end, true);
    ownerWindow.addEventListener("blur", stopDrag);
  }

  /** The level a press at `clientY` on the bar stands for: the bottom is 0%
   *  and the top 100%. */
  function levelAt(clientY: number): number {
    const rect = levelRef?.getBoundingClientRect();
    if (!rect) return props.note.velocity;
    return 1 - (clientY - rect.top) / Math.max(1, rect.height);
  }

  /** A press on the bar sets the level where it lands, and dragging up or
   *  down follows the pointer. */
  function beginVelocityDrag(event: PointerEvent) {
    if (event.button !== 0 || !levelRef) return;
    event.preventDefault();
    event.stopPropagation();
    const bar = levelRef;
    const ownerWindow = bar.ownerDocument.defaultView;
    if (!ownerWindow) return;
    stopDrag?.();
    props.onBeginEdit();
    const pointerId = event.pointerId;
    try { bar.setPointerCapture?.(pointerId); } catch { /* window tracking remains active */ }
    const move = (next: PointerEvent) => { if (next.pointerId === pointerId) applyVelocity(levelAt(next.clientY)); };
    const end = (next: PointerEvent) => { if (next.pointerId === pointerId) stopDrag?.(); };
    // eslint-disable-next-line solid/reactivity -- it only removes the drag's listeners; it reads nothing reactive
    stopDrag = () => {
      ownerWindow.removeEventListener("pointermove", move, true);
      ownerWindow.removeEventListener("pointerup", end, true);
      ownerWindow.removeEventListener("pointercancel", end, true);
      ownerWindow.removeEventListener("blur", stopDrag!);
      try { if (bar.hasPointerCapture?.(pointerId)) bar.releasePointerCapture?.(pointerId); } catch { /* detached bar */ }
      stopDrag = undefined;
    };
    ownerWindow.addEventListener("pointermove", move, true);
    ownerWindow.addEventListener("pointerup", end, true);
    ownerWindow.addEventListener("pointercancel", end, true);
    ownerWindow.addEventListener("blur", stopDrag);
    applyVelocity(levelAt(event.clientY));
  }

  function pointKey(event: KeyboardEvent, index: number) {
    const keys = ["ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown", "Delete", "Backspace"];
    if (!keys.includes(event.key)) return;
    event.preventDefault();
    event.stopPropagation();
    const points = selectedPoints();
    if (event.key === "Delete" || event.key === "Backspace") {
      props.onBeginEdit();
      applyRange(points.filter((_, pointIndex) => pointIndex !== index));
      return;
    }
    const bounds = limits(kind());
    const horizontal = event.key === "ArrowLeft" || event.key === "ArrowRight";
    const direction = event.key === "ArrowLeft" || event.key === "ArrowDown" ? -1 : 1;
    const positionStep = event.shiftKey ? 0.1 : 0.025;
    const valueStep = kind() === "tremolo" ? 0.01 : event.altKey ? 0.1 : 1;
    const previous = points[index - 1], following = points[index + 1];
    const next = points.map((candidate, pointIndex) => pointIndex !== index ? candidate : horizontal
      ? { ...candidate, position: !previous ? 0 : !following ? 1 : Math.max(previous.position + 0.005, Math.min(following.position - 0.005, candidate.position + direction * positionStep)) }
      : { ...candidate, value: Math.max(bounds.min, Math.min(bounds.max, candidate.value + direction * valueStep)) });
    props.onBeginEdit();
    applyRange(next);
  }

  function velocityKey(event: KeyboardEvent) {
    if (!["ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown"].includes(event.key)) return;
    event.preventDefault();
    event.stopPropagation();
    const direction = event.key === "ArrowLeft" || event.key === "ArrowDown" ? -1 : 1;
    props.onBeginEdit();
    applyVelocity(props.note.velocity + direction * (event.shiftKey ? 0.1 : 0.01));
  }

  function applyShape(values: number[]) {
    const bounds = limits(kind());
    const peak = activeExpression()
      ? Math.max(0, ...selectedPoints().map((point) => Math.abs(point.value)))
      : bounds.shaped;
    const points = values.map((value, index) => ({
      position: values.length < 2 ? 0 : index / (values.length - 1),
      value: value === 0 ? bounds.neutral : kind() === "bend" && value < 0 ? -peak : peak,
    }));
    props.onBeginEdit();
    const last = points[points.length - 1];
    if (kind() !== "velocity") applyRange(points);
    else if (last) applyVelocity(last.value);
  }

  function clear() {
    const active = kind();
    props.onBeginEdit();
    if (active === "velocity") {
      applyVelocity(0.8);
      return;
    }
    props.onTransform((note) => active === "bend"
      ? withBend(note, undefined)
      : withPeriodicExpression(note, active, undefined));
  }

  function setRate(next: NoteExpressionRate) {
    const active = kind();
    if (active !== "vibrato" && active !== "tremolo") return;
    props.onBeginEdit();
    props.onTransform((note) => {
      const current = note.expression?.[active] ?? defaultPeriodic(active);
      return withPeriodicExpression(note, active, { ...current, rate: next });
    });
  }

  function switchRateMode(mode: "beats" | "hz") {
    const current = rate();
    if (mode === current.kind) return;
    // A unit change should preserve the sound, just as metres to feet preserves length.
    setRate({ kind: mode, value: Math.max(1, props.bpm) / (60 * current.value) });
  }

  onCleanup(() => stopDrag?.());

  /** The amount as a number to drag, type or nudge with the arrow keys. */
  const amountScrub = () => (
    <ScrubValue value={amount() * amountScale()} min={0} max={limits(kind()).max * amountScale()} step={kind() === "bend" ? .1 : 1}
      label={kind() === "velocity" ? "Velocity amount" : kind() === "bend" ? "Pitch range" : `${kind() === "vibrato" ? "Vibrato" : "Tremolo"} depth`}
      format={(value) => formatValue(kind(), value / amountScale())} onBegin={beginAmount} onChange={changeAmount}
      onCancel={() => { let index = 0; props.onTransform((note) => amountNotes[index++] ?? note); }} />
  );

  return (
    <section
      class="h-[154px] min-w-[220px] w-full overflow-hidden text-(--color-text)"
      style={{ background: `color-mix(in srgb, ${props.color} 9%, var(--color-bg))`, "pointer-events": "auto" }}
      aria-label="Note expression"
      onPointerDown={(event) => event.stopPropagation()}
      onClick={(event) => event.stopPropagation()}
    >
      <div class="flex h-7 items-center gap-0.5 border-b border-(--color-border) px-1.5" role="tablist" aria-label="Note expression type">
        <For each={KINDS}>{(item) => (
          <button
            role="tab"
            aria-selected={kind() === item.kind}
            aria-label={item.label}
            title={item.label}
            class={`${iconButton} relative`}
            classList={{ "text-(--color-text)": kind() === item.kind }}
            style={kind() === item.kind ? { background: `color-mix(in srgb, ${props.color} 18%, transparent)`, color: props.color } : undefined}
            onClick={() => setKind(item.kind)}
          >
            <UiIcon name={item.icon} size={14} />
            <Show when={item.kind !== "velocity" && expressionFor(props.note, item.kind) !== undefined}>
              <span class="absolute bottom-0.5 right-0.5 h-1 w-1 rounded-full" style={{ "background-color": props.color }} aria-hidden="true" />
            </Show>
          </button>
        )}</For>
        <Show when={kind() !== "velocity"}>{amountScrub()}</Show>
        <Show when={props.notes.length > 1}><span class="ml-auto text-[10px] text-(--color-text-muted)" title="edit selected notes">{props.notes.length} notes</span></Show>
        <button class={`${iconButton} ${props.notes.length > 1 ? "" : "ml-auto"}`} aria-label="Zoom out of note" title="Zoom out" onClick={() => props.onClose()}><UiIcon name="close" size={13} /></button>
      </div>

      <Show when={kind() !== "velocity"} fallback={
        <div class="flex h-[68px] w-full items-center justify-center gap-4 px-3" aria-label="Velocity expression canvas">
          {/* A level, as the velocity lane draws a note: a bar that fills from
              the bottom. Press or drag up and down to set it. */}
          <div
            ref={(element) => { levelRef = element; }}
            class="relative h-14 w-10 shrink-0 cursor-ns-resize touch-none select-none overflow-hidden rounded-sm border border-(--color-border-strong) focus-visible:outline focus-visible:outline-1 focus-visible:outline-(--color-accent)"
            style={{ background: `color-mix(in srgb, ${props.color} 10%, var(--color-bg))` }}
            tabIndex={0} role="slider" aria-label="Velocity" aria-orientation="vertical"
            aria-valuemin="0" aria-valuemax="1" aria-valuenow={props.note.velocity} aria-valuetext={formatValue("velocity", props.note.velocity)}
            onPointerDown={beginVelocityDrag} onKeyDown={velocityKey}
          >
            <div data-velocity-level class="absolute inset-x-0 bottom-0"
              style={{ height: `${props.note.velocity * 100}%`, "background-color": props.color, "box-shadow": "inset 0 1px 0 rgba(255,255,255,0.15)" }} />
            <div class="pointer-events-none absolute inset-x-0 border-t border-dashed border-(--color-border-strong)" style={{ bottom: `${limits("velocity").neutral * 100}%` }} title="Default level" />
          </div>
          <div class="flex flex-col items-center gap-0.5">
            {amountScrub()}
            <span class="text-[10px] text-(--color-text-muted)">Drag the bar up or down</span>
          </div>
        </div>
      }>
        <svg
          ref={(element) => { svgRef = element; }}
          viewBox="0 0 400 84"
          preserveAspectRatio="none"
          class="block h-[68px] w-full touch-none select-none"
          aria-label={`${KINDS.find((item) => item.kind === kind())!.label} expression canvas`}
          onClick={addPoint}
          onDblClick={(event) => { event.preventDefault(); event.stopPropagation(); }}
        >
          <Show when={kind() === "tremolo"}><path data-tremolo-volume d={tremoloVolume()} fill={props.color} opacity="0.14" pointer-events="none" /></Show>
          <path d={`M8,${y(limits(kind()).neutral)} H392`} stroke="currentColor" opacity="0.09" stroke-dasharray="2 4" />
          <path d={path()} fill="none" stroke={props.color} stroke-width="2" opacity={activeExpression() ? 0.95 : 0.5} stroke-dasharray={activeExpression() ? undefined : "4 4"} />
          <For each={selectedPoints()}>{(point, index) => (
            <circle
              cx={x(point.position)} cy={y(point.value)} r="5"
              fill="var(--color-bg)" stroke={props.color} stroke-width="2"
              tabIndex={0} role="slider" aria-label={`${KINDS.find((item) => item.kind === kind())!.label} point ${index() + 1}`}
              aria-valuemin={limits(kind()).min} aria-valuemax={limits(kind()).max} aria-valuenow={point.value}
              onPointerDown={(event) => beginPointDrag(event, index())}
              onKeyDown={(event) => pointKey(event, index())}
            />
          )}</For>
        </svg>
      </Show>

      <div class="h-[58px] border-t border-(--color-border) px-1.5">
        <div class="flex h-[29px] items-center gap-1">
          <Show when={kind() !== "velocity"}>
            <div class="flex items-center rounded bg-(--color-bg)/40 p-0.5" role="group" aria-label="Curve">
              <For each={CURVES}>{(curve) => (
                <button class="toggle grid h-6 w-6 shrink-0 place-items-center rounded font-mono text-[10px]"
                  aria-pressed={selectedRange().curve === curve.value}
                  aria-label={`Curve ${curve.label}`} title={curve.label}
                  onClick={() => { props.onBeginEdit(); applyRange(selectedPoints(), curve.value); }}>{curve.glyph}</button>
              )}</For>
            </div>
            <span class="mx-0.5 h-4 w-px bg-(--color-border)" aria-hidden="true" />
            <For each={SHAPES}>{(shape) => (
              <button class={iconButton} aria-label={shape.label} title={shape.label} onClick={() => applyShape(shape.positions)}><UiIcon name={shape.icon} size={14} /></button>
            )}</For>
          </Show>
          <button class={`${iconButton} ml-auto`} aria-label={kind() === "velocity" ? "Reset velocity" : `Clear ${kind()}`} title={kind() === "velocity" ? "Reset velocity" : "Clear"} onClick={clear}><UiIcon name="trash" size={13} /></button>
        </div>
        <Show when={kind() === "vibrato" || kind() === "tremolo"}>
          <div class="flex h-[29px] items-center gap-1 border-t border-(--color-border)">
          <div class="flex rounded bg-(--color-bg)/40 p-0.5" role="group" aria-label="Rate mode">
            <button class="toggle h-5 rounded px-1.5 font-mono text-[10px]"
              aria-pressed={rate().kind === "beats"} aria-label="Sync rate" onClick={() => switchRateMode("beats")}><UiIcon name="sync" size={12} /></button>
            <button class="toggle h-5 rounded px-1.5 font-mono text-[10px]"
              aria-pressed={rate().kind === "hz"} aria-label="Free rate" onClick={() => switchRateMode("hz")}>Hz</button>
          </div>
          <Show when={rate().kind === "beats"} fallback={
            <DecimalInput class="h-6 w-11 appearance-none rounded bg-(--color-bg)/40 px-1 text-center font-mono text-[10px] text-(--color-text-dim) outline-none focus-visible:ring-1 focus-visible:ring-(--color-accent)" aria-label="Rate Hz" min="0.1" max="20" step="0.1" value={rate().value}
              onChange={(event) => setRate({ kind: "hz", value: Math.max(0.1, Math.min(20, Number(event.currentTarget.value) || 5)) })} />
          }>
            <div class="flex rounded bg-(--color-bg)/40 p-0.5" role="group" aria-label="Rate division">
              <For each={BEAT_RATES}>{(division) => (
                <button class="toggle h-5 rounded px-1 font-mono text-[10px]"
                  aria-pressed={rate().value === division} aria-label={`Rate ${beatRateLabel(division)}`} onClick={() => setRate({ kind: "beats", value: division })}>{beatRateLabel(division)}</button>
              )}</For>
            </div>
          </Show>
          <Show when={rate().kind === "beats" && !BEAT_RATES.some((value) => Math.abs(value - rate().value) < 1e-6)}>
            <span class="font-mono text-[10px] text-(--color-text-dim)" title="Cycle length">{formatBeats(Number(rate().value.toFixed(3)))}</span>
          </Show>
          <span class="font-mono text-[10px] text-(--color-text-muted)" title="cycles across this note">{Number(cycles().toFixed(1))}×</span>
          </div>
        </Show>
      </div>
    </section>
  );
}
