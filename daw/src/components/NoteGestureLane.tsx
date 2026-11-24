import { For, Show, createMemo, onCleanup, type JSX } from "solid-js";

import type { Note } from "../types";
import {
  curveAt,
  readNoteExpressions,
  withBend,
  withPeriodicExpression,
} from "../noteExpression";
import type { NoteGestureKind } from "./NoteExpressionInspector";

interface Props {
  note: Note;
  kind: NoteGestureKind;
  pixelsPerBeat: number;
  height: number;
  color: string;
  onChange: (note: Note) => void;
  onClose: () => void;
}

const TOP = 25;
const BOTTOM = 8;
const SAMPLES = 64;

function clamp(value: number, lo: number, hi: number): number {
  return Math.max(lo, Math.min(hi, value));
}

function labelFor(kind: NoteGestureKind): string {
  if (kind === "bend") return "PITCH BEND · SEMITONES";
  if (kind === "vibrato") return "VIBRATO · CENTS";
  return "TREMOLO · DEPTH";
}

export default function NoteGestureLane(props: Props): JSX.Element {
  let rootRef: HTMLDivElement | undefined;
  let stopDrag: (() => void) | undefined;
  const expressions = createMemo(() => readNoteExpressions(props.note));
  const left = () => props.note.start_beats * props.pixelsPerBeat;
  const width = () => Math.max(12, props.note.length_beats * props.pixelsPerBeat);
  const chartHeight = () => Math.max(24, props.height - TOP - BOTTOM);

  const depthRange = () => {
    if (props.kind === "bend") return expressions().bend;
    return expressions()[props.kind]?.depth;
  };

  const valueMax = () => props.kind === "bend" ? 24 : props.kind === "vibrato" ? 200 : 1;
  const valueMin = () => props.kind === "bend" ? -24 : 0;
  const yFor = (value: number) => {
    const unit = (value - valueMin()) / (valueMax() - valueMin());
    return TOP + (1 - clamp(unit, 0, 1)) * chartHeight();
  };

  const envelopePath = createMemo(() => {
    const range = depthRange();
    if (!range) return "";
    return Array.from({ length: SAMPLES + 1 }).map((_, i) => {
      const t = i / SAMPLES;
      const value = range.from + (range.to - range.from) * curveAt(range.curve, t);
      return `${i === 0 ? "M" : "L"} ${left() + t * width()} ${yFor(value)}`;
    }).join(" ");
  });

  const modulationPath = createMemo(() => {
    if (props.kind === "bend") return "";
    const expression = expressions()[props.kind];
    if (!expression) return "";
    const cycles = expression.rate.kind === "beats"
      ? clamp(props.note.length_beats / Math.max(1 / 64, expression.rate.value), 1, 24)
      : clamp(expression.rate.value * Math.max(0.25, props.note.length_beats / 2), 1, 24);
    const middle = TOP + chartHeight() / 2;
    return Array.from({ length: SAMPLES + 1 }).map((_, i) => {
      const t = i / SAMPLES;
      const depth = expression.depth.from
        + (expression.depth.to - expression.depth.from) * curveAt(expression.depth.curve, t);
      const amplitude = (depth / valueMax()) * chartHeight() * 0.47;
      const y = middle - Math.sin(t * cycles * Math.PI * 2) * amplitude;
      return `${i === 0 ? "M" : "L"} ${left() + t * width()} ${y}`;
    }).join(" ");
  });

  const writeEdge = (edge: "from" | "to", clientY: number) => {
    const rect = rootRef?.getBoundingClientRect();
    const range = depthRange();
    if (!rect || !range) return;
    const unit = 1 - (clientY - rect.top - TOP) / chartHeight();
    const raw = valueMin() + clamp(unit, 0, 1) * (valueMax() - valueMin());
    const value = props.kind === "tremolo"
      ? Math.round(raw * 100) / 100
      : Math.round(raw);
    if (props.kind === "bend") {
      props.onChange(withBend(props.note, { ...range, [edge]: value }));
      return;
    }
    const current = expressions()[props.kind];
    if (current) {
      props.onChange(withPeriodicExpression(props.note, props.kind, {
        ...current,
        depth: { ...current.depth, [edge]: value },
      }));
    }
  };

  const beginDrag = (event: PointerEvent, edge: "from" | "to") => {
    const root = rootRef;
    const ownerWindow = root?.ownerDocument.defaultView;
    if (!root || !ownerWindow) return;
    event.preventDefault();
    event.stopPropagation();
    stopDrag?.();
    const pointerId = event.pointerId;
    try { root.setPointerCapture?.(pointerId); } catch { /* lane unmounted */ }
    const move = (next: PointerEvent) => {
      if (next.pointerId === pointerId) writeEdge(edge, next.clientY);
    };
    const end = (next: PointerEvent) => {
      if (next.pointerId === pointerId) stopDrag?.();
    };
    const cleanup = () => {
      ownerWindow.removeEventListener("pointermove", move);
      ownerWindow.removeEventListener("pointerup", end);
      ownerWindow.removeEventListener("pointercancel", end);
      ownerWindow.removeEventListener("blur", cleanup);
      try {
        if (root.hasPointerCapture?.(pointerId)) root.releasePointerCapture?.(pointerId);
      } catch { /* root removed during reactive update */ }
      if (stopDrag === cleanup) stopDrag = undefined;
    };
    stopDrag = cleanup;
    ownerWindow.addEventListener("pointermove", move);
    ownerWindow.addEventListener("pointerup", end);
    ownerWindow.addEventListener("pointercancel", end);
    ownerWindow.addEventListener("blur", cleanup);
    writeEdge(edge, event.clientY);
  };

  onCleanup(() => stopDrag?.());

  return (
    <div ref={rootRef} class="absolute inset-0 overflow-hidden" onPointerDown={(e) => e.stopPropagation()}>
      <div class="absolute left-2 top-1 z-20 flex items-center gap-2 font-mono text-[10px] tracking-wider text-(--color-text-muted)">
        <span>{labelFor(props.kind)}</span>
        <span class="normal-case tracking-normal">drag the end points</span>
        <button
          class="rounded px-1 text-(--color-text-dim) hover:bg-(--color-hover) hover:text-(--color-text)"
          title="return to velocity lane"
          onClick={() => props.onClose()}
        >
          ×
        </button>
      </div>
      <Show when={depthRange()}>
        {(range) => (
          <svg class="absolute inset-0 h-full w-full overflow-visible pointer-events-none" aria-hidden="true">
            <defs>
              <linearGradient id="note-gesture-fill" x1="0" y1="0" x2="0" y2="1">
                <stop offset="0" stop-color={props.color} stop-opacity="0.24" />
                <stop offset="1" stop-color={props.color} stop-opacity="0.02" />
              </linearGradient>
            </defs>
            <rect
              x={left()}
              y={TOP}
              width={width()}
              height={chartHeight()}
              rx="5"
              fill="url(#note-gesture-fill)"
              stroke={props.color}
              stroke-opacity="0.18"
            />
            <Show when={props.kind !== "bend"}>
              <line
                x1={left()} x2={left() + width()}
                y1={TOP + chartHeight() / 2} y2={TOP + chartHeight() / 2}
                stroke="var(--color-border-strong)" stroke-dasharray="2 3"
              />
            </Show>
            <path d={envelopePath()} fill="none" stroke={props.color} stroke-width="1.5" stroke-opacity="0.7" />
            <Show when={modulationPath()}>
              <path d={modulationPath()} fill="none" stroke="var(--color-text)" stroke-width="1.25" />
            </Show>
            <For each={(["from", "to"] as const)}>{(edge) => {
              const x = () => left() + (edge === "from" ? 0 : width());
              const y = () => yFor(range()[edge]);
              return (
                <g
                  class="pointer-events-auto cursor-ns-resize"
                  onPointerDown={(event) => beginDrag(event, edge)}
                >
                  <circle cx={x()} cy={y()} r="7" fill="transparent" />
                  <circle cx={x()} cy={y()} r="3.5" fill={props.color} stroke="white" stroke-width="1" />
                </g>
              );
            }}</For>
          </svg>
        )}
      </Show>
    </div>
  );
}
