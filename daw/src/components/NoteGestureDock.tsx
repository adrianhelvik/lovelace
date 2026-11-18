import { For, Show, createSignal, type JSX } from "solid-js";

import { DEFAULT_TREMOLO, DEFAULT_VIBRATO } from "../noteExpression";
import { BEND_SEMITONES, type NoteGesture } from "../noteGesture";
import { formatDecimal, formatPercent, formatSemitones } from "../units";
import UiIcon from "./UiIcon";

const perBeat = (rateBeats: number) => `${formatDecimal(1 / rateBeats)} times per beat`;

const tools: Array<{ gesture: NoteGesture; label: string; icon: string; amount: string }> = [
  {
    gesture: "vibrato", label: "Vibrato", icon: "wave",
    amount: `Pitch wobbles up to ${formatDecimal(DEFAULT_VIBRATO.depth.to)} cents, ${perBeat(DEFAULT_VIBRATO.rate.value)}.`,
  },
  {
    gesture: "tremolo", label: "Tremolo", icon: "pulse",
    amount: `Volume dips up to ${formatPercent(DEFAULT_TREMOLO.depth.to)}, ${perBeat(DEFAULT_TREMOLO.rate.value)}.`,
  },
  { gesture: "rise", label: "Rise", icon: "rise", amount: `Pitch bends ${formatSemitones(BEND_SEMITONES)} over the note.` },
  { gesture: "fall", label: "Fall", icon: "fall", amount: `Pitch bends ${formatSemitones(-BEND_SEMITONES)} over the note.` },
];

interface NoteGestureDockProps {
  /** Add the effect where it is missing, or remove it when every target has it. */
  onApply: (gesture: NoteGesture) => void;
  /** Whether every note a click affects already has the effect. */
  isApplied: (gesture: NoteGesture) => boolean;
  onOpenControls: () => void;
  /** The notes a click affects, in words: "1 note selected", "All 12 notes". */
  targetLabel: string;
  targetCount: number;
  /** Pointer dragging uses the roll's live note hit-testing, which is more
   * reliable than native HTML drag events in desktop webviews. */
  onGestureDropAt?: (gesture: NoteGesture, clientX: number, clientY: number) => void;
  onGestureHoverAt?: (clientX: number, clientY: number) => void;
}

/** Note effect toggles. A click acts on the notes the label names. Dragging a
 * button onto a note adds the effect to that note. */
export default function NoteGestureDock(props: NoteGestureDockProps): JSX.Element {
  let active: { gesture: NoteGesture; startX: number; startY: number; moved: boolean } | null = null;
  let suppressClick = false;
  const [ghost, setGhost] = createSignal<{ x: number; y: number; icon: string } | null>(null);

  function startPointerDrag(event: PointerEvent, gesture: NoteGesture) {
    if (event.button !== 0) return;
    active = { gesture, startX: event.clientX, startY: event.clientY, moved: false };
    const target = event.currentTarget as HTMLElement | null;
    target?.setPointerCapture?.(event.pointerId);
  }

  function movePointerDrag(event: PointerEvent, icon: string) {
    if (!active) return;
    const distance = Math.hypot(event.clientX - active.startX, event.clientY - active.startY);
    if (!active.moved && distance < 6) return;
    active.moved = true;
    setGhost({ x: event.clientX, y: event.clientY, icon });
    props.onGestureHoverAt?.(event.clientX, event.clientY);
    event.preventDefault();
  }

  function finishPointerDrag(event: PointerEvent) {
    const drag = active;
    active = null;
    setGhost(null);
    if (!drag?.moved) return;
    suppressClick = true;
    props.onGestureDropAt?.(drag.gesture, event.clientX, event.clientY);
    queueMicrotask(() => { suppressClick = false; });
  }

  function cancelPointerDrag() {
    active = null;
    setGhost(null);
    props.onGestureHoverAt?.(-1, -1);
  }

  return <>
    <Show when={props.targetCount > 0}>
    <nav
      aria-label="Note effects"
      class="absolute right-3 top-[48px] z-30 flex items-center gap-0.5 rounded-lg border border-(--color-border-strong) bg-(--color-panel)/95 p-1 shadow-lg backdrop-blur"
    >
      <span class="px-1.5 text-[10px] font-medium text-(--color-text-muted) whitespace-nowrap">{props.targetLabel}</span>
      <For each={tools}>
        {(tool) => (
          <button
            type="button"
            class="toggle flex h-8 items-center gap-1 rounded-md px-2 text-[11px] font-medium"
            aria-pressed={props.isApplied(tool.gesture)}
            title={`${tool.amount} ${props.isApplied(tool.gesture) ? "Click to remove it." : "Drag onto a note to add it there."}`}
            onClick={() => { if (!suppressClick) props.onApply(tool.gesture); }}
            onPointerDown={(event) => startPointerDrag(event, tool.gesture)}
            onPointerMove={(event) => movePointerDrag(event, tool.icon)}
            onPointerUp={finishPointerDrag}
            onPointerCancel={cancelPointerDrag}
            onDragStart={(event) => event.preventDefault()}
          >
            <UiIcon name={tool.icon} size={14} />
            {tool.label}
          </button>
        )}
      </For>
      <span class="mx-0.5 h-4 w-px bg-(--color-border)" aria-hidden="true" />
      <button
        type="button"
        class="icon-button h-8 w-8 hover:bg-(--color-panel-hi) text-(--color-text-muted) hover:text-(--color-text)"
        aria-label="Open motion controls"
        title="Shape the motion of these notes"
        onClick={props.onOpenControls}
      >
        <UiIcon name="settings" size={16} />
      </button>
    </nav>
    </Show>
    <Show when={ghost()} keyed>
      {(drag) => (
        <div
          aria-hidden="true"
          class="fixed z-100 flex items-center gap-1.5 rounded-lg border border-(--color-accent-bright) bg-(--color-panel) px-2 py-1.5 text-[11px] text-(--color-accent-bright) shadow-xl pointer-events-none"
          style={{ left: `${drag.x + 12}px`, top: `${drag.y + 12}px` }}
        >
          <UiIcon name={drag.icon} size={16} />
          Drop on a note
        </div>
      )}
    </Show>
  </>;
}
