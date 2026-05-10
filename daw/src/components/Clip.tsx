import { For, createMemo, createSignal, type JSX } from "solid-js";
import type { Clip as ClipModel } from "../types";

const RESIZE_HANDLE_PX = 6;
const SNAP_BARS = 0.25; // snap to 1/4 bar (one beat in 4/4)

function snapBars(bars: number): number {
  return Math.max(0, Math.round(bars / SNAP_BARS) * SNAP_BARS);
}

interface Props {
  clip: ClipModel;
  beatsPerBar: number;
  pixelsPerBeat: number;
  trackHeight: number;
  trackColor: string;
  selected?: boolean;
  onSelect?: () => void;
  onOpen?: () => void;
  onToggleMute?: () => void;
  onMove?: (clipId: number, newStartBars: number) => void;
  onResize?: (clipId: number, newLengthBars: number) => void;
}

type LocalDrag =
  | null
  | { kind: "move"; pointerStartX: number; originStartBars: number }
  | { kind: "resize"; pointerStartX: number; originLengthBars: number };

export default function Clip(props: Props): JSX.Element {
  const left = () => props.clip.start_bars * props.beatsPerBar * props.pixelsPerBeat;
  const width = () => props.clip.length_bars * props.beatsPerBar * props.pixelsPerBeat;

  const [drag, setDrag] = createSignal<LocalDrag>(null);

  const noteRange = createMemo(() => {
    if (props.clip.notes.length === 0) return { min: 60, max: 72 };
    const pitches = props.clip.notes.map((n) => n.pitch);
    const min = Math.min(...pitches);
    const max = Math.max(...pitches);
    const padding = Math.max(2, Math.ceil((max - min) * 0.1));
    return { min: min - padding, max: max + padding };
  });

  const totalBeats = () => props.clip.length_bars * props.beatsPerBar;
  const label = () =>
    props.clip.name && props.clip.name.length > 0
      ? props.clip.name
      : `${props.clip.notes.length} note${props.clip.notes.length === 1 ? "" : "s"}`;

  function onBodyPointerDown(e: PointerEvent) {
    e.stopPropagation();
    if (e.button !== 0) return;
    e.preventDefault();
    props.onSelect?.();
    setDrag({
      kind: "move",
      pointerStartX: e.clientX,
      originStartBars: props.clip.start_bars,
    });
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
  }

  function onResizePointerDown(e: PointerEvent) {
    e.stopPropagation();
    if (e.button !== 0) return;
    e.preventDefault();
    props.onSelect?.();
    setDrag({
      kind: "resize",
      pointerStartX: e.clientX,
      originLengthBars: props.clip.length_bars,
    });
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
  }

  function onPointerMove(e: PointerEvent) {
    const d = drag();
    if (!d) return;
    const dxPx = e.clientX - d.pointerStartX;
    const dxBars = dxPx / (props.beatsPerBar * props.pixelsPerBeat);
    if (d.kind === "move") {
      props.onMove?.(
        props.clip.id,
        snapBars(d.originStartBars + dxBars),
      );
    } else if (d.kind === "resize") {
      props.onResize?.(
        props.clip.id,
        Math.max(SNAP_BARS, snapBars(d.originLengthBars + dxBars)),
      );
    }
  }

  function onPointerUp() {
    setDrag(null);
  }

  return (
    <div
      class="absolute top-1.5 bottom-1.5 rounded-md overflow-hidden cursor-grab active:cursor-grabbing group transition-shadow"
      classList={{
        "ring-2 ring-(--color-accent-bright) ring-offset-1 ring-offset-(--color-panel)":
          !!props.selected,
        "opacity-45": !!props.clip.muted,
      }}
      style={{
        left: `${left()}px`,
        width: `${width()}px`,
        "background-color": props.trackColor,
        "box-shadow": "inset 0 1px 0 rgba(255,255,255,0.08), 0 1px 2px rgba(0,0,0,0.3)",
      }}
      onPointerDown={onBodyPointerDown}
      onPointerMove={onPointerMove}
      onPointerUp={onPointerUp}
      onPointerCancel={onPointerUp}
      onDblClick={(e) => {
        e.stopPropagation();
        props.onOpen?.();
      }}
      title="drag to move · drag right edge to resize · double-click to edit notes"
    >
      <div class="absolute inset-0 bg-gradient-to-b from-white/10 to-black/20 pointer-events-none" />
      <div class="absolute top-1 left-2 right-7 text-[11px] font-medium text-white/90 truncate pointer-events-none">
        {label()}
      </div>
      <button
        class="absolute top-0.5 right-0.5 w-4 h-4 rounded text-[9px] font-bold leading-none transition-colors"
        classList={{
          "bg-red-700 text-red-50": !!props.clip.muted,
          "bg-black/20 text-white/50 opacity-0 group-hover:opacity-100": !props.clip.muted,
        }}
        onPointerDown={(e) => e.stopPropagation()}
        onDblClick={(e) => e.stopPropagation()}
        onClick={(e) => {
          e.stopPropagation();
          props.onToggleMute?.();
        }}
        title={props.clip.muted ? "unmute clip" : "mute clip"}
      >
        M
      </button>
      <div class="absolute inset-x-1 bottom-1 top-5 pointer-events-none">
        <svg
          class="w-full h-full block"
          viewBox={`0 0 ${totalBeats()} ${noteRange().max - noteRange().min + 1}`}
          preserveAspectRatio="none"
        >
          <For each={props.clip.notes}>
            {(note) => {
              const y = noteRange().max - note.pitch;
              return (
                <rect
                  x={note.start_beats}
                  y={y}
                  width={note.length_beats}
                  height={0.9}
                  fill={`rgba(255,255,255,${0.3 + 0.6 * note.velocity})`}
                  rx="0.04"
                />
              );
            }}
          </For>
        </svg>
      </div>
      {/* Right-edge resize handle */}
      <div
        class="absolute top-0 bottom-0 right-0 cursor-ew-resize hover:bg-white/20"
        style={{ width: `${RESIZE_HANDLE_PX}px` }}
        onPointerDown={onResizePointerDown}
        onPointerMove={onPointerMove}
        onPointerUp={onPointerUp}
        onPointerCancel={onPointerUp}
      />
    </div>
  );
}
