import { Show, createMemo, onCleanup, onMount, type JSX } from "solid-js";
import { Portal } from "solid-js/web";
import type { Note } from "../types";
import {
  DEFAULT_BEND,
  DEFAULT_TREMOLO,
  DEFAULT_VIBRATO,
  readNoteExpressions,
  withBend,
  withPeriodicExpression,
  type NoteExpressionCurve,
  type NoteExpressionRate,
  type PeriodicNoteExpression,
} from "../noteExpression";

export type NoteGestureKind = "bend" | "vibrato" | "tremolo";

interface Props {
  note: Note;
  pitchName: string;
  anchor: { x: number; y: number };
  activeGesture: NoteGestureKind | null;
  onChange: (note: Note) => void;
  onFocusGesture: (kind: NoteGestureKind | null) => void;
  onClose: () => void;
}

const CURVES: { value: NoteExpressionCurve; label: string }[] = [
  { value: "linear", label: "Linear" },
  { value: "ease_in", label: "Ease in" },
  { value: "ease_out", label: "Ease out" },
  { value: "ease_in_out", label: "Ease in/out" },
];

const SYNC_RATES = [
  { value: 4, label: "1/1" },
  { value: 2, label: "1/2" },
  { value: 1, label: "1/4" },
  { value: 0.5, label: "1/8" },
  { value: 0.25, label: "1/16" },
  { value: 0.125, label: "1/32" },
];

function clampNumber(value: string, lo: number, hi: number, fallback: number): number {
  const n = Number(value);
  return Number.isFinite(n) ? Math.max(lo, Math.min(hi, n)) : fallback;
}

function CurveSelect(props: { value: NoteExpressionCurve; onChange: (value: NoteExpressionCurve) => void }): JSX.Element {
  return (
    <label class="flex items-center justify-between gap-3 text-[11px] text-(--color-text-dim)">
      <span>Shape</span>
      <select
        class="w-28 rounded-md border border-(--color-border) bg-(--color-surface) px-2 py-1 text-(--color-text) outline-none focus:border-(--color-accent)"
        value={props.value}
        onChange={(e) => props.onChange(e.currentTarget.value as NoteExpressionCurve)}
      >
        {CURVES.map((curve) => <option value={curve.value}>{curve.label}</option>)}
      </select>
    </label>
  );
}

function RateControl(props: { rate: NoteExpressionRate; onChange: (rate: NoteExpressionRate) => void }): JSX.Element {
  const synced = () => props.rate.kind === "beats";
  return (
    <div class="grid grid-cols-[1fr_auto] items-center gap-2">
      <label class="flex items-center justify-between gap-3 text-[11px] text-(--color-text-dim)">
        <span>Rate</span>
        <Show
          when={synced()}
          fallback={
            <span class="flex items-center gap-1">
              <input
                class="w-20 rounded-md border border-(--color-border) bg-(--color-surface) px-2 py-1 text-right font-mono text-(--color-text) outline-none focus:border-(--color-accent)"
                type="number"
                min="0.1"
                max="20"
                step="0.1"
                value={props.rate.value}
                onChange={(e) => props.onChange({ kind: "hz", value: clampNumber(e.currentTarget.value, 0.1, 20, 5) })}
              />
              <span>Hz</span>
            </span>
          }
        >
          <select
            class="w-24 rounded-md border border-(--color-border) bg-(--color-surface) px-2 py-1 font-mono text-(--color-text) outline-none focus:border-(--color-accent)"
            value={props.rate.value}
            onChange={(e) => props.onChange({ kind: "beats", value: Number(e.currentTarget.value) })}
          >
            {SYNC_RATES.map((rate) => <option value={rate.value}>{rate.label}</option>)}
          </select>
        </Show>
      </label>
      <button
        class="rounded-md border border-(--color-border) px-2 py-1 text-[10px] text-(--color-text-dim) hover:border-(--color-accent) hover:text-(--color-text) focus-visible:outline focus-visible:outline-1 focus-visible:outline-(--color-accent)"
        onClick={() => props.onChange(synced() ? { kind: "hz", value: 5 } : { kind: "beats", value: 0.5 })}
        title={synced() ? "switch to free-running Hertz" : "sync rate to song tempo"}
      >
        {synced() ? "SYNC" : "FREE"}
      </button>
    </div>
  );
}

