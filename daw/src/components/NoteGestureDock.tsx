import { For, Show, createSignal, type JSX } from "solid-js";

import { type NoteGesture } from "../noteGesture";
import UiIcon from "./UiIcon";

const tools: Array<{ gesture: NoteGesture; label: string; icon: string }> = [
  { gesture: "vibrato", label: "Apply vibrato", icon: "wave" },
  { gesture: "tremolo", label: "Apply tremolo", icon: "pulse" },
  { gesture: "rise", label: "Apply pitch rise", icon: "rise" },
  { gesture: "fall", label: "Apply pitch fall", icon: "fall" },
];

interface NoteGestureDockProps {
  onApply: (gesture: NoteGesture) => void;
  onOpenControls: () => void;
  /** Scope a click will affect, shown before the gesture is committed. */
  targetLabel: string;
  targetCount: number;
  onOpenTrackMotion?: () => void;
  /** Pointer dragging uses the roll's live note hit-testing, which is more
   * reliable than native HTML drag events in desktop webviews. */
  onGestureDropAt?: (gesture: NoteGesture, clientX: number, clientY: number) => void;
  onGestureHoverAt?: (clientX: number, clientY: number) => void;
}

/** A compact, persistent affordance for adding note-local motion. Buttons work
 * immediately; dragging one onto a note uses the same gesture. */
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
    <Show when={props.targetCount > 0 || props.onOpenTrackMotion}>
    <nav
      aria-label="Note gesture tools"
      class="absolute right-3 top-[48px] z-30 flex items-center gap-0.5 rounded-lg border border-(--color-border-strong) bg-(--color-panel)/95 p-1 shadow-lg backdrop-blur"
    >
      <Show when={props.targetCount > 0}>
      <span class="px-1.5 text-[9px] font-medium text-(--color-text-muted) whitespace-nowrap" aria-label={`Note gesture target: ${props.targetLabel}`} title={`Click gestures affect ${props.targetLabel}`}>{props.targetLabel}</span>
      <For each={tools}>
        {(tool) => (
          <button
            type="button"
            class="icon-button h-9 w-9 hover:bg-(--color-panel-hi) text-(--color-text-muted) hover:text-(--color-text)"
            style={{ width: "36px", height: "36px" }}
            aria-label={tool.label}
            title={`${tool.label} · drag onto a note`}
            onClick={() => { if (!suppressClick) props.onApply(tool.gesture); }}
            onPointerDown={(event) => startPointerDrag(event, tool.gesture)}
            onPointerMove={(event) => movePointerDrag(event, tool.icon)}
            onPointerUp={finishPointerDrag}
            onPointerCancel={cancelPointerDrag}
            onDragStart={(event) => event.preventDefault()}
          >
            <UiIcon name={tool.icon} size={16} />
          </button>
        )}
      </For>
      </Show>
      <Show when={props.onOpenTrackMotion}>
        <Show when={props.targetCount > 0}><span class="mx-0.5 h-4 w-px bg-(--color-border)" aria-hidden="true" /></Show>
        <button
          type="button"
          class="icon-button h-9 w-9 hover:bg-(--color-panel-hi) text-(--color-text-muted) hover:text-(--color-text)"
          style={{ width: "36px", height: "36px" }}
          aria-label="Timeline motion"
          title="Timeline motion"
          onClick={() => props.onOpenTrackMotion?.()}
        >
          <UiIcon name="loop" size={16} />
        </button>
      </Show>
      <Show when={props.targetCount > 0}>
      <span class="mx-0.5 h-4 w-px bg-(--color-border)" aria-hidden="true" />
      <button
        type="button"
        class="icon-button h-9 w-9 hover:bg-(--color-panel-hi) text-(--color-text-muted) hover:text-(--color-text)"
        style={{ width: "36px", height: "36px" }}
        aria-label="Open motion controls"
        title="Shape selected note motion"
        onClick={props.onOpenControls}
      >
        <UiIcon name="settings" size={16} />
      </button>
      </Show>
    </nav>
    </Show>
    <Show when={ghost()} keyed>
      {(drag) => (
        <div
          aria-hidden="true"
          class="fixed z-100 flex h-9 w-9 items-center justify-center rounded-lg border border-(--color-accent-bright) bg-(--color-panel) text-(--color-accent-bright) shadow-xl pointer-events-none"
          style={{ left: `${drag.x + 12}px`, top: `${drag.y + 12}px` }}
        >
          <UiIcon name={drag.icon} size={18} />
        </div>
      )}
    </Show>
  </>;
}
