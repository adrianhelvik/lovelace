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
const iconButton = "grid h-6 w-6 shrink-0 place-items-center rounded text-(--color-text-muted) transition-colors hover:bg-white/7 hover:text-(--color-text) focus-visible:outline focus-visible:outline-1 focus-visible:outline-(--color-accent)";
const optionButton = `${iconButton} font-mono text-[9px]`;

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

  const tremoloVolume = createMemo(() => {
    if (kind() !== "tremolo") return "";
    const count = Math.min(800, Math.max(100, Math.ceil(cycles() * 24)));
    const points = Array.from({ length: count + 1 }, (_, index) => {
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
      ? Math.max(0, ...selectedPoints().map((point) => Math.abs(point.value)))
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

  function switchRateMode(mode: "beats" | "hz") {
    const current = rate();
    if (mode === current.kind) return;
    // A unit change should preserve the sound, just as metres to feet preserves length.
    setRate({ kind: mode, value: Math.max(1, props.bpm) / (60 * current.value) });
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
        <ScrubValue value={amount() * amountScale()} min={0} max={limits(kind()).max * amountScale()} step={kind() === "bend" ? .1 : 1}
          label={kind() === "velocity" ? "Velocity amount" : kind() === "bend" ? "Pitch range" : `${kind() === "vibrato" ? "Vibrato" : "Tremolo"} depth`}
          format={(value) => formatValue(kind(), value / amountScale())} onBegin={beginAmount} onChange={changeAmount}
          onCancel={() => { let index = 0; props.onTransform((note) => amountNotes[index++] ?? note); }} />
        <Show when={props.notes.length > 1}><span class="ml-auto text-[8px] text-(--color-text-muted)" title="edit selected notes">{props.notes.length} notes</span></Show>
        <button class={`${iconButton} ${props.notes.length > 1 ? "" : "ml-auto"}`} aria-label="Zoom out of note" title="Zoom out" onClick={props.onClose}><UiIcon name="close" size={13} /></button>
      </div>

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

      <div class="h-[58px] border-t border-white/8 px-1.5">
        <div class="flex h-[29px] items-center gap-1">
          <Show when={kind() !== "velocity"}>
            <div class="flex items-center rounded bg-black/10 p-0.5" role="group" aria-label="Curve">
              <For each={CURVES}>{(curve) => (
                <button class={optionButton} classList={{ "bg-white/8 text-(--color-text)": selectedRange().curve === curve.value }}
                  style={selectedRange().curve === curve.value ? { color: props.color } : undefined}
                  aria-label={`Curve ${curve.label}`} title={curve.label}
                  onClick={() => { props.onBeginEdit(); applyRange(selectedPoints(), curve.value); }}>{curve.glyph}</button>
              )}</For>
            </div>
            <span class="mx-0.5 h-4 w-px bg-white/8" aria-hidden="true" />
            <For each={SHAPES}>{(shape) => (
              <button class={iconButton} aria-label={shape.label} title={shape.label} onClick={() => applyShape(shape.positions)}><UiIcon name={shape.icon} size={14} /></button>
            )}</For>
          </Show>
          <button class={`${iconButton} ml-auto`} aria-label={kind() === "velocity" ? "Reset velocity" : `Clear ${kind()}`} title={kind() === "velocity" ? "Reset velocity" : "Clear"} onClick={clear}><UiIcon name="trash" size={13} /></button>
        </div>
        <Show when={kind() === "vibrato" || kind() === "tremolo"}>
          <div class="flex h-[29px] items-center gap-1 border-t border-white/5">
          <div class="flex rounded bg-black/10 p-0.5" role="group" aria-label="Rate mode">
            <button class="h-5 rounded px-1.5 font-mono text-[8px] text-(--color-text-muted)" classList={{ "bg-white/8 text-(--color-text)": rate().kind === "beats" }}
              aria-pressed={rate().kind === "beats"} aria-label="Sync rate" onClick={() => switchRateMode("beats")}><UiIcon name="loop" size={10} /></button>
            <button class="h-5 rounded px-1.5 font-mono text-[8px] text-(--color-text-muted)" classList={{ "bg-white/8 text-(--color-text)": rate().kind === "hz" }}
              aria-pressed={rate().kind === "hz"} aria-label="Free rate" onClick={() => switchRateMode("hz")}>Hz</button>
          </div>
          <Show when={rate().kind === "beats"} fallback={
            <input class="h-6 w-11 appearance-none rounded bg-black/10 px-1 text-center font-mono text-[9px] text-(--color-text-dim) outline-none focus-visible:ring-1 focus-visible:ring-(--color-accent)" aria-label="Rate Hz" type="number" min="0.1" max="20" step="0.1" value={rate().value}
              onChange={(event) => setRate({ kind: "hz", value: Math.max(0.1, Math.min(20, Number(event.currentTarget.value) || 5)) })} />
          }>
            <div class="flex rounded bg-black/10 p-0.5" role="group" aria-label="Rate division">
              <For each={BEAT_RATES}>{(division) => (
                <button class="h-5 rounded px-1 font-mono text-[8px] text-(--color-text-muted)" classList={{ "bg-white/8 text-(--color-text)": rate().value === division }}
                  aria-pressed={rate().value === division} aria-label={`Rate ${beatRateLabel(division)}`} onClick={() => setRate({ kind: "beats", value: division })}>{beatRateLabel(division)}</button>
              )}</For>
            </div>
          </Show>
          <Show when={rate().kind === "beats" && !BEAT_RATES.some((value) => Math.abs(value - rate().value) < 1e-6)}>
            <span class="font-mono text-[8px] text-(--color-text-dim)" title="Cycle length in beats">{Number(rate().value.toFixed(3))}b</span>
          </Show>
          <span class="font-mono text-[8px] text-(--color-text-muted)" title="cycles across this note">{Number(cycles().toFixed(1))}×</span>
          </div>
        </Show>
      </div>
    </section>
  );
}