export default function NoteExpressionInspector(props: Props): JSX.Element {
  let panelRef: HTMLDivElement | undefined;
  const expressions = createMemo(() => readNoteExpressions(props.note));
  const position = createMemo(() => {
    const width = 360;
    const estimatedHeight = 540;
    const left = Math.max(12, Math.min(props.anchor.x + 12, window.innerWidth - width - 12));
    const below = props.anchor.y + 14;
    const top = below + estimatedHeight < window.innerHeight
      ? below
      : Math.max(12, props.anchor.y - Math.min(estimatedHeight, window.innerHeight - 24));
    return { left, top };
  });

  onMount(() => {
    const outside = (event: PointerEvent) => {
      if (!panelRef?.contains(event.target as Node)) props.onClose();
    };
    const timer = window.setTimeout(() => {
      window.addEventListener("pointerdown", outside, true);
    }, 0);
    onCleanup(() => {
      window.clearTimeout(timer);
      window.removeEventListener("pointerdown", outside, true);
    });
  });

  const updatePeriodic = (
    kind: "vibrato" | "tremolo",
    current: PeriodicNoteExpression,
    patch: Partial<PeriodicNoteExpression>,
  ) => props.onChange(withPeriodicExpression(props.note, kind, { ...current, ...patch }));

  return (
    <Portal>
      <div
        ref={panelRef}
        role="dialog"
        aria-label={`Edit ${props.pitchName} note expression`}
        class="fixed z-[1000] w-[360px] overflow-hidden rounded-xl border border-(--color-border-strong) bg-(--color-panel) text-(--color-text) shadow-[0_18px_48px_rgba(0,0,0,0.55)]"
        style={{ left: `${position().left}px`, top: `${position().top}px`, "max-height": "calc(100vh - 24px)" }}
        onPointerDown={(e) => e.stopPropagation()}
        onKeyDown={(e) => {
          if (e.key === "Escape") {
            e.stopPropagation();
            props.onClose();
          }
        }}
      >
        <header class="flex items-center justify-between border-b border-(--color-border) bg-(--color-surface) px-4 py-3">
          <div>
            <div class="text-sm font-semibold">{props.pitchName}</div>
            <div class="mt-0.5 font-mono text-[10px] text-(--color-text-muted)">
              {props.note.start_beats.toFixed(2)}b · {props.note.length_beats.toFixed(2)}b · vel {props.note.velocity.toFixed(2)}
            </div>
          </div>
          <button
            autofocus
            aria-label="Close note editor"
            class="grid h-7 w-7 place-items-center rounded-md text-(--color-text-dim) hover:bg-white/8 hover:text-(--color-text) focus-visible:outline focus-visible:outline-1 focus-visible:outline-(--color-accent)"
            onClick={props.onClose}
          >
            ×
          </button>
        </header>

        <div class="max-h-[calc(100vh-92px)] overflow-y-auto p-3">
          <div class="mb-3 grid grid-cols-3 gap-1 rounded-lg bg-(--color-surface) p-1">
            {(["bend", "vibrato", "tremolo"] as const).map((kind) => {
              const present = () => !!expressions()[kind];
              return (
                <button
                  class="rounded-md px-2 py-2 text-[11px] capitalize transition-colors focus-visible:outline focus-visible:outline-1 focus-visible:outline-(--color-accent)"
                  classList={{
                    "bg-(--color-accent)/20 text-(--color-accent-bright)": props.activeGesture === kind,
                    "text-(--color-text-dim) hover:bg-white/5 hover:text-(--color-text)": props.activeGesture !== kind,
                  }}
                  onClick={() => {
                    if (!present()) {
                      if (kind === "bend") props.onChange(withBend(props.note, DEFAULT_BEND));
                      else props.onChange(withPeriodicExpression(props.note, kind, kind === "vibrato" ? DEFAULT_VIBRATO : DEFAULT_TREMOLO));
                    }
                    props.onFocusGesture(kind);
                  }}
                >
                  {present() ? "● " : "+ "}{kind}
                </button>
              );
            })}
          </div>

          <Show when={props.activeGesture === "bend" ? expressions().bend : undefined} keyed>
            {(bend) => (
              <section class="space-y-3 rounded-lg bg-(--color-surface) p-3">
                <div class="flex items-center justify-between">
                  <span class="text-xs font-medium">Pitch bend</span>
                  <button class="text-[10px] text-(--color-text-muted) hover:text-red-300" onClick={() => {
                    props.onChange(withBend(props.note, undefined));
                    props.onFocusGesture(null);
                  }}>Remove</button>
                </div>
                <div class="grid grid-cols-2 gap-2">
                  {(["from", "to"] as const).map((edge) => (
                    <label class="text-[10px] text-(--color-text-dim)">
                      {edge === "from" ? "Start" : "End"}
                      <span class="mt-1 flex items-center gap-1">
                        <input
                          class="min-w-0 flex-1 rounded-md border border-(--color-border) bg-(--color-panel) px-2 py-1.5 text-right font-mono text-xs text-(--color-text) outline-none focus:border-(--color-accent)"
                          type="number" min="-24" max="24" step="1" value={bend[edge]}
                          onChange={(e) => props.onChange(withBend(props.note, { ...bend, [edge]: clampNumber(e.currentTarget.value, -24, 24, bend[edge]) }))}
                        />
                        <span>st</span>
                      </span>
                    </label>
                  ))}
                </div>
                <CurveSelect value={bend.curve} onChange={(curve) => props.onChange(withBend(props.note, { ...bend, curve }))} />
              </section>
            )}
          </Show>

          {(["vibrato", "tremolo"] as const).map((kind) => (
            <Show when={props.activeGesture === kind ? expressions()[kind] : undefined} keyed>
              {(expression) => {
                const max = kind === "vibrato" ? 200 : 1;
                const unit = kind === "vibrato" ? "ct" : "%";
                const display = (value: number) => kind === "vibrato" ? value : Math.round(value * 100);
                const model = (value: number) => kind === "vibrato" ? value : value / 100;
                return (
                  <section class="space-y-3 rounded-lg bg-(--color-surface) p-3">
                    <div class="flex items-center justify-between">
                      <span class="text-xs font-medium capitalize">{kind}</span>
                      <button class="text-[10px] text-(--color-text-muted) hover:text-red-300" onClick={() => {
                        props.onChange(withPeriodicExpression(props.note, kind, undefined));
                        props.onFocusGesture(null);
                      }}>Remove</button>
                    </div>
                    <RateControl rate={expression.rate} onChange={(rate) => updatePeriodic(kind, expression, { rate })} />
                    <div class="grid grid-cols-2 gap-2">
                      {(["from", "to"] as const).map((edge) => (
                        <label class="text-[10px] text-(--color-text-dim)">
                          {edge === "from" ? "Start depth" : "End depth"}
                          <span class="mt-1 flex items-center gap-1">
                            <input
                              class="min-w-0 flex-1 rounded-md border border-(--color-border) bg-(--color-panel) px-2 py-1.5 text-right font-mono text-xs text-(--color-text) outline-none focus:border-(--color-accent)"
                              type="number" min="0" max={kind === "vibrato" ? max : 100} step={kind === "vibrato" ? 1 : 5}
                              value={display(expression.depth[edge])}
                              onChange={(e) => {
                                const shownMax = kind === "vibrato" ? max : 100;
                                const next = model(clampNumber(e.currentTarget.value, 0, shownMax, display(expression.depth[edge])));
                                updatePeriodic(kind, expression, { depth: { ...expression.depth, [edge]: next } });
                              }}
                            />
                            <span>{unit}</span>
                          </span>
                        </label>
                      ))}
                    </div>
                    <CurveSelect value={expression.depth.curve} onChange={(curve) => updatePeriodic(kind, expression, { depth: { ...expression.depth, curve } })} />
                  </section>
                );
              }}
            </Show>
          ))}

          <Show when={!props.activeGesture}>
            <div class="px-2 py-8 text-center text-xs text-(--color-text-muted)">
              Add a gesture to shape this note over time.
            </div>
          </Show>
        </div>
      </div>
    </Portal>
  );
}
