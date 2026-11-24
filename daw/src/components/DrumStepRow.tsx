import { For, Index, Show, createSignal, onCleanup, onMount, type JSX } from "solid-js";

import type { Note } from "../types";
import type { KitRow } from "../soundRange";
import { stepRowPixelsPerBeat, stepsOf } from "../stepRow";
import { midiToName } from "./PianoKeys";
import Playhead from "./Playhead";
import { draggedAudioFile, dragHasAudioFile } from "../fileBrowser";

const LABEL_WIDTH = 112;
const RULER_HEIGHT = 28;
/** One drum gets a tall row. A kit stacks shorter rows so its pads fit. */
const SINGLE_ROW_HEIGHT = 56;
const KIT_ROW_HEIGHT = 36;
/** Dragging a hit this many pixels up or down moves its velocity from 0 to 1. */
const VELOCITY_DRAG_PX = 120;
/** A press that moves less than this is a click. */
const DRAG_START_PX = 3;

interface Props {
  /** The rows, top to bottom: one for a drum, one per pad for a kit. */
  rows: readonly KitRow[];
  notes: readonly Note[];
  totalBeats: number;
  beatsPerBar: number;
  gridDenom: number;
  pixelsPerBeat: number;
  /** How many beats the row fits into its width when it opens: the phrase
   *  and a little room. All of `totalBeats` stays reachable by scrolling. */
  viewBeats?: number;
  color: string;
  playheadBeats: number;
  isPlaying: boolean;
  onToggle: (pitch: number, stepIndex: number) => void;
  /** A velocity drag or an arrow key on a hit. */
  onVelocity: (pitch: number, stepIndex: number, velocity: number) => void;
  /** A velocity drag starts or ends. The changes between them are one undo
   *  step. */
  onGestureStart?: () => void;
  onGestureEnd?: () => void;
  /** Play the row's sound. */
  onPlayRow?: (pitch: number) => void;
  /** Put the audio file at `path` on the pad of the row on `pitch`. Rows take
   *  a dropped file only with it. */
  onDropFile?: (pitch: number, path: string) => void;
  onShowKeys: () => void;
}

/** Drum sounds as rows of grid steps on one time axis. A click on a step adds
 *  or removes a hit. Dragging a hit up or down sets its velocity. */
