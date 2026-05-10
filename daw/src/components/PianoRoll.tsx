import {
  For,
  Show,
  createMemo,
  createSignal,
  onCleanup,
  onMount,
  type JSX,
} from "solid-js";

import type { Clip, Note } from "../types";
import PianoKeys, { isBlackKey, midiToName } from "./PianoKeys";
import InlineEdit from "./InlineEdit";

const KEY_WIDTH = 64;
const ROW_HEIGHT = 18;
const HEADER_HEIGHT = 36;
const RULER_HEIGHT = 28;
const VELOCITY_STRIP_HEIGHT = 96;
const VELOCITY_BAR_WIDTH = 8;
const MIN_PITCH = 36; // C2
const MAX_PITCH = 96; // C7
const DEFAULT_NOTE_LENGTH = 1; // 1 beat = quarter note

/** Grid options: subdivisions per beat → label (a 1/4 note = one beat). */
export const GRID_OPTIONS: Array<{ value: number; label: string }> = [
  { value: 1, label: "1/4" },
  { value: 2, label: "1/8" },
  { value: 4, label: "1/16" },
  { value: 8, label: "1/32" },
  { value: 16, label: "1/64" },
];

interface Props {
  clip: Clip;
  beatsPerBar: number;
  pixelsPerBeat: number;
  trackColor: string;
  /** Snap granularity, in subdivisions per beat (1 = quarter note … 16 = 1/64). */
  gridSubdivisions: number;
  onChangeGrid: (subdivisions: number) => void;
  onChange: (next: Clip) => void;
  onClose: () => void;
}

type Drag =
  | { kind: "create"; tempNote: Note }
  | { kind: "move"; noteIndex: number; originBeats: number; originPitch: number; pointerStartX: number; pointerStartY: number }
  | { kind: "resize"; noteIndex: number; originLength: number; pointerStartX: number }
  | { kind: "velocity"; noteIndex: number; stripTop: number };

