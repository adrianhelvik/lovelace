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
  { kind: "velocity", label: "Velocity", icon: "volume" },
];
const SHAPES: ReadonlyArray<{ label: string; icon: string; positions: number[] }> = [
  { label: "Rise", icon: "rise", positions: [0, 1] },
  { label: "Fall", icon: "fall", positions: [1, 0] },
  { label: "Swell", icon: "wave", positions: [0, 1, 0] },
];
const iconButton = "grid h-6 w-6 shrink-0 place-items-center rounded text-(--color-text-muted) transition-colors hover:bg-white/7 hover:text-(--color-text) focus-visible:outline focus-visible:outline-1 focus-visible:outline-(--color-accent)";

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
  return `${value > 0 ? "+" : ""}${Number(value.toFixed(1))} st`;
}

export default function NoteExpressionSurface(props: NoteExpressionSurfaceProps): JSX.Element {
  const [kind, setKind] = createSignal<ExpressionKind>(props.initialKind ?? "bend");
  let svgRef: SVGSVGElement | undefined;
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
  const currentValue = createMemo(() => kind() === "velocity"
    ? props.note.velocity
    : expressionValueAt(selectedRange(), 0.5));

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
    const clamped = Math.max(0, Math.min(1, value));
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
    if (kind() === "velocity") {
      const at = x(props.note.velocity);
      return `M8,42 H${at}`;
    }
    return Array.from({ length: 101 }, (_, index) => {
      const position = index / 100;
      return `${index === 0 ? "M" : "L"}${x(position)},${y(expressionValueAt(selectedRange(), position))}`;
    }).join(" ");
  }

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
    const grabbed = coordinates(event.clientX, event.clientY);
    const grabPosition = grabbed.position - base[index]!.position;
    const grabValue = grabbed.value - base[index]!.value;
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

  function beginVelocityDrag(event: PointerEvent) {
    if (event.button !== 0 || !svgRef) return;
    event.preventDefault();
    event.stopPropagation();
    const ownerWindow = svgRef.ownerDocument.defaultView;
    if (!ownerWindow) return;
    stopDrag?.();
    props.onBeginEdit();
    const pointerId = event.pointerId;
    try { svgRef.setPointerCapture?.(pointerId); } catch { /* window tracking remains active */ }
    const grabOffset = coordinates(event.clientX, event.clientY).position - props.note.velocity;
    const write = (clientX: number) => applyVelocity(coordinates(clientX, event.clientY).position - grabOffset);
    const move = (next: PointerEvent) => { if (next.pointerId === pointerId) write(next.clientX); };
    const end = (next: PointerEvent) => { if (next.pointerId === pointerId) stopDrag?.(); };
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
    write(event.clientX);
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
    const next = points.map((candidate, pointIndex) => pointIndex !== index ? candidate : horizontal
      ? { ...candidate, position: index === 0 ? 0 : index === points.length - 1 ? 1 : Math.max(points[index - 1]!.position + 0.005, Math.min(points[index + 1]!.position - 0.005, candidate.position + direction * positionStep)) }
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
      ? Math.max(bounds.shaped, ...selectedPoints().map((point) => Math.abs(point.value)))
      : bounds.shaped;
    const positions = values.length === 2 ? [0, 1] : [0, 0.5, 1];
    const points = values.map((value, index) => ({
      position: positions[index]!,
      value: value === 0 ? bounds.neutral : kind() === "bend" && value < 0 ? -peak : peak,
    }));
    props.onBeginEdit();
    if (kind() === "velocity") applyVelocity(points[points.length - 1]!.value);
    else applyRange(points);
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

  onCleanup(() => stopDrag?.());

  return (
    <section
      class="h-[154px] min-w-[220px] w-full overflow-hidden text-(--color-text)"
      style={{ background: `color-mix(in srgb, ${props.color} 9%, var(--color-bg))`, "pointer-events": "auto" }}
      aria-label="Note expression"
      onPointerDown={(event) => event.stopPropagation()}
      onClick={(event) => event.stopPropagation()}
    >
      <div class="flex h-7 items-center gap-0.5 border-b border-white/8 px-1.5" role="tablist" aria-label="Note expression type">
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
        <span class="ml-1 font-mono text-[9px] text-(--color-text-dim)" aria-live="polite">{formatValue(kind(), currentValue())}</span>
        <Show when={props.notes.length > 1}><span class="ml-auto text-[8px] text-(--color-text-muted)" title="edit selected notes">{props.notes.length} notes</span></Show>
        <button class={`${iconButton} ${props.notes.length > 1 ? "" : "ml-auto"}`} aria-label="Zoom out of note" title="Zoom out" onClick={props.onClose}><UiIcon name="close" size={13} /></button>
      </div>

      <svg
        ref={(element) => { svgRef = element; }}
        viewBox="0 0 400 84"
        preserveAspectRatio="none"
        class="block h-[84px] w-full touch-none select-none"
        aria-label={`${KINDS.find((item) => item.kind === kind())!.label} expression canvas`}
        onClick={addPoint}
        onDblClick={(event) => { event.preventDefault(); event.stopPropagation(); }}
      >
        <path d={`M8,${y(limits(kind()).neutral)} H392`} stroke="currentColor" opacity="0.09" stroke-dasharray="2 4" />
        <path d={path()} fill="none" stroke={props.color} stroke-width="2" opacity={kind() !== "velocity" && !activeExpression() ? 0.5 : 0.95} stroke-dasharray={kind() !== "velocity" && !activeExpression() ? "4 4" : undefined} />
        <Show when={kind() === "velocity"} fallback={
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
        }>
          <circle cx={x(props.note.velocity)} cy="42" r="7" fill="var(--color-bg)" stroke={props.color} stroke-width="2"
            tabIndex={0} role="slider" aria-label="Velocity" aria-valuemin="0" aria-valuemax="1" aria-valuenow={props.note.velocity}
            onPointerDown={beginVelocityDrag} onKeyDown={velocityKey} />
        </Show>
      </svg>

      <div class="flex h-[42px] items-center gap-1 border-t border-white/8 px-1.5">
        <Show when={kind() !== "velocity"}>
          <For each={SHAPES}>{(shape) => (
            <button class={iconButton} aria-label={shape.label} title={shape.label} onClick={() => applyShape(shape.positions)}><UiIcon name={shape.icon} size={14} /></button>
          )}</For>
        </Show>
        <Show when={kind() === "vibrato" || kind() === "tremolo"}>
          <select class="ml-1 h-6 rounded border border-white/10 bg-(--color-bg) px-1 font-mono text-[9px] text-(--color-text-dim) outline-none" aria-label="Rate mode" value={rate().kind}
            onChange={(event) => setRate(event.currentTarget.value === "hz" ? { kind: "hz", value: 5 } : { kind: "beats", value: 0.5 })}>
            <option value="beats">Sync</option><option value="hz">Hz</option>
          </select>
          <Show when={rate().kind === "beats"} fallback={
            <input class="h-6 w-12 rounded border border-white/10 bg-(--color-bg) px-1 font-mono text-[9px] text-(--color-text-dim) outline-none" aria-label="Rate Hz" type="number" min="0.1" max="20" step="0.1" value={rate().value}
              onChange={(event) => setRate({ kind: "hz", value: Math.max(0.1, Math.min(20, Number(event.currentTarget.value) || 5)) })} />
          }>
            <select class="h-6 rounded border border-white/10 bg-(--color-bg) px-1 font-mono text-[9px] text-(--color-text-dim) outline-none" aria-label="Rate division" value={rate().value}
              onChange={(event) => setRate({ kind: "beats", value: Number(event.currentTarget.value) })}>
              <option value="4">1/1</option><option value="2">1/2</option><option value="1">1/4</option><option value="0.5">1/8</option><option value="0.25">1/16</option>
            </select>
          </Show>
          <span class="font-mono text-[8px] text-(--color-text-muted)" title="cycles across this note">{Number(cycles().toFixed(1))}×</span>
        </Show>
        <Show when={kind() !== "velocity"}>
          <select class="h-6 rounded border border-white/10 bg-(--color-bg) px-1 font-mono text-[9px] text-(--color-text-dim) outline-none" aria-label="Curve" value={selectedRange().curve}
            onChange={(event) => { props.onBeginEdit(); applyRange(selectedPoints(), event.currentTarget.value as NoteExpressionCurve); }}>
            <option value="linear">Lin</option><option value="ease_in">In</option><option value="ease_out">Out</option><option value="ease_in_out">S</option>
          </select>
        </Show>
        <button class={`${iconButton} ml-auto`} aria-label={kind() === "velocity" ? "Reset velocity" : `Clear ${kind()}`} title={kind() === "velocity" ? "Reset velocity" : "Clear"} onClick={clear}><UiIcon name="trash" size={13} /></button>
      </div>
    </section>
  );
}