export default function DrumStepRow(props: Props): JSX.Element {
  // The steps fill the width the editor gives them, so a one-bar phrase is
  // not a short strip at the left of a wide editor.
  const [available, setAvailable] = createSignal(0);
  /** The row a dragged audio file is over. */
  const [dropPitch, setDropPitch] = createSignal<number | null>(null);
  let scroller: HTMLDivElement | undefined;
  onMount(() => {
    if (!scroller || typeof ResizeObserver === "undefined") return;
    const measure = () => setAvailable(scroller.clientWidth);
    const observer = new ResizeObserver(measure);
    observer.observe(scroller);
    measure();
    onCleanup(() => observer.disconnect());
  });
  const pixelsPerBeat = () => stepRowPixelsPerBeat(available() - 8, props.viewBeats ?? props.totalBeats, props.gridDenom, props.pixelsPerBeat);
  const rowHeight = () => (props.rows.length > 1 ? KIT_ROW_HEIGHT : SINGLE_ROW_HEIGHT);
  const stepWidth = () => pixelsPerBeat() / Math.max(1, props.gridDenom);
  const width = () => props.totalBeats * pixelsPerBeat();
  const bars = () => Array.from({ length: Math.ceil(props.totalBeats / props.beatsPerBar) }, (_, i) => i);
  const isBeat = (startBeats: number) => Math.abs(startBeats - Math.round(startBeats)) < 1e-6;
  const isBar = (startBeats: number) => isBeat(startBeats) && Math.round(startBeats) % props.beatsPerBar === 0;
  const lit = (startBeats: number) =>
    props.isPlaying && props.playheadBeats >= startBeats && props.playheadBeats < startBeats + stepWidth() / pixelsPerBeat();

  /** Set when a press on a hit became a velocity drag, so its click does not
   *  also remove the hit. */
  let dragged = false;

  function pressHit(event: PointerEvent, pitch: number, index: number, velocity: number) {
    if (event.button !== 0) return;
    dragged = false;
    const target = event.currentTarget as HTMLElement;
    const startY = event.clientY;
    let dragging = false;
    target.setPointerCapture?.(event.pointerId);
    const move = (next: PointerEvent) => {
      const dy = startY - next.clientY;
      if (!dragging && Math.abs(dy) < DRAG_START_PX) return;
      if (!dragging) {
        dragging = true;
        dragged = true;
        props.onGestureStart?.();
      }
      props.onVelocity(pitch, index, Math.max(0.01, Math.min(1, velocity + dy / VELOCITY_DRAG_PX)));
    };
    const end = () => {
      target.removeEventListener("pointermove", move);
      target.removeEventListener("pointerup", end);
      target.removeEventListener("pointercancel", end);
      if (dragging) props.onGestureEnd?.();
    };
    target.addEventListener("pointermove", move);
    target.addEventListener("pointerup", end);
    target.addEventListener("pointercancel", end);
  }

  function keyOnHit(event: KeyboardEvent, pitch: number, index: number, velocity: number) {
    if (event.key !== "ArrowUp" && event.key !== "ArrowDown") return;
    event.preventDefault();
    event.stopPropagation();
    const step = event.shiftKey ? 0.2 : 0.05;
    props.onVelocity(pitch, index, Math.max(0.01, Math.min(1, velocity + (event.key === "ArrowUp" ? step : -step))));
  }

  return (
    <div class="flex-1 min-h-0 flex overflow-hidden">
      <div class="flex flex-col shrink-0 border-r border-(--color-border)" style={{ width: `${LABEL_WIDTH}px` }}>
        <div class="shrink-0 border-b border-(--color-border) bg-(--color-surface)" style={{ height: `${RULER_HEIGHT}px` }} />
        <For each={props.rows}>
          {(row) => (
            <button
              type="button"
              class="flex flex-col items-start justify-center gap-0.5 border-b border-(--color-border)/40 px-1.5 text-left hover:bg-(--color-hover)"
              style={{ height: `${rowHeight()}px` }}
              title={props.onPlayRow ? `Play ${row.name}` : row.name}
              aria-label={`Play ${row.name}`}
              onPointerDown={(e) => { if (e.button === 0) props.onPlayRow?.(row.pitch); }}
              classList={{ "ring-1 ring-inset ring-(--color-accent)": dropPitch() === row.pitch }}
              onDragOver={(event) => {
                if (!props.onDropFile || !dragHasAudioFile(event.dataTransfer)) return;
                event.preventDefault();
                event.stopPropagation();
                if (event.dataTransfer) event.dataTransfer.dropEffect = "copy";
                setDropPitch(row.pitch);
              }}
              onDragLeave={() => setDropPitch(null)}
              onDrop={(event) => {
                setDropPitch(null);
                const path = draggedAudioFile(event.dataTransfer);
                if (!props.onDropFile || path == null) return;
                event.preventDefault();
                event.stopPropagation();
                props.onDropFile(row.pitch, path);
              }}
            >
              <span class="w-full truncate text-[11px] font-medium text-(--color-text)">{row.name}</span>
              <span class="font-mono text-[10px] leading-none text-(--color-text-muted)">{midiToName(row.pitch)}</span>
            </button>
          )}
        </For>
        <button
          type="button"
          class="mx-1.5 mt-1 rounded border border-(--color-border) px-1 py-0.5 text-[10px] text-(--color-text-muted) hover:bg-(--color-hover) hover:text-(--color-text)"
          title="Show the piano keys, to write on other rows"
          onClick={() => props.onShowKeys()}
        >
          Show keys
        </button>
      </div>
      <div class="flex-1 overflow-auto relative" ref={scroller}>
        <div class="sticky top-0 z-10 relative border-b border-(--color-border) bg-(--color-surface)" style={{ height: `${RULER_HEIGHT}px`, width: `${width()}px` }}>
          <For each={bars()}>
            {(bar) => (
              <span
                class="absolute top-1.5 px-1 text-[10px] leading-none text-(--color-text-muted) tabular border-l border-(--color-border-strong)"
                style={{ left: `${bar * props.beatsPerBar * pixelsPerBeat()}px` }}
              >
                {bar + 1}
              </span>
            )}
          </For>
        </div>
        <div class="relative" style={{ width: `${width()}px` }}>
          <For each={props.rows}>
            {(row) => (
              <div
                role="group"
                aria-label={`${row.name} steps`}
                class="relative flex border-b border-(--color-border)/40"
                style={{ width: `${width()}px`, height: `${rowHeight()}px` }}
              >
                <Index each={stepsOf(props.notes, row.pitch, props.totalBeats, props.gridDenom)}>
                  {(step) => (
                    <button
                      type="button"
                      aria-label={`Step ${step().index + 1}`}
                      aria-pressed={step().on}
                      title={step().on
                        ? `Velocity ${Math.round(step().velocity * 100)}%. Drag up or down to change it. Click or right-click to remove the hit.`
                        : "Click to add a hit"}
                      class="h-full shrink-0 p-[2px] touch-none"
                      classList={{
                        "border-l border-(--color-border-strong)": isBar(step().startBeats),
                        "border-l border-(--color-border)": !isBar(step().startBeats) && isBeat(step().startBeats),
                        "border-l border-(--color-border)/30": !isBeat(step().startBeats),
                      }}
                      style={{ width: `${stepWidth()}px` }}
                      onPointerDown={(e) => { if (step().on) pressHit(e, row.pitch, step().index, step().velocity); }}
                      onKeyDown={(e) => { if (step().on) keyOnHit(e, row.pitch, step().index, step().velocity); }}
                      onClick={() => {
                        if (dragged) { dragged = false; return; }
                        props.onToggle(row.pitch, step().index);
                      }}
                      onContextMenu={(e) => {
                        // Right-click erases a hit, as it erases a note in the
                        // piano roll. Never the webview's own menu.
                        e.preventDefault();
                        if (step().on) props.onToggle(row.pitch, step().index);
                      }}
                    >
                      <span
                        class="relative block h-full w-full overflow-hidden rounded-sm bg-(--color-surface) transition-colors"
                        classList={{ "hover:bg-(--color-hover)": !step().on, "brightness-150": step().on && lit(step().startBeats) }}
                      >
                        <Show when={step().on}>
                          {/* The hit fills the step up to its velocity. A quiet hit
                              stays a sliver, not a floor that looks like 18%. */}
                          <span
                            class="absolute inset-x-0 bottom-0 rounded-sm"
                            style={{ height: `max(2px, ${step().velocity * 100}%)`, "background-color": props.color }}
                          />
                        </Show>
                      </span>
                    </button>
                  )}
                </Index>
              </div>
            )}
          </For>
          <Show when={props.playheadBeats >= -1e-6 && props.playheadBeats <= props.totalBeats + 1e-6}>
            <Playhead
              positionBeats={Math.max(0, Math.min(props.totalBeats, props.playheadBeats))}
              pixelsPerBeat={pixelsPerBeat()}
              smooth={props.isPlaying}
              head={false}
            />
          </Show>
        </div>
        <p class="px-2 pt-2 text-[11px] text-(--color-text-muted)">
          Click a step to add or remove a hit. Drag a hit up or down to set how hard it plays.
        </p>
      </div>
    </div>
  );
}