export default function PianoRoll(props: Props): JSX.Element {
  const totalBeats = () => props.clip.length_bars * props.beatsPerBar;
  const gridWidth = () => totalBeats() * props.pixelsPerBeat;
  const gridHeight = () => (MAX_PITCH - MIN_PITCH + 1) * ROW_HEIGHT;
  const gridDenom = () => Math.max(1, props.gridSubdivisions);
  const snap = (beats: number) =>
    Math.max(0, Math.round(beats * gridDenom()) / gridDenom());
  const minLength = () => 1 / gridDenom();

  const [selectedIdx, setSelectedIdx] = createSignal<number | null>(null);
  const [drag, setDrag] = createSignal<Drag | null>(null);
  const [hoverPitch, setHoverPitch] = createSignal<number | null>(null);

  let gridRef: HTMLDivElement | undefined;
  let keysScrollRef: HTMLDivElement | undefined;

  // Center the view on the existing notes' pitch range on first mount
  onMount(() => {
    requestAnimationFrame(() => {
      if (!gridRef) return;
      const notes = props.clip.notes;
      const center = notes.length
        ? notes.reduce((sum, n) => sum + n.pitch, 0) / notes.length
        : 60;
      const targetY = pitchToY(Math.round(center));
      const viewportH = gridRef.clientHeight;
      gridRef.scrollTop = Math.max(0, targetY - viewportH / 2 + ROW_HEIGHT / 2);
      if (keysScrollRef) keysScrollRef.scrollTop = gridRef.scrollTop;
    });
  });

  function syncKeysScroll() {
    if (gridRef && keysScrollRef) {
      keysScrollRef.scrollTop = gridRef.scrollTop;
    }
  }

  function rowToPitch(row: number): number {
    return MAX_PITCH - row;
  }

  function pitchToY(pitch: number): number {
    return (MAX_PITCH - pitch) * ROW_HEIGHT;
  }

  function eventToCell(e: MouseEvent | PointerEvent): { beat: number; pitch: number } {
    if (!gridRef) return { beat: 0, pitch: 60 };
    const rect = gridRef.getBoundingClientRect();
    const x = e.clientX - rect.left + gridRef.scrollLeft;
    const y = e.clientY - rect.top + gridRef.scrollTop;
    const beat = Math.max(0, x / props.pixelsPerBeat);
    const row = Math.max(0, Math.min(MAX_PITCH - MIN_PITCH, Math.floor(y / ROW_HEIGHT)));
    return { beat, pitch: rowToPitch(row) };
  }

  function commitNotes(notes: Note[]) {
    props.onChange({ ...props.clip, notes });
  }

  function onGridPointerDown(e: PointerEvent) {
    if (e.button !== 0) return;
    e.preventDefault();
    const { beat, pitch } = eventToCell(e);
    const startBeats = snap(beat);
    const length = DEFAULT_NOTE_LENGTH;
    const newNote: Note = {
      pitch,
      start_beats: startBeats,
      length_beats: length,
      velocity: 0.8,
    };
    const notes = [...props.clip.notes, newNote];
    commitNotes(notes);
    setSelectedIdx(notes.length - 1);
    setDrag({
      kind: "resize",
      noteIndex: notes.length - 1,
      originLength: length,
      pointerStartX: e.clientX,
    });
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
  }

  function onVelocityBarPointerDown(e: PointerEvent, idx: number) {
    e.stopPropagation();
    e.preventDefault();
    setSelectedIdx(idx);
    const stripEl = (e.currentTarget as HTMLElement).closest(
      "[data-velocity-strip]",
    ) as HTMLElement | null;
    const stripRect = stripEl?.getBoundingClientRect();
    setDrag({
      kind: "velocity",
      noteIndex: idx,
      stripTop: stripRect?.top ?? 0,
    });
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
    // First click already updates velocity to where they clicked
    applyVelocity(e.clientY, idx, stripRect?.top ?? 0);
  }

  function applyVelocity(clientY: number, idx: number, stripTop: number) {
    const y = clientY - stripTop;
    const v = Math.max(0, Math.min(1, 1 - y / VELOCITY_STRIP_HEIGHT));
    const notes = props.clip.notes.map((n, i) =>
      i === idx ? { ...n, velocity: v } : n,
    );
    commitNotes(notes);
  }

  function onNotePointerDown(e: PointerEvent, idx: number, mode: "move" | "resize") {
    e.stopPropagation();
    e.preventDefault();
    setSelectedIdx(idx);
    const note = props.clip.notes[idx];
    if (mode === "move") {
      setDrag({
        kind: "move",
        noteIndex: idx,
        originBeats: note.start_beats,
        originPitch: note.pitch,
        pointerStartX: e.clientX,
        pointerStartY: e.clientY,
      });
    } else {
      setDrag({
        kind: "resize",
        noteIndex: idx,
        originLength: note.length_beats,
        pointerStartX: e.clientX,
      });
    }
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
  }

  function onPointerMove(e: PointerEvent) {
    const d = drag();
    if (!d) {
      setHoverPitch(eventToCell(e).pitch);
      return;
    }
    const beatsPerPx = 1 / props.pixelsPerBeat;

    if (d.kind === "move") {
      const dx = (e.clientX - d.pointerStartX) * beatsPerPx;
      const dy = (e.clientY - d.pointerStartY) / ROW_HEIGHT;
      const newStart = snap(Math.max(0, d.originBeats + dx));
      const newPitch = Math.max(MIN_PITCH, Math.min(MAX_PITCH, Math.round(d.originPitch - dy)));
      const notes = props.clip.notes.map((n, i) =>
        i === d.noteIndex ? { ...n, start_beats: newStart, pitch: newPitch } : n,
      );
      commitNotes(notes);
    } else if (d.kind === "resize") {
      const dx = (e.clientX - d.pointerStartX) * beatsPerPx;
      const newLength = Math.max(minLength(), snap(d.originLength + dx));
      const notes = props.clip.notes.map((n, i) =>
        i === d.noteIndex ? { ...n, length_beats: newLength } : n,
      );
      commitNotes(notes);
    } else if (d.kind === "velocity") {
      applyVelocity(e.clientY, d.noteIndex, d.stripTop);
    }
  }

  function onPointerUp() {
    setDrag(null);
  }

  function nudgeSelected(dBeats: number, dPitch: number) {
    const idx = selectedIdx();
    if (idx == null) return;
    const notes = props.clip.notes.map((n, i) =>
      i === idx
        ? {
            ...n,
            start_beats: Math.max(0, n.start_beats + dBeats),
            pitch: Math.max(MIN_PITCH, Math.min(MAX_PITCH, n.pitch + dPitch)),
          }
        : n,
    );
    commitNotes(notes);
  }

  function quantizeNotes() {
    const notes = props.clip.notes.map((n) => ({
      ...n,
      start_beats: snap(n.start_beats),
      length_beats: Math.max(minLength(), snap(n.length_beats)),
    }));
    commitNotes(notes);
  }

  function onKeyDown(e: KeyboardEvent) {
    if (e.key === "Escape") {
      props.onClose();
      return;
    }
    if (e.key === "Backspace" || e.key === "Delete") {
      const idx = selectedIdx();
      if (idx == null) return;
      const notes = props.clip.notes.filter((_, i) => i !== idx);
      commitNotes(notes);
      setSelectedIdx(null);
      e.preventDefault();
      return;
    }
    if (selectedIdx() == null) return;
    const step = 1 / gridDenom();
    if (e.key === "ArrowLeft") {
      nudgeSelected(-step, 0);
      e.preventDefault();
    } else if (e.key === "ArrowRight") {
      nudgeSelected(step, 0);
      e.preventDefault();
    } else if (e.key === "ArrowUp") {
      nudgeSelected(0, e.shiftKey ? 12 : 1);
      e.preventDefault();
    } else if (e.key === "ArrowDown") {
      nudgeSelected(0, e.shiftKey ? -12 : -1);
      e.preventDefault();
    }
  }

  onMount(() => {
    window.addEventListener("keydown", onKeyDown);
    onCleanup(() => window.removeEventListener("keydown", onKeyDown));
  });

  const totalSubBeats = () => totalBeats() * gridDenom();
  const minorSnaps = createMemo(() =>
    Array.from({ length: totalSubBeats() }, (_, i) => i / gridDenom()).filter(
      (b) => b % 1 !== 0,
    ),
  );

  return (
    <div
      class="absolute inset-0 z-50 flex flex-col bg-(--color-bg)"
      role="dialog"
      aria-label="Piano roll"
    >
      <header
        class="flex items-center gap-3 px-5 bg-(--color-surface) border-b border-(--color-border-strong) shrink-0"
        style={{ height: `${HEADER_HEIGHT}px` }}
      >
        <div class="flex items-center gap-2">
          <span
            class="inline-block w-2 h-2 rounded-full"
            style={{ "background-color": props.trackColor }}
          />
          <h2 class="text-sm font-semibold flex items-center gap-1">
            <span class="text-(--color-text-dim) font-normal">Piano Roll ·</span>
            <InlineEdit
              value={props.clip.name ?? ""}
              placeholder={`clip ${props.clip.id}`}
              onCommit={(v) =>
                props.onChange({
                  ...props.clip,
                  name: v.trim() === "" ? undefined : v.trim(),
                })
              }
            />
          </h2>
          <span class="text-xs text-(--color-text-muted) font-mono">
            {props.clip.notes.length} note{props.clip.notes.length === 1 ? "" : "s"}
          </span>
        </div>
        <div class="ml-auto flex items-center gap-3 text-xs text-(--color-text-muted)">
          <span class="hidden lg:inline">click empty grid to add · drag note to move · drag right edge to resize · backspace to delete · esc to close</span>
          <label class="flex items-center gap-1 font-mono">
            <span class="text-[10px] uppercase tracking-wider">Grid</span>
            <select
              class="bg-(--color-bg) border border-(--color-border) rounded px-1 py-0.5 text-(--color-text) outline-none focus:border-(--color-accent)"
              value={props.gridSubdivisions}
              onChange={(e) => props.onChangeGrid(Number(e.currentTarget.value))}
            >
              {GRID_OPTIONS.map((o) => (
                <option value={o.value}>{o.label}</option>
              ))}
            </select>
          </label>
        </div>
        <button
          class="chip-button hover:chip-button-hover"
          onClick={quantizeNotes}
          title="snap every note's start and length to the grid"
        >
          Quantize
        </button>
        <button
          class="chip-button hover:chip-button-hover"
          onClick={props.onClose}
        >
          Close
        </button>
      </header>

      <div class="flex-1 min-h-0 flex overflow-hidden">
        <div class="flex flex-col">
          <div
            class="bg-(--color-surface) border-b border-(--color-border) shrink-0 sticky top-0 z-10"
            style={{ height: `${RULER_HEIGHT}px`, width: `${KEY_WIDTH}px` }}
          />
          <div ref={keysScrollRef} class="flex-1 overflow-y-scroll" style={{ "scrollbar-width": "none" }}>
            <PianoKeys
              minPitch={MIN_PITCH}
              maxPitch={MAX_PITCH}
              rowHeight={ROW_HEIGHT}
              width={KEY_WIDTH}
              highlightedPitch={hoverPitch()}
            />
          </div>
        </div>

        <div
          ref={gridRef}
          class="flex-1 overflow-auto relative"
          onPointerMove={onPointerMove}
          onPointerUp={onPointerUp}
          onPointerCancel={onPointerUp}
          onScroll={syncKeysScroll}
        >
          {/* Ruler */}
          <div
            class="sticky top-0 z-10 bg-(--color-surface) border-b border-(--color-border)"
            style={{ height: `${RULER_HEIGHT}px`, width: `${gridWidth()}px` }}
          >
            <For each={Array.from({ length: Math.ceil(totalBeats() / props.beatsPerBar) + 1 }, (_, i) => i)}>
              {(bar) => (
                <>
                  <div
                    class="absolute top-0 bottom-0 w-px bg-(--color-border-strong)"
                    style={{ left: `${bar * props.beatsPerBar * props.pixelsPerBeat}px` }}
                  />
                  <span
                    class="absolute top-1.5 text-[10px] text-(--color-text-muted) tabular px-1 leading-none pointer-events-none"
                    style={{ left: `${bar * props.beatsPerBar * props.pixelsPerBeat + 4}px` }}
                  >
                    {bar + 1}
                  </span>
                </>
              )}
            </For>
            <For each={Array.from({ length: Math.ceil(totalBeats()) }, (_, i) => i).filter((b) => b % props.beatsPerBar !== 0)}>
              {(beat) => (
                <div
                  class="absolute bottom-0 h-1.5 w-px bg-(--color-border)"
                  style={{ left: `${beat * props.pixelsPerBeat}px` }}
                />
              )}
            </For>
          </div>

          {/* Grid + notes */}
          <div
            data-grid
            class="relative cursor-cell select-none"
            style={{ width: `${gridWidth()}px`, height: `${gridHeight()}px` }}
            onPointerDown={onGridPointerDown}
          >
            {/* Pitch row striping (black-key tint) */}
            <For each={Array.from({ length: MAX_PITCH - MIN_PITCH + 1 }, (_, i) => i)}>
              {(row) => {
                const pitch = rowToPitch(row);
                const isC = pitch % 12 === 0;
                return (
                  <div
                    class="absolute left-0 right-0 pointer-events-none"
                    classList={{
                      "bg-white/[0.018]": isBlackKey(pitch),
                      "border-b border-(--color-border)/60": isC,
                      "border-b border-(--color-border)/15": !isC,
                    }}
                    style={{
                      top: `${row * ROW_HEIGHT}px`,
                      height: `${ROW_HEIGHT}px`,
                    }}
                  />
                );
              }}
            </For>

            {/* Bar grid lines */}
            <For each={Array.from({ length: Math.ceil(totalBeats() / props.beatsPerBar) + 1 }, (_, i) => i)}>
              {(bar) => (
                <div
                  class="absolute top-0 bottom-0 w-px bg-(--color-border-strong)/70 pointer-events-none"
                  style={{ left: `${bar * props.beatsPerBar * props.pixelsPerBeat}px` }}
                />
              )}
            </For>
            {/* Beat grid lines */}
            <For each={Array.from({ length: Math.ceil(totalBeats()) }, (_, i) => i).filter((b) => b % props.beatsPerBar !== 0)}>
              {(beat) => (
                <div
                  class="absolute top-0 bottom-0 w-px bg-(--color-border) pointer-events-none"
                  style={{ left: `${beat * props.pixelsPerBeat}px` }}
                />
              )}
            </For>
            {/* Sub-beat snap dividers (very faint) */}
            <For each={minorSnaps()}>
              {(b) => (
                <div
                  class="absolute top-0 bottom-0 w-px bg-white/[0.02] pointer-events-none"
                  style={{ left: `${b * props.pixelsPerBeat}px` }}
                />
              )}
            </For>

            {/* Notes */}
            <For each={props.clip.notes}>
              {(note, idx) => (
                <PianoNote
                  note={note}
                  pixelsPerBeat={props.pixelsPerBeat}
                  rowHeight={ROW_HEIGHT}
                  pitchToY={pitchToY}
                  trackColor={props.trackColor}
                  selected={selectedIdx() === idx()}
                  onPointerDown={(e, mode) => onNotePointerDown(e, idx(), mode)}
                />
              )}
            </For>
          </div>

          {/* Velocity strip — sticky to bottom of the scroll viewport */}
          <div
            class="sticky bottom-0 z-20 bg-(--color-surface) border-t border-(--color-border-strong)"
            data-velocity-strip
            style={{
              width: `${gridWidth()}px`,
              height: `${VELOCITY_STRIP_HEIGHT}px`,
              "min-width": `${gridWidth()}px`,
            }}
          >
            <span class="absolute top-1 left-2 text-[9px] uppercase tracking-wider text-(--color-text-muted) pointer-events-none font-mono">
              velocity
            </span>
            <For each={props.clip.notes}>
              {(note, idx) => {
                const x = note.start_beats * props.pixelsPerBeat;
                const h = note.velocity * VELOCITY_STRIP_HEIGHT;
                return (
                  <div
                    class="absolute bottom-0 cursor-ns-resize hover:brightness-125 transition-[filter]"
                    classList={{
                      "ring-1 ring-(--color-accent-bright)":
                        selectedIdx() === idx(),
                    }}
                    style={{
                      left: `${x}px`,
                      width: `${VELOCITY_BAR_WIDTH}px`,
                      height: `${h}px`,
                      "background-color": props.trackColor,
                      "box-shadow": "inset 0 1px 0 rgba(255,255,255,0.15)",
                    }}
                    title={`vel ${note.velocity.toFixed(2)} — drag to adjust`}
                    onPointerDown={(e) => onVelocityBarPointerDown(e, idx())}
                  />
                );
              }}
            </For>
          </div>
        </div>
      </div>

      <Show when={selectedIdx() !== null && props.clip.notes[selectedIdx()!]}>
        <footer class="px-5 py-1.5 bg-(--color-surface) border-t border-(--color-border) text-xs font-mono text-(--color-text-dim) shrink-0 flex gap-4">
          <span>
            pitch <span class="text-(--color-text)">{midiToName(props.clip.notes[selectedIdx()!].pitch)}</span>
          </span>
          <span>
            start <span class="text-(--color-text)">{props.clip.notes[selectedIdx()!].start_beats.toFixed(2)}b</span>
          </span>
          <span>
            len <span class="text-(--color-text)">{props.clip.notes[selectedIdx()!].length_beats.toFixed(2)}b</span>
          </span>
          <span>
            vel <span class="text-(--color-text)">{props.clip.notes[selectedIdx()!].velocity.toFixed(2)}</span>
          </span>
        </footer>
      </Show>
    </div>
  );
}

