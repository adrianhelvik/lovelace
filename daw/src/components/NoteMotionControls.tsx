import { For, Show, createSignal, onCleanup, type JSX } from "solid-js";
import type { Note, NoteExpressionCurve, NoteExpressionRange, PeriodicNoteExpression } from "../types";
import { curveAt, DEFAULT_BEND, DEFAULT_TREMOLO, DEFAULT_VIBRATO, withBend, withPeriodicExpression } from "../noteExpression";
import DecimalInput from "./DecimalInput";

type MotionKind = "bend" | "vibrato" | "tremolo";

interface Props {
  notes: Note[];
  bpm?: number;
  onTransform: (edit: (note: Note) => Note) => void;
  onBeginEdit?: () => void;
}

const kinds: Array<{ id: MotionKind; label: string }> = [
  { id: "bend", label: "Pitch" },
  { id: "vibrato", label: "Vibrato" },
  { id: "tremolo", label: "Tremolo" },
];
const control = "rounded-md border border-(--color-border) bg-(--color-bg) px-2 py-1.5 text-[11px] text-(--color-text) outline-none focus:border-(--color-accent)";
const tab = "rounded px-2.5 py-1 text-[11px] font-medium focus-visible:outline focus-visible:outline-(--color-accent)";

function defaultFor(kind: MotionKind): NoteExpressionRange | PeriodicNoteExpression {
  return kind === "bend" ? DEFAULT_BEND : kind === "vibrato" ? DEFAULT_VIBRATO : DEFAULT_TREMOLO;
}

function expressionFor(note: Note, kind: MotionKind) {
  return kind === "bend" ? note.expression?.bend : note.expression?.[kind];
}