interface PianoNoteProps {
  note: Note;
  pixelsPerBeat: number;
  rowHeight: number;
  pitchToY: (pitch: number) => number;
  trackColor: string;
  selected: boolean;
  onPointerDown: (e: PointerEvent, mode: "move" | "resize") => void;
}

function PianoNote(props: PianoNoteProps): JSX.Element {
  const left = () => props.note.start_beats * props.pixelsPerBeat;
  const top = () => props.pitchToY(props.note.pitch);
  const width = () => Math.max(4, props.note.length_beats * props.pixelsPerBeat);

  return (
    <div
      class="absolute rounded-sm overflow-hidden flex shadow-[0_1px_2px_rgba(0,0,0,0.4)]"
      classList={{
        "ring-2 ring-(--color-accent-bright)": props.selected,
      }}
      style={{
        left: `${left()}px`,
        top: `${top() + 1}px`,
        width: `${width()}px`,
        height: `${props.rowHeight - 2}px`,
        "background-color": props.trackColor,
      }}
      onPointerDown={(e) => props.onPointerDown(e, "move")}
    >
      <div class="flex-1 bg-gradient-to-b from-white/15 to-black/20 pointer-events-none" />
      <div
        class="w-1.5 cursor-ew-resize hover:bg-white/40"
        onPointerDown={(e) => {
          e.stopPropagation();
          props.onPointerDown(e, "resize");
        }}
      />
    </div>
  );
}