export default function NoteMotionControls(props: Props): JSX.Element {
  const [kind, setKind] = createSignal<MotionKind>("bend");
  let shapeRef: SVGSVGElement | undefined;
  let stopDrag: (() => void) | undefined;
  const present = () => props.notes.filter((note) => expressionFor(note, kind()) !== undefined).length;
  const mixed = () => {
    const first = props.notes[0];
    return props.notes.some((note) => JSON.stringify(expressionFor(note, kind())) !== JSON.stringify(expressionFor(first!, kind())));
  };
  const representative = () => props.notes.find((note) => expressionFor(note, kind()) !== undefined) ?? props.notes[0];
  const value = (): NoteExpressionRange | PeriodicNoteExpression =>
    representative() && expressionFor(representative()!, kind()) !== undefined
      ? expressionFor(representative()!, kind())!
      : defaultFor(kind());
  const range = (): NoteExpressionRange => kind() === "bend"
    ? value() as NoteExpressionRange
    : (value() as PeriodicNoteExpression).depth;
  const isPeriodic = () => kind() !== "bend";
  const depthMax = () => kind() === "vibrato" ? 200 : kind() === "tremolo" ? 1 : 24;
  const unit = () => kind() === "vibrato" ? "ct" : kind() === "tremolo" ? "%" : "st";
  const display = (v: number) => kind() === "tremolo" ? `${Math.round(v * 100)}%` : `${v}${unit()}`;

  function transform(change: (current: NoteExpressionRange | PeriodicNoteExpression) => NoteExpressionRange | PeriodicNoteExpression, begin = true) {
    if (begin) props.onBeginEdit?.();
    const active = kind();
    props.onTransform((note) => {
      const existing = expressionFor(note, active) ?? defaultFor(active);
      const next = change(existing);
      return active === "bend"
        ? withBend(note, next as NoteExpressionRange)
        : withPeriodicExpression(note, active, next as PeriodicNoteExpression);
    });
  }

  function setEdge(edge: "from" | "to", next: number) {
    const active = kind();
    const clamped = Math.max(active === "bend" ? -depthMax() : 0, Math.min(depthMax(), next));
    transform((current) => active === "bend"
      ? { ...(current as NoteExpressionRange), [edge]: clamped }
      : { ...(current as PeriodicNoteExpression), depth: { ...(current as PeriodicNoteExpression).depth, [edge]: clamped } }, false);
  }

  function toggle() {
    const active = kind();
    props.onBeginEdit?.();
    if (present() === props.notes.length) {
      props.onTransform((note) => active === "bend" ? withBend(note, undefined) : withPeriodicExpression(note, active, undefined));
      return;
    }
    props.onTransform((note) => expressionFor(note, active) !== undefined ? note : active === "bend"
      ? withBend(note, DEFAULT_BEND)
      : withPeriodicExpression(note, active, defaultFor(active) as PeriodicNoteExpression));
  }

  function path() {
    const current = range();
    const rate = isPeriodic() ? (value() as PeriodicNoteExpression).rate : null;
    const beats = representative()?.length_beats ?? 1;
    const cycles = rate ? Math.max(0.5, Math.min(12, rate.kind === "beats" ? beats / Math.max(0.125, rate.value) : beats * 60 / Math.max(1, props.bpm ?? 120) * rate.value)) : 1;
    return Array.from({ length: 101 }).map((_, index) => {
      const t = index / 100;
      const raw = current.from + (current.to - current.from) * curveAt(current.curve, t);
      const normalized = kind() === "bend" ? raw / 12 : raw / Math.max(0.0001, depthMax());
      const y = isPeriodic() ? 48 - Math.sin(t * cycles * Math.PI * 2) * normalized * 34 : 48 - normalized * 34;
      return `${index ? "L" : "M"}${8 + t * 404},${y}`;
    }).join(" ");
  }

  function shapeY(clientY: number) {
    const rect = shapeRef?.getBoundingClientRect();
    if (!rect) return 48;
    return (clientY - rect.top) / Math.max(1, rect.height) * 96;
  }

  function beginDrag(event: PointerEvent, edge: "from" | "to") {
    const svg = shapeRef;
    const ownerWindow = svg?.ownerDocument.defaultView;
    if (!svg || !ownerWindow || event.button !== 0) return;
    event.preventDefault();
    event.stopPropagation();
    stopDrag?.();
    props.onBeginEdit?.();

    const pointerId = event.pointerId;
    // Preserve the point where the pointer grabbed the 12px handle. This avoids
    // a value jump when a drag begins near a handle's edge.
    const handleY = 48 - range()[edge] / Math.max(0.0001, depthMax()) * 34;
    const grabOffset = shapeY(event.clientY) - handleY;
    try { svg.setPointerCapture?.(pointerId); } catch { /* detached SVG */ }

    const write = (clientY: number) => {
      const svgY = shapeY(clientY) - grabOffset;
      // Exact inverse of the handle layout: y = 48 - value/max * 34.
      setEdge(edge, (48 - svgY) / 34 * depthMax());
    };
    const move = (next: PointerEvent) => {
      if (next.pointerId !== pointerId) return;
      write(next.clientY);
    };
    const end = (next: PointerEvent) => {
      if (next.pointerId === pointerId) stopDrag?.();
    };
    // eslint-disable-next-line solid/reactivity -- it only removes the drag's listeners; it reads nothing reactive
    stopDrag = () => {
      ownerWindow.removeEventListener("pointermove", move);
      ownerWindow.removeEventListener("pointerup", end);
      ownerWindow.removeEventListener("pointercancel", end);
      ownerWindow.removeEventListener("blur", stopDrag!);
      try {
        if (svg.hasPointerCapture?.(pointerId)) svg.releasePointerCapture?.(pointerId);
      } catch { /* SVG may have been removed by a reactive update */ }
      stopDrag = undefined;
    };
    ownerWindow.addEventListener("pointermove", move);
    ownerWindow.addEventListener("pointerup", end);
    ownerWindow.addEventListener("pointercancel", end);
    ownerWindow.addEventListener("blur", stopDrag);
  }

  onCleanup(() => stopDrag?.());

  function handleKey(event: KeyboardEvent, edge: "from" | "to") {
    if (!(["ArrowUp", "ArrowRight", "ArrowDown", "ArrowLeft"] as string[]).includes(event.key)) return;
    event.preventDefault();
    props.onBeginEdit?.();
    const direction = event.key === "ArrowUp" || event.key === "ArrowRight" ? 1 : -1;
    const step = kind() === "tremolo" ? 0.01 : event.altKey ? 0.1 : 1;
    setEdge(edge, range()[edge] + direction * step);
  }

  return (
    <div class="space-y-3 text-(--color-text)">
      <div class="flex items-center gap-1 rounded-lg bg-(--color-bg) p-1" role="tablist" aria-label="Note motion">
        <For each={kinds}>{(item) => <button role="tab" aria-selected={kind() === item.id} class={tab}
          classList={{ "bg-(--color-panel-hi) text-(--color-text) shadow-sm": kind() === item.id, "text-(--color-text-muted) hover:text-(--color-text)": kind() !== item.id }}
          onClick={() => setKind(item.id)}>{item.label}</button>}</For>
        <Show when={mixed()}><span class="ml-auto text-[10px] text-(--color-text-muted)">mixed</span></Show>
      </div>
      <div class="relative overflow-hidden rounded-lg border border-(--color-border) bg-(--color-bg)">
        <svg ref={(element) => { shapeRef = element; }} viewBox="0 0 420 96" preserveAspectRatio="none" class="h-24 w-full touch-none" role="img" aria-label={`${kinds.find((item) => item.id === kind())!.label} motion shape`}>
          <path d="M0,48 H420" stroke="currentColor" opacity="0.12" />
          <path d={path()} fill="none" stroke="var(--color-accent-bright)" stroke-width="2" stroke-dasharray={present() === 0 ? "5 4" : undefined} opacity={present() === 0 ? 0.45 : 1} />
          <circle cx="8" cy={48 - range().from / Math.max(0.0001, depthMax()) * 34} r="6" fill="var(--color-accent-bright)" tabIndex={0} role="slider" aria-label="Motion start" aria-valuemin={kind() === "bend" ? -24 : 0} aria-valuemax={depthMax()} aria-valuenow={range().from}
            onKeyDown={(event) => handleKey(event, "from")} onPointerDown={(event) => beginDrag(event, "from")} />
          <circle cx="412" cy={48 - range().to / Math.max(0.0001, depthMax()) * 34} r="6" fill="var(--color-accent-bright)" tabIndex={0} role="slider" aria-label="Motion end" aria-valuemin={kind() === "bend" ? -24 : 0} aria-valuemax={depthMax()} aria-valuenow={range().to}
            onKeyDown={(event) => handleKey(event, "to")} onPointerDown={(event) => beginDrag(event, "to")} />
        </svg>
      </div>
      <div class="grid grid-cols-[1fr_1fr_auto] gap-2">
        <For each={(["from", "to"] as const)}>{(edge) => <label class="min-w-0 text-[10px] text-(--color-text-muted)">{edge === "from" ? "Start" : "End"}
          <input aria-label={`Motion ${edge}`} class="mt-1 w-full accent-(--color-accent)" type="range" min={kind() === "bend" ? -24 : 0} max={depthMax()} step={kind() === "tremolo" ? 0.01 : 1} value={range()[edge]}
            onPointerDown={() => props.onBeginEdit?.()} onKeyDown={() => props.onBeginEdit?.()} onInput={(event) => setEdge(edge, Number(event.currentTarget.value))} />
          <output class="font-mono text-(--color-text)">{display(range()[edge])}</output>
        </label>}</For>
        <button class={`${control} self-end`} disabled={props.notes.length === 0} onClick={toggle}>{present() === props.notes.length ? "Remove" : "Enable"}</button>
      </div>
      <Show when={isPeriodic()}>
        <div class="flex items-center gap-2">
          <select aria-label="Motion rate mode" class={control} value={(value() as PeriodicNoteExpression).rate.kind}
            onChange={(event) => transform((current) => ({ ...(current as PeriodicNoteExpression), rate: event.currentTarget.value === "hz" ? { kind: "hz", value: 5 } : { kind: "beats", value: 0.5 } }))}>
            <option value="beats">Sync</option><option value="hz">Hz</option>
          </select>
          <Show when={(value() as PeriodicNoteExpression).rate.kind === "beats"} fallback={
            <DecimalInput aria-label="Motion rate Hz" class={`${control} w-20`} min="0.1" max="20" step="0.1" value={(value() as PeriodicNoteExpression).rate.value}
              onChange={(event) => transform((current) => ({ ...(current as PeriodicNoteExpression), rate: { kind: "hz", value: Math.max(0.1, Math.min(20, Number(event.currentTarget.value) || 5)) } }))} />
          }>
            <select aria-label="Motion division" class={control} value={(value() as PeriodicNoteExpression).rate.value}
              onChange={(event) => transform((current) => ({ ...(current as PeriodicNoteExpression), rate: { kind: "beats", value: Number(event.currentTarget.value) } }))}>
              <option value="4">1/1</option><option value="2">1/2</option><option value="1">1/4</option><option value="0.5">1/8</option><option value="0.25">1/16</option>
            </select>
          </Show>
          <CurveSelect value={range().curve} onChange={(curve) => { const active = kind(); transform((current) => active === "bend" ? { ...(current as NoteExpressionRange), curve } : { ...(current as PeriodicNoteExpression), depth: { ...(current as PeriodicNoteExpression).depth, curve } }); }} />
        </div>
      </Show>
      <Show when={!isPeriodic()}><div class="flex justify-end"><CurveSelect value={range().curve} onChange={(curve) => transform((current) => ({ ...(current as NoteExpressionRange), curve }))} /></div></Show>
    </div>
  );
}

function CurveSelect(props: { value: NoteExpressionCurve; onChange: (curve: NoteExpressionCurve) => void }) {
  return <select aria-label="Motion curve" class={control} value={props.value} onChange={(event) => props.onChange(event.currentTarget.value as NoteExpressionCurve)}>
    <option value="linear">Linear</option><option value="ease_in">In</option><option value="ease_out">Out</option><option value="ease_in_out">S</option>
  </select>;
}
