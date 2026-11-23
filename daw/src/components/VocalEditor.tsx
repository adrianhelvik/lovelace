import { For, Show, createEffect, createMemo, createSignal, on, onCleanup, onMount, untrack, type JSX } from "solid-js";
import { modalDialogOpen } from "../modalDialogs";
import { invoke as tauriInvoke } from "@tauri-apps/api/core";

import {
  CURVE_FIELDS,
  addBendPoint,
  moveBendPoint,
  pruneCurve,
  removeBendPoint,
  KEY_ROOTS,
  KEY_SCALES,
  addCurvePoint,
  clearNote,
  constantCurve,
  curveValueAt,
  defaultVocalEdit,
  deleteCurvePoint,
  MIN_NOTE_SECONDS,
  findNoteEdit,
  formatKey,
  formatPitch,
  holdToShiftLimit,
  keyContains,
  moveCurvePoint,
  parseKey,
  pitchToWrite,
  roundVocal,
  setNoteDrift,
  setNotePitch,
  setNoteTimes,
  setNoteVibrato,
  snapToKey,
  soundingPitch,
  splitNote,
  type Curve,
  type CurveField,
  type SoundingShift,
  type VocalEdit,
  type VocalView,
  type VocalViewNote,
} from "../vocal";
import { formatCents, formatSeconds } from "../units";
import { clipTimeMap, readVocalEdit, samplePath, vocalReadOnlyReason, writeVocalEdit } from "../warp";
import { createPianoRowLayout } from "../pianoRowLayout";
import PianoKeys, { isBlackKey } from "./PianoKeys";
import ParameterControl from "./ParameterControl";
import ScrubValue from "./ScrubValue";
import { single } from "../lists";
import UiIcon from "./UiIcon";

type Invoke = <T>(command: string, args?: Record<string, unknown>) => Promise<T>;

export interface VocalEditorProps {
  /** The clip's audio expression, such as `trim(vocal(file("take.wav"), tune: 1), 2, 6)`. */
  audio: string;
  /** Receives the rewritten audio expression after every edit. */
  onChange: (nextAudio: string) => void;
  /** Called before an edit that is one undo step by itself, such as a key
   *  press or a button. */
  onBeginEdit?: () => void;
  /** Open and close one undo step around a pointer gesture, from press to
   *  release, so a drag undoes as one step even when it pauses. */
  onOpenUndoStep?: () => void;
  onCloseUndoStep?: () => void;
  onClose?: () => void;
  /** The backend call. Tests pass a fake. */
  invoke?: Invoke;
  title?: string;
  /** Seconds from the start of the clip where playback is, or null. */
  playheadSeconds?: number | null;
  /** Milliseconds to wait after an edit before asking the backend again. */
  requestDelayMs?: number;
  /** Receives a click on the ruler, in seconds from the start of the clip. */
  onSeekSeconds?: (seconds: number) => void;
}

const KEY_WIDTH = 64;
const ROW_HEIGHT = 16;
const RULER_HEIGHT = 22;
const LANE_HEIGHT = 84;
const LANE_PAD = 8;
const MIN_PPS = 4;
const MAX_PPS = 1600;
const DRAG_THRESHOLD = 3;
/** Width of the grab zone at each end of a block, in pixels. */
const EDGE_GRAB = 5;
/** How long the pitch readout stays after a key press moves a block. */
const NUDGE_READOUT_MS = 1500;

const GRID_HINT = "Click the ruler to play from there · drag a note to set its pitch, Alt for cents · drag an edge to move it"
  + " · S or ⌘/Ctrl-click to split at the pointer · double-click to reset · arrows move a semitone, Alt 10 cents, Shift-Alt 1 cent";
const CURVE_HINT = "Drag the pitch line up or down to bend it there, Shift for whole semitones · drag a dot to move it"
  + " · double-click or Delete removes a dot · N for notes";
const LANE_HINT = "Click to add a point · double-click or Delete to remove";

/** Value range, step and unit of each take control that changes over time. */
const CURVE_CONTROLS: Record<CurveField, { label: string; min: number; max: number; step: number; unit?: string }> = {
  transpose: { label: "Transpose", min: -24, max: 24, step: 0.1, unit: "st" },
  formant: { label: "Formant", min: -12, max: 12, step: 0.1, unit: "st" },
  gender: { label: "Gender", min: -1, max: 1, step: 0.01 },
  breath: { label: "Breath", min: 0, max: 1, step: 0.01 },
  tension: { label: "Tension", min: -1, max: 1, step: 0.01 },
};

/** An SVG path through the pitches of the frames between `from` and `to`
 *  seconds. An unvoiced frame breaks the line. When the zoom puts several
 *  frames on one pixel, each group of frames becomes one averaged point, so
 *  the path has about one point per pixel however long the take is. */
function pitchPath(values: readonly (number | null)[], hop: number, from: number, to: number, pps: number, y: (pitch: number) => number): string {
  if (values.length === 0 || hop <= 0 || pps <= 0) return "";
  const stride = Math.max(1, Math.floor(1 / (pps * hop)));
  const first = Math.max(0, Math.floor(from / hop / stride) * stride);
  const last = Math.min(values.length - 1, Math.ceil(to / hop));
  const parts: string[] = [];
  let open = false;
  for (let i = first; i <= last; i += stride) {
    let sum = 0;
    let count = 0;
    let broken = false;
    for (let j = i; j < Math.min(i + stride, values.length); j++) {
      const value = values[j];
      if (value == null) {
        broken = true;
        break;
      }
      sum += value;
      count++;
    }
    if (broken || count === 0) {
      open = false;
      continue;
    }
    const x = (i + (count - 1) / 2) * hop * pps;
    parts.push(`${open ? "L" : "M"}${x.toFixed(1)} ${y(sum / count).toFixed(1)}`);
    open = true;
  }
  return parts.join(" ");
}

/** The pitch range that shows where every note of `view` was sung and where
 *  it sounds, with some room around it. A take moved an octave up therefore
 *  shows its sung line an octave below its blocks. */
function fitRange(view: VocalView): { min: number; max: number } | null {
  let lo = Infinity;
  let hi = -Infinity;
  for (const note of view.notes) {
    lo = Math.min(lo, note.sung, note.target);
    hi = Math.max(hi, note.sung, note.target);
  }
  if (!Number.isFinite(lo)) {
    for (const pitch of [...view.sung, ...view.target]) {
      if (pitch == null) continue;
      lo = Math.min(lo, pitch);
      hi = Math.max(hi, pitch);
    }
  }
  if (!Number.isFinite(lo)) return null;
  return { min: Math.max(0, Math.floor(lo) - 4), max: Math.min(127, Math.ceil(hi) + 4) };
}

/** Seconds between two ruler labels, so labels stay at least 64 px apart. */
function rulerStep(pps: number): number {
  return [0.1, 0.25, 0.5, 1, 2, 5, 10, 15, 30, 60].find((step) => step * pps >= 64) ?? 120;
}

const noteKey = (note: VocalViewNote) => `${note.start}:${note.end}`;

/** True for a path that starts at the top of the disk, on macOS, Linux or
 *  Windows. */
const isFullPath = (path: string) => path.startsWith("/") || /^[A-Za-z]:[\\/]/.test(path) || path.startsWith("\\\\");

/** The error line for a failed `vocal_view` call. It says which file, and
 *  what to do when the file is missing. */
export function takeErrorMessage(path: string, failure: unknown): string {
  const detail = failure instanceof Error ? failure.message : String(failure);
  if (/no such file|os error 2|cannot find/i.test(detail)) {
    return isFullPath(path)
      ? `Could not find the file "${path}".`
      : `Could not find the file "${path}". Give the clip the full path to the file.`;
  }
  if (/unsupported format/i.test(detail)) {
    return `Could not read the file "${path}" because it is not a WAV, MP3, FLAC or AIFF file.`;
  }
  if (/invalid format/i.test(detail)) {
    return `Could not read the file "${path}". It looks like a damaged audio file.`;
  }
  return `Could not read the file "${path}". The error was: ${detail}`;
}
const isTyping = (target: EventTarget | null) =>
  !!(target as Element | null)?.closest?.("input, textarea, select, [contenteditable='true']");

export default function VocalEditor(props: VocalEditorProps): JSX.Element {
  const invoke: Invoke = (command, args) => (props.invoke ?? tauriInvoke)(command, args);

  // ── The edit ───────────────────────────────────────────────────────────────
  const parsedEdit = createMemo(() => readVocalEdit(props.audio));
  const readOnly = () => parsedEdit() === null;
  /** Why the clip is read-only, as a sentence. */
  const readOnlyReason = () => vocalReadOnlyReason(props.audio) ?? "This vocal edit was written in source. Change it in the source editor.";
  const path = createMemo(() => samplePath(props.audio));
  const [edit, setEdit] = createSignal<VocalEdit>(untrack(parsedEdit) ?? defaultVocalEdit());
  // When the clip's text changes from outside (undo, another clip), the edit
  // follows it. Edits made here already match the text they produce.
  createEffect(on(parsedEdit, (next) => { if (next) setEdit(next); }, { defer: true }));
  const key = createMemo(() => {
    const text = readOnly() ? null : edit().key;
    return text ? parseKey(text) : null;
  });

  function emit(next: VocalEdit) {
    if (readOnly()) return;
    setEdit(next);
    props.onChange(writeVocalEdit(props.audio, next));
  }
  /** An edit that is one undo step by itself. */
  function commit(next: VocalEdit) {
    if (readOnly()) return;
    props.onBeginEdit?.();
    emit(next);
  }

  // One pointer gesture is one undo step, from press to release. A drag on
  // the grid or a lane closes its step after its last change. A control in
  // the panel closes its step when the pointer is let go anywhere.
  let gestureStepOpen = false;
  function openGestureStep() {
    closeGestureStep();
    gestureStepOpen = true;
    if (props.onOpenUndoStep) props.onOpenUndoStep();
    else props.onBeginEdit?.();
  }
  function closeGestureStep() {
    if (!gestureStepOpen) return;
    gestureStepOpen = false;
    window.removeEventListener("pointerup", closeGestureStep, true);
    window.removeEventListener("pointercancel", closeGestureStep, true);
    window.removeEventListener("blur", closeGestureStep);
    props.onCloseUndoStep?.();
  }
  /** Open a step that closes when the pointer is let go anywhere. */
  function openStepUntilRelease() {
    openGestureStep();
    window.addEventListener("pointerup", closeGestureStep, true);
    window.addEventListener("pointercancel", closeGestureStep, true);
    window.addEventListener("blur", closeGestureStep);
  }
  onCleanup(closeGestureStep);

  // ── The backend view ───────────────────────────────────────────────────────
  const [view, setView] = createSignal<VocalView | null>(null);
  /** The request the last reply answers, in the form of `requestKey`. */
  const [viewKey, setViewKey] = createSignal<string | null>(null);
  /** The bend curve the last reply was planned with. Its target line holds it. */
  const [viewBend, setViewBend] = createSignal<Curve>([]);
  const [error, setError] = createSignal<string | null>(null);
  const [range, setRange] = createSignal<{ min: number; max: number } | null>(null);
  let generation = 0;
  let timer: ReturnType<typeof setTimeout> | undefined;
  let lastPath: string | null | undefined;
  let fitTime = true;

  function request(file: string | null, sent: VocalEdit | null, immediate: boolean) {
    clearTimeout(timer);
    const run = () => {
      const id = ++generation;
      if (!file) {
        setError("This clip has no audio file.");
        return;
      }
      invoke<VocalView>("vocal_view", { path: file, edit: sent }).then(
        (reply) => {
          // When a newer request was sent, this reply is stale.
          if (id !== generation) return;
          setError(null);
          setView(reply);
          setViewBend(sent?.bend ?? []);
          setViewKey(JSON.stringify([file, sent]));
          const fit = fitRange(reply);
          if (fit) setRange((current) => current ? { min: Math.min(current.min, fit.min), max: Math.max(current.max, fit.max) } : fit);
          if (fitTime && reply.duration > 0) {
            fitTime = false;
            setPps(Math.max(40, Math.min(240, viewportWidth() / reply.duration)));
          }
        },
        (failure: unknown) => {
          if (id !== generation) return;
          setError(takeErrorMessage(file, failure));
        },
      );
    };
    if (immediate) run();
    else timer = setTimeout(run, props.requestDelayMs ?? 120);
  }
  const requestKey = createMemo(() => JSON.stringify([path(), readOnly() ? null : edit()]));
  createEffect(on(requestKey, () => {
    const file = path();
    const opened = file !== lastPath;
    if (opened) {
      // Another take: start over with its own view, range and zoom.
      lastPath = file;
      setView(null);
      setError(null);
      setRange(null);
      setSelectedTime(null);
      fitTime = true;
    }
    request(file, readOnly() ? null : untrack(edit), opened);
  }));
  onCleanup(() => {
    clearTimeout(timer);
    generation++;
  });

  // ── Geometry ───────────────────────────────────────────────────────────────
  const [pps, setPps] = createSignal(120);
  const [scrollLeft, setScrollLeft] = createSignal(0);
  const [viewportWidth, setViewportWidth] = createSignal(1200);
  const notes = () => view()?.notes ?? [];
  const noteEditOf = (note: VocalViewNote) => {
    const index = findNoteEdit(edit(), note);
    return edit().notes[index] ?? null;
  };
  /** What the engine adds to the `NoteEdit` pitch of `note` under `current`. */
  const soundingShift = (current: VocalEdit, note: VocalViewNote): SoundingShift => ({
    key: current.key ? parseKey(current.key) : null,
    harmony: current.harmony,
    transpose: curveValueAt(current.transpose, (note.start + note.end) / 2),
  });
  /** True once the reply for the edit on screen has arrived. */
  const replyIsCurrent = () => viewKey() === requestKey();
  /** Where a note set by hand to `handPitch` sounds. Once the reply for the
   *  edit has arrived, it is the reply's target, whatever was written: the
   *  engine may have held it. Until then the engine's rules give a guess, so
   *  the block does not jump while the reply is on its way. */
  const handSoundingPitch = (note: VocalViewNote, handPitch: number) =>
    replyIsCurrent() ? note.target : holdToShiftLimit(soundingPitch(handPitch, soundingShift(edit(), note)), note.sung);
  /** The rows always include every block set by hand, at the pitch it sounds,
   *  with two rows of room. */
  const handPitches = createMemo(() => notes().flatMap((note) => {
    const pitch = readOnly() ? null : noteEditOf(note)?.pitch ?? null;
    return pitch === null ? [] : [handSoundingPitch(note, pitch)];
  }));
  const minPitch = () => Math.max(0, Math.min(range()?.min ?? 48, ...handPitches().map((pitch) => Math.floor(pitch) - 2)));
  const maxPitch = () => Math.min(127, Math.max(range()?.max ?? 72, ...handPitches().map((pitch) => Math.ceil(pitch) + 2)));
  const rowLayout = createMemo(() => createPianoRowLayout({
    minPitch: minPitch(), maxPitch: maxPitch(), rowHeight: ROW_HEIGHT, expandedPitch: null, expandedHeight: ROW_HEIGHT,
  }));
  /** Y of the centre of a pitch, with fractions, in grid space. */
  const pitchY = (pitch: number) => (maxPitch() - pitch + 0.5) * ROW_HEIGHT;
  const duration = () => view()?.duration ?? 0;
  /** How clip time maps to the time of the take, or null when the wrappers
   *  are not ones the editor can follow. The ruler then does not seek and no
   *  playhead is drawn. */
  const timeMap = createMemo(() => clipTimeMap(props.audio, duration()));
  const contentWidth = () => Math.max(duration() * pps(), 1);
  const pitches = createMemo(() => {
    const out: number[] = [];
    for (let p = maxPitch(); p >= minPitch(); p--) out.push(p);
    return out;
  });
  let gridScroll: HTMLDivElement | undefined;
  let laneScroll: HTMLDivElement | undefined;
  onMount(() => {
    if (!gridScroll) return;
    const measure = () => { if (gridScroll && gridScroll.clientWidth > 0) setViewportWidth(gridScroll.clientWidth - KEY_WIDTH); };
    measure();
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(measure);
    observer.observe(gridScroll);
    onCleanup(() => observer.disconnect());
  });
  const visibleFrom = () => Math.max(0, scrollLeft() / pps() - 1);
  const visibleTo = () => (scrollLeft() + viewportWidth()) / pps() + 1;
  const sungPath = createMemo(() => {
    const current = view();
    return current ? pitchPath(current.sung, current.hop, visibleFrom(), visibleTo(), pps(), pitchY) : "";
  });
  const targetPath = createMemo(() => {
    const current = view();
    return current ? pitchPath(current.target, current.hop, visibleFrom(), visibleTo(), pps(), pitchY) : "";
  });
  const ticks = createMemo(() => {
    const step = rulerStep(pps());
    const out: number[] = [];
    const first = Math.floor(visibleFrom() / step) * step;
    for (let t = Math.max(0, first); t <= Math.min(duration(), visibleTo()); t += step) out.push(Number(t.toFixed(3)));
    return out;
  });
  function zoomBy(factor: number, anchorX = viewportWidth() / 2) {
    const before = pps();
    const next = Math.max(MIN_PPS, Math.min(MAX_PPS, before * factor));
    if (next === before) return;
    const anchorTime = (scrollLeft() + anchorX) / before;
    setPps(next);
    if (gridScroll) {
      gridScroll.scrollLeft = Math.max(0, anchorTime * next - anchorX);
      onGridScroll();
    }
  }
  function zoomToFit() {
    if (duration() > 0) setPps(Math.max(MIN_PPS, Math.min(MAX_PPS, viewportWidth() / duration())));
  }
  function onGridScroll() {
    if (!gridScroll) return;
    setScrollLeft(gridScroll.scrollLeft);
    if (laneScroll) laneScroll.scrollLeft = gridScroll.scrollLeft;
  }
  function onGridWheel(event: WheelEvent) {
    if (!(event.ctrlKey || event.metaKey)) return;
    event.preventDefault();
    const rect = gridScroll?.getBoundingClientRect();
    zoomBy(Math.exp(-event.deltaY * 0.004), rect ? event.clientX - rect.left - KEY_WIDTH : undefined);
  }

  /** The file time under the pointer while the ruler is dragged, or null. */
  const [rulerDragTime, setRulerDragTime] = createSignal<number | null>(null);
  let stopRulerDrag: (() => void) | undefined;
  onCleanup(() => stopRulerDrag?.());
  /** Seconds from the start of the file where playback is, or null. While the
   *  ruler is dragged, the line follows the pointer. */
  const playheadTime = () => {
    const dragged = rulerDragTime();
    if (dragged !== null) return dragged;
    const seconds = props.playheadSeconds;
    const map = timeMap();
    return seconds == null || !map ? null : map.toFile(seconds);
  };

  /** A click on the ruler plays from that time. A drag moves the line with
   *  the pointer and plays from where it is let go. */
  function onRulerPointerDown(event: PointerEvent) {
    const map = timeMap();
    if (event.button !== 0 || !props.onSeekSeconds || !map) return;
    event.preventDefault();
    stopRulerDrag?.();
    const ruler = event.currentTarget as HTMLElement;
    const owner = ruler.ownerDocument.defaultView ?? window;
    const fileTime = (pointer: PointerEvent) =>
      Math.max(0, Math.min(duration(), (pointer.clientX - ruler.getBoundingClientRect().left) / pps()));
    const seek = (time: number) => props.onSeekSeconds?.(Math.max(0, Math.min(map.length, map.toClip(time))));
    seek(fileTime(event));
    const move = (next: PointerEvent) => { if (next.pointerId === event.pointerId) setRulerDragTime(fileTime(next)); };
    const up = (next: PointerEvent) => {
      if (next.pointerId !== event.pointerId) return;
      stop();
      const dragged = rulerDragTime();
      setRulerDragTime(null);
      if (dragged !== null) seek(dragged);
    };
    const stop = () => {
      owner.removeEventListener("pointermove", move);
      owner.removeEventListener("pointerup", up);
      owner.removeEventListener("pointercancel", cancel);
      stopRulerDrag = undefined;
    };
    const cancel = () => { stop(); setRulerDragTime(null); };
    owner.addEventListener("pointermove", move);
    owner.addEventListener("pointerup", up);
    owner.addEventListener("pointercancel", cancel);
    stopRulerDrag = cancel;
  }

  // ── Notes ──────────────────────────────────────────────────────────────────
  const [selectedTime, setSelectedTime] = createSignal<number | null>(null);
  const selectedNote = createMemo(() => {
    const time = selectedTime();
    return time === null ? null : notes().find((note) => note.start <= time && time < note.end) ?? null;
  });
  const select = (note: VocalViewNote | null) => setSelectedTime(note ? (note.start + note.end) / 2 : null);
  const isEdited = (note: VocalViewNote) => (readOnly() ? note.edited : noteEditOf(note) !== null);

  type BlockDrag = { key: string; pointerId: number; startY: number; origin: number; pitch: number; moved: boolean };
  const [blockDrag, setBlockDrag] = createSignal<BlockDrag | null>(null);
  /** The sounding pitch a block shows: the live drag, then where the pitch set
   *  by hand sounds, then the target of the last reply. */
  const shownPitch = (note: VocalViewNote) => {
    const drag = blockDrag();
    if (drag && drag.key === noteKey(note) && drag.moved) return drag.pitch;
    const handPitch = readOnly() ? null : noteEditOf(note)?.pitch ?? null;
    return handPitch === null ? note.target : handSoundingPitch(note, handPitch);
  };
  /** Set the note so it sounds at `sounding`. The `NoteEdit` holds the pitch
   *  before harmony and transpose, so the block lands where it was dropped
   *  once the backend replies. */
  const setSoundingPitch = (current: VocalEdit, note: VocalViewNote, sounding: number) =>
    setNotePitch(current, note, pitchToWrite(holdToShiftLimit(sounding, note.sung), soundingShift(current, note)));
  const clampPitch = (pitch: number) => Math.max(minPitch(), Math.min(maxPitch(), pitch));

  type EdgeDrag = { key: string; edge: "start" | "end"; pointerId: number; startX: number; origin: number; time: number; moved: boolean };
  const [edgeDrag, setEdgeDrag] = createSignal<EdgeDrag | null>(null);
  /** The edge drag of `note` once the pointer has moved, or null. */
  const movedEdge = (note: VocalViewNote) => {
    const drag = edgeDrag();
    return drag && drag.moved && drag.key === noteKey(note) ? drag : null;
  };
  /** Where a block starts and ends, with the live edge drag. */
  const shownStart = (note: VocalViewNote) => {
    const drag = movedEdge(note);
    return drag?.edge === "start" ? drag.time : note.start;
  };
  const shownEnd = (note: VocalViewNote) => {
    const drag = movedEdge(note);
    return drag?.edge === "end" ? drag.time : note.end;
  };

  let gridArea: HTMLDivElement | undefined;
  /** Seconds from the start of the file under the pointer. */
  const pointerTime = (event: MouseEvent) => (event.clientX - (gridArea?.getBoundingClientRect().left ?? 0)) / pps();
  /** The block under the pointer and the time there, for the S key. */
  const [hoverPoint, setHoverPoint] = createSignal<{ key: string; time: number } | null>(null);

  /** The block that was just moved from the keyboard. Its readout shows for a
   *  moment after the key press. */
  const [nudgedKey, setNudgedKey] = createSignal<string | null>(null);
  let nudgeTimer: ReturnType<typeof setTimeout> | undefined;
  onCleanup(() => clearTimeout(nudgeTimer));

  let stopBlockDrag: (() => void) | undefined;
  onCleanup(() => stopBlockDrag?.());
  /** Follow the pointer that went down on a block until it is released.
   *  Escape, a cancelled pointer or leaving the window stop the drag. */
  function followBlockPointer(event: PointerEvent, move: (next: PointerEvent) => void, finish: () => void, stop: () => void) {
    openGestureStep();
    const owner = (event.currentTarget as HTMLElement).ownerDocument.defaultView ?? window;
    const onMove = (next: PointerEvent) => { if (next.pointerId === event.pointerId) move(next); };
    const onUp = (next: PointerEvent) => {
      if (next.pointerId !== event.pointerId) return;
      cleanup();
      finish();
      closeGestureStep();
    };
    const cancel = () => { cleanup(); stop(); closeGestureStep(); };
    const cleanup = () => {
      owner.removeEventListener("pointermove", onMove);
      owner.removeEventListener("pointerup", onUp);
      owner.removeEventListener("pointercancel", cancel);
      owner.removeEventListener("blur", cancel);
      stopBlockDrag = undefined;
    };
    stopBlockDrag = cancel;
    owner.addEventListener("pointermove", onMove);
    owner.addEventListener("pointerup", onUp);
    owner.addEventListener("pointercancel", cancel);
    owner.addEventListener("blur", cancel);
  }

  function onBlockPointerDown(event: PointerEvent, note: VocalViewNote) {
    event.stopPropagation();
    select(note);
    if (readOnly() || event.button !== 0) return;
    event.preventDefault();
    stopBlockDrag?.();
    if (event.metaKey || event.ctrlKey) {
      splitAt(note, pointerTime(event));
      return;
    }
    const edge = (event.target as Element).closest?.("[data-note-edge]")?.getAttribute("data-note-edge");
    if (edge === "start" || edge === "end") startEdgeDrag(event, note, edge);
    else startPitchDrag(event, note);
  }

  function startPitchDrag(event: PointerEvent, note: VocalViewNote) {
    const origin = shownPitch(note);
    setBlockDrag({ key: noteKey(note), pointerId: event.pointerId, startY: event.clientY, origin, pitch: origin, moved: false });
    followBlockPointer(event, (next) => {
      const drag = blockDrag();
      if (!drag) return;
      const dy = next.clientY - drag.startY;
      if (!drag.moved && Math.abs(dy) < DRAG_THRESHOLD) return;
      const raw = drag.origin - dy / ROW_HEIGHT;
      // While Alt is held the pitch moves freely in cents. Otherwise it snaps
      // to the key, or to semitones without a key.
      const pitch = clampPitch(holdToShiftLimit(next.altKey ? Math.round(raw * 100) / 100 : snapToKey(raw, key()), note.sung));
      setBlockDrag({ ...drag, pitch, moved: true });
    }, () => {
      const drag = blockDrag();
      setBlockDrag(null);
      if (drag?.moved && drag.pitch !== drag.origin) emit(setSoundingPitch(edit(), note, drag.pitch));
    }, () => setBlockDrag(null));
  }

  /** Drag one end of a block in time. The note stays at least
   *  `MIN_NOTE_SECONDS` long and inside the take. */
  function startEdgeDrag(event: PointerEvent, note: VocalViewNote, edge: "start" | "end") {
    const origin = edge === "start" ? note.start : note.end;
    setEdgeDrag({ key: noteKey(note), edge, pointerId: event.pointerId, startX: event.clientX, origin, time: origin, moved: false });
    followBlockPointer(event, (next) => {
      const drag = edgeDrag();
      if (!drag) return;
      const dx = next.clientX - drag.startX;
      if (!drag.moved && Math.abs(dx) < DRAG_THRESHOLD) return;
      const raw = Math.round((drag.origin + dx / pps()) * 1000) / 1000;
      const time = edge === "start"
        ? Math.max(0, Math.min(note.end - MIN_NOTE_SECONDS, raw))
        : Math.min(duration(), Math.max(note.start + MIN_NOTE_SECONDS, raw));
      setEdgeDrag({ ...drag, time, moved: true });
    }, () => {
      const drag = edgeDrag();
      setEdgeDrag(null);
      if (!drag?.moved || drag.time === drag.origin) return;
      emit(setNoteTimes(edit(), note, edge === "start" ? drag.time : note.start, edge === "end" ? drag.time : note.end));
    }, () => setEdgeDrag(null));
  }

  function nudgeSelected(semitones: number) {
    const note = selectedNote();
    if (!note) return;
    commit(setSoundingPitch(edit(), note, Math.max(0, Math.min(127, holdToShiftLimit(shownPitch(note) + semitones, note.sung)))));
    setNudgedKey(noteKey(note));
    clearTimeout(nudgeTimer);
    nudgeTimer = setTimeout(() => setNudgedKey(null), NUDGE_READOUT_MS);
  }

  /** Split `note` at `time`. A time too near either end changes nothing and
   *  makes no undo step. */
  function splitAt(note: VocalViewNote, time: number) {
    const next = splitNote(edit(), note, time);
    if (next !== edit()) commit(next);
  }

  function splitSelected(time: number) {
    const note = selectedNote();
    if (note) splitAt(note, time);
  }

  function onKeyDown(event: KeyboardEvent) {
    if (modalDialogOpen()) return;
    if (event.defaultPrevented || isTyping(event.target)) return;
    if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      // The innermost thing closes first: a drag, then the selection, then
      // the editor.
      if (blockDrag() || edgeDrag() || bendDrag()) stopBlockDrag?.();
      else if (laneDrag()) stopLaneDrag?.();
      else if (selectedTime() !== null) select(null);
      else props.onClose?.();
      return;
    }
    if (readOnly() || event.metaKey || event.ctrlKey) return;
    if (!event.altKey && (event.key === "n" || event.key === "N" || event.key === "c" || event.key === "C")) {
      event.preventDefault();
      setTool(event.key.toLowerCase() === "c" ? "curve" : "notes");
      return;
    }
    if (event.key === "s" || event.key === "S") {
      const point = hoverPoint();
      const note = point && notes().find((candidate) => noteKey(candidate) === point.key);
      if (!note) return;
      event.preventDefault();
      splitAt(note, point.time);
      return;
    }
    if (!selectedNote()) return;
    if (event.key === "ArrowUp" || event.key === "ArrowDown") {
      event.preventDefault();
      // A semitone, 10 cents with Alt, 1 cent with Shift and Alt.
      const step = event.altKey ? (event.shiftKey ? 0.01 : 0.1) : 1;
      nudgeSelected((event.key === "ArrowUp" ? 1 : -1) * step);
    } else if (event.key === "Delete" || event.key === "Backspace") {
      event.preventDefault();
      commit(clearNote(edit(), selectedNote()!));
    }
  }
  onMount(() => {
    window.addEventListener("keydown", onKeyDown);
    onCleanup(() => window.removeEventListener("keydown", onKeyDown));
  });

  // ── Curve tool ─────────────────────────────────────────────────────────────
  /** "notes" drags the blocks. "curve" drags the pitch line itself. */
  const [tool, setTool] = createSignal<"notes" | "curve">("notes");
  const curveTool = () => tool() === "curve" && !readOnly();

  type BendDrag = { pointerId: number; startX: number; startY: number; index: number; curve: Curve; startTime: number; startValue: number; movesInTime: boolean; moved: boolean };
  const [bendDrag, setBendDrag] = createSignal<BendDrag | null>(null);
  /** The bend as it is drawn: the live drag, or the edit. */
  const shownBend = () => bendDrag()?.curve ?? edit().bend;

  /** The pitch of the target line at `time`, as the line is drawn now. The
   *  last reply gives the line. A bend changed since then moves it by the
   *  difference. Null when the take has no voiced frame. */
  function linePitchAt(time: number): number | null {
    const current = view();
    if (!current || current.hop <= 0 || current.target.length === 0) return null;
    const at = Math.max(0, Math.min(current.target.length - 1, Math.round(time / current.hop)));
    let pitch: number | null = null;
    for (let distance = 0; distance < current.target.length && pitch === null; distance++) {
      pitch = current.target[at - distance] ?? current.target[at + distance] ?? null;
    }
    return pitch === null ? null : pitch - curveValueAt(viewBend(), time) + curveValueAt(shownBend(), time);
  }

  /** Grab the pitch line. A press in the grid adds a bend point at that time,
   *  with anchors, and the drag moves its value. A press on a dot moves that
   *  point in time and value. Movement is in cents. Shift snaps the bend to
   *  whole semitones. The edit is written as the drag goes, so the target line
   *  follows, and the whole drag is one undo step. */
  function startBendDrag(event: PointerEvent, index: number | null) {
    if (readOnly() || event.button !== 0) return;
    event.preventDefault();
    event.stopPropagation();
    stopBlockDrag?.();
    const before = edit().bend;
    const grabbed = index === null
      ? addBendPoint(before, Math.max(0, Math.min(duration(), pointerTime(event))))
      : { curve: before, index };
    const grabbedPoint = grabbed.curve[grabbed.index];
    if (!grabbedPoint) return;
    const [startTime, startValue] = grabbedPoint;
    setBendDrag({ pointerId: event.pointerId, startX: event.clientX, startY: event.clientY, index: grabbed.index, curve: grabbed.curve,
      startTime, startValue, movesInTime: index !== null, moved: false });
    let began = false;
    followBlockPointer(event, (next) => {
      const drag = bendDrag();
      if (!drag) return;
      const dx = next.clientX - drag.startX;
      const dy = next.clientY - drag.startY;
      if (!drag.moved && Math.hypot(dx, dy) < DRAG_THRESHOLD) return;
      const raw = drag.startValue - dy / ROW_HEIGHT;
      const value = next.shiftKey ? Math.round(raw) : Math.round(raw * 100) / 100;
      const time = drag.movesInTime ? drag.startTime + dx / pps() : drag.startTime;
      const curve = moveBendPoint(grabbed.curve, drag.index, time, value);
      setBendDrag({ ...drag, curve, moved: true });
      began = true;
      emit({ ...edit(), bend: curve });
    }, () => {
      const drag = bendDrag();
      setBendDrag(null);
      if (drag?.moved) emit({ ...edit(), bend: pruneCurve(drag.curve) });
    }, () => {
      setBendDrag(null);
      if (began) emit({ ...edit(), bend: before });
    });
  }

  function removeBend(index: number) {
    commit({ ...edit(), bend: removeBendPoint(edit().bend, index) });
  }

  /** A bend in cents with its sign, such as "+35 ct". */
  const formatBend = (semitones: number) => formatCents(semitones * 100);

  // ── Take controls ──────────────────────────────────────────────────────────
  const detectedKey = () => {
    const text = view()?.key;
    return text && parseKey(text) ? text : null;
  };
  const sameKey = (a: string | null, b: string | null) => {
    const left = a ? parseKey(a) : null;
    const right = b ? parseKey(b) : null;
    return left?.root === right?.root && left?.scale === right?.scale;
  };
  const curveConstant = (curve: Curve) => single(curve)?.[1] ?? 0;
  const setField = <F extends keyof VocalEdit>(field: F, value: VocalEdit[F]) => emit({ ...edit(), [field]: value });
  /** When the take is not tuned yet, tune it fully, so a voice change starting
   *  point does the whole job in one click. An edit with no key gets the
   *  detected key. A key the user chose stays. */
  const tunedHard = (current: VocalEdit): VocalEdit =>
    current.tune === 0 ? { ...current, tune: 1, key: current.key ?? detectedKey() } : current;
  const startingPoints: Array<{ label: string; title: string; apply: (current: VocalEdit) => VocalEdit }> = [
    { label: "Natural", title: "Gentle correction to the detected key", apply: (current) => ({ ...current, key: detectedKey() ?? current.key, tune: 0.8 }) },
    { label: "Hard tune", title: "Notes jump straight to pitch with no vibrato", apply: (current) => ({ ...current, tune: 1, glide: 0, vibrato: 0, drift: 0 }) },
    { label: "Deeper voice", title: "A darker, deeper voice at the same pitch", apply: (current) => ({ ...current, gender: constantCurve(-0.5) }) },
    { label: "Lighter voice", title: "A lighter, brighter voice at the same pitch", apply: (current) => ({ ...current, gender: constantCurve(0.5) }) },
    { label: "Female lead", title: "An octave up with a lighter, airier voice, tuned to the key", apply: (current) => ({
      ...tunedHard(current), transpose: constantCurve(12), gender: constantCurve(0.9), breath: constantCurve(0.12),
    }) },
    { label: "Male lead", title: "An octave down with a deeper voice, tuned to the key", apply: (current) => ({
      ...tunedHard(current), transpose: constantCurve(-12), gender: constantCurve(-0.9),
    }) },
    { label: "Reset", title: "Back to the take as it was sung", apply: () => defaultVocalEdit() },
  ];

  // ── Lanes ──────────────────────────────────────────────────────────────────
  const [lane, setLane] = createSignal<CurveField>("formant");
  /** The hint line lists the gestures of the grid or of the lane, whichever
   *  the pointer went over last. */
  const [hintArea, setHintArea] = createSignal<"grid" | "lane">("grid");
  type LaneDrag = { field: CurveField; curve: Curve; index: number; pointerId: number };
  const [laneDrag, setLaneDrag] = createSignal<LaneDrag | null>(null);
  const laneCurve = () => {
    const drag = laneDrag();
    return drag && drag.field === lane() ? drag.curve : edit()[lane()];
  };
  const laneRange = () => CURVE_CONTROLS[lane()];
  const laneY = (value: number) => {
    const { min, max } = laneRange();
    const fraction = (value - min) / (max - min || 1);
    return LANE_PAD + (1 - Math.max(0, Math.min(1, fraction))) * (LANE_HEIGHT - 2 * LANE_PAD);
  };
  const laneValue = (y: number) => {
    const { min, max } = laneRange();
    const fraction = 1 - (y - LANE_PAD) / (LANE_HEIGHT - 2 * LANE_PAD);
    return Math.round((min + Math.max(0, Math.min(1, fraction)) * (max - min)) * 100) / 100;
  };
  const laneTime = (x: number) => Math.round(Math.max(0, Math.min(duration() || Infinity, x / pps())) * 1000) / 1000;
  const lanePolyline = () => {
    const curve = laneCurve();
    const end = contentWidth();
    const first = curve[0], last = curve[curve.length - 1];
    if (curve.length < 2 || !first || !last) return `0,${laneY(curveConstant(curve))} ${end},${laneY(curveConstant(curve))}`;
    const points = curve.map(([time, value]) => `${time * pps()},${laneY(value)}`);
    return [`0,${laneY(first[1])}`, ...points, `${end},${laneY(last[1])}`].join(" ");
  };

  let stopLaneDrag: (() => void) | undefined;
  onCleanup(() => stopLaneDrag?.());
  function onLanePointerDown(event: PointerEvent) {
    if (event.button !== 0 || readOnly()) return;
    event.preventDefault();
    event.stopPropagation();
    stopLaneDrag?.();
    const svg = event.currentTarget as SVGSVGElement;
    const owner = svg.ownerDocument.defaultView ?? window;
    const local = (pointer: PointerEvent) => {
      const rect = svg.getBoundingClientRect();
      return { x: pointer.clientX - rect.left, y: pointer.clientY - rect.top };
    };
    const field = lane();
    const pointIndex = (event.target as Element).closest?.("[data-lane-point]")?.getAttribute("data-lane-point");
    openGestureStep();
    let curve = edit()[field];
    let index: number;
    if (pointIndex != null && curve.length >= 2) {
      index = Number(pointIndex);
    } else {
      // A lane with fewer than two points holds one value. When the user
      // places the first point, that value stays at the start, so the change
      // begins where the user clicked.
      const { x, y } = local(event);
      const time = laneTime(x);
      const start: Curve = curve.length < 2 && time > 0 ? [[0, curveConstant(curve)]] : curve.length < 2 ? [] : curve;
      curve = addCurvePoint(start, time, laneValue(y));
      index = curve.findIndex(([t]) => t === roundVocal(time));
      emit({ ...edit(), [field]: curve });
    }
    const base = curve;
    setLaneDrag({ field, curve: base, index, pointerId: event.pointerId });
    const move = (next: PointerEvent) => {
      const drag = laneDrag();
      if (!drag || next.pointerId !== drag.pointerId) return;
      const { x, y } = local(next);
      const moved = moveCurvePoint(base, index, laneTime(x), laneValue(y));
      setLaneDrag({ ...drag, curve: moved.curve, index: moved.index });
    };
    const finish = (next: PointerEvent) => {
      const drag = laneDrag();
      if (!drag || next.pointerId !== drag.pointerId) return;
      cleanup();
      setLaneDrag(null);
      if (drag.curve !== base) emit({ ...edit(), [field]: drag.curve });
      closeGestureStep();
    };
    const cancel = () => { cleanup(); setLaneDrag(null); closeGestureStep(); };
    const cleanup = () => {
      owner.removeEventListener("pointermove", move);
      owner.removeEventListener("pointerup", finish);
      owner.removeEventListener("pointercancel", cancel);
      owner.removeEventListener("blur", cancel);
      stopLaneDrag = undefined;
    };
    stopLaneDrag = cancel;
    owner.addEventListener("pointermove", move);
    owner.addEventListener("pointerup", finish);
    owner.addEventListener("pointercancel", cancel);
    owner.addEventListener("blur", cancel);
  }
  function deleteLanePoint(index: number) {
    const field = lane();
    commit({ ...edit(), [field]: deleteCurvePoint(edit()[field], index) });
  }

  // ── View ───────────────────────────────────────────────────────────────────
  const fileName = () => path()?.split(/[\\/]/).pop() ?? "";
  /** The parts of the take outside the clip, shaded on the grid. */
  const trimShade = () => {
    const map = timeMap();
    if (!map) return [];
    const ends = [map.toFile(0), map.toFile(map.length)];
    return [
      { from: 0, to: Math.min(...ends) },
      { from: Math.max(...ends), to: duration() },
    ].filter((band) => band.to > band.from + 1e-9);
  };
  const beginOnInteraction = {
    onPointerDown: () => openStepUntilRelease(),
    onKeyDown: (event: KeyboardEvent) => { if (event.key !== "Tab") props.onBeginEdit?.(); },
  };

  return (
    <div class="absolute inset-0 z-50 flex flex-col bg-(--color-bg)" role="dialog" aria-label="Vocal editor">
      <header class="flex h-9 shrink-0 items-center gap-2 border-b border-(--color-border-strong) bg-(--color-surface) px-3">
        <UiIcon name="audio" size={15} class="text-(--color-accent-bright)" />
        <h2 class="truncate text-sm font-semibold">{props.title ?? "Vocal"}</h2>
        <span class="truncate font-mono text-[10px] text-(--color-text-muted)" title={path() ?? undefined}>{fileName()}</span>
        <div class="ml-2 flex items-center rounded border border-(--color-border) p-0.5" role="group" aria-label="Tool">
          <button class="toggle rounded px-2 py-0.5 text-[11px]"
            aria-pressed={tool() === "notes"} title="Notes: drag the blocks to set their pitch · N" onClick={() => setTool("notes")}>Notes</button>
          <button class="toggle rounded px-2 py-0.5 text-[11px]"
            aria-pressed={tool() === "curve"} disabled={readOnly()} title="Curve: drag the pitch line to bend it · C" onClick={() => setTool("curve")}>Curve</button>
        </div>
        <div class="ml-auto flex items-center gap-1">
          <button class="icon-button" aria-label="Zoom out" title="Zoom out · ⌘/Ctrl-scroll" onClick={() => zoomBy(1 / 1.5)}><UiIcon name="zoomOut" size={14} /></button>
          <button class="icon-button" aria-label="Zoom in" title="Zoom in · ⌘/Ctrl-scroll" onClick={() => zoomBy(1.5)}><UiIcon name="zoomIn" size={14} /></button>
          <button class="icon-button" aria-label="Show the whole take" title="Show the whole take" onClick={zoomToFit}><UiIcon name="fit" size={14} /></button>
          <Show when={props.onClose}>
            <button class="icon-button" aria-label="Close vocal editor" title="Close · Esc" onClick={() => props.onClose?.()}><UiIcon name="close" size={15} /></button>
          </Show>
        </div>
      </header>

      <div class="flex min-h-0 flex-1">
        <div class="flex min-w-0 flex-1 flex-col">
          <div class="relative min-h-0 flex-1">
            <div ref={gridScroll} class="absolute inset-0 overflow-auto" onScroll={onGridScroll} onWheel={onGridWheel}>
              <div class="relative flex" style={{ width: `${KEY_WIDTH + contentWidth()}px` }}>
                <div class="sticky left-0 z-20 flex flex-col">
                  <div class="sticky top-0 z-10 shrink-0 border-b border-r border-(--color-border-strong) bg-(--color-surface)" style={{ height: `${RULER_HEIGHT}px`, width: `${KEY_WIDTH}px` }} />
                  <PianoKeys
                    minPitch={minPitch()}
                    maxPitch={maxPitch()}
                    rowHeight={ROW_HEIGHT}
                    heightForPitch={rowLayout().heightForPitch}
                    width={KEY_WIDTH}
                    highlightedPitch={(() => {
                      const drag = blockDrag();
                      return drag?.moved ? Math.round(drag.pitch) : null;
                    })()}
                    scaleRootPc={key()?.root ?? null}
                    inScale={key() ? (pitch) => keyContains(key()!, pitch) : undefined}
                  />
                </div>
                <div class="relative" style={{ width: `${contentWidth()}px` }}>
                  <div data-vocal-ruler class="sticky top-0 z-10 border-b border-(--color-border) bg-(--color-surface)" classList={{ "cursor-pointer": !!timeMap() }} style={{ height: `${RULER_HEIGHT}px` }}
                    title={timeMap() ? "Click to play from here. Drag to choose the spot first." : "The editor cannot follow the timing of this clip, so a click here does not play from a spot."}
                    onPointerDown={onRulerPointerDown}>
                    <For each={ticks()}>
                      {(time) => (
                        <span class="absolute top-0 h-full border-l border-(--color-border-strong) pl-1 pt-1 font-mono text-[10px] leading-none text-(--color-text-muted)" style={{ left: `${time * pps()}px` }}>
                          {time < 60 ? formatSeconds(time) : `${Math.floor(time / 60)}:${String(Math.round(time % 60)).padStart(2, "0")}`}
                        </span>
                      )}
                    </For>
                  </div>
                  <div
                    ref={gridArea}
                    data-vocal-grid
                    class="relative select-none"
                    classList={{ "cursor-ns-resize": curveTool() }}
                    style={{ height: `${rowLayout().totalHeight}px` }}
                    onPointerDown={(event) => { if (curveTool()) startBendDrag(event, null); else select(null); }}
                    onPointerEnter={() => setHintArea("grid")}
                  >
                    <For each={pitches()}>
                      {(pitch) => {
                        const isRoot = () => key() !== null && ((pitch % 12) + 12) % 12 === key()!.root;
                        const inKey = () => key() === null || keyContains(key()!, pitch);
                        return (
                          <div
                            class="pointer-events-none absolute left-0 right-0"
                            classList={{
                              "bg-(--color-accent)/[0.1]": isRoot(),
                              "bg-(--color-roll-in-scale)": key() !== null && inKey() && !isRoot(),
                              "bg-(--color-roll-out-of-scale)": !inKey(),
                              "bg-(--color-roll-black-key)": key() === null && isBlackKey(pitch),
                              "border-b border-(--color-border)/60": pitch % 12 === 0,
                              "border-b border-(--color-border)/15": pitch % 12 !== 0,
                            }}
                            style={{ top: `${rowLayout().pitchToY(pitch)}px`, height: `${ROW_HEIGHT}px` }}
                          />
                        );
                      }}
                    </For>
                    <For each={ticks()}>
                      {(time) => <div class="pointer-events-none absolute bottom-0 top-0 w-px bg-(--color-border)" style={{ left: `${time * pps()}px` }} />}
                    </For>
                    <For each={trimShade()}>
                      {(band) => (
                        <div class="pointer-events-none absolute bottom-0 top-0 bg-(--color-scrim)" title="Outside this clip"
                          style={{ left: `${band.from * pps()}px`, width: `${(band.to - band.from) * pps()}px` }} />
                      )}
                    </For>

                    <svg class="pointer-events-none absolute left-0 top-0" width={contentWidth()} height={rowLayout().totalHeight} aria-hidden="true">
                      <path data-sung-line d={sungPath()} fill="none" stroke="var(--color-text-muted)" stroke-width="1" stroke-linejoin="round" />
                      <path data-target-line d={targetPath()} fill="none" stroke="var(--color-accent-bright)" stroke-width="2" stroke-linejoin="round" stroke-linecap="round" />
                    </svg>

                    <For each={notes()}>
                      {(note) => {
                        const pitch = () => shownPitch(note);
                        const selected = () => selectedNote() === note;
                        const dragging = () => blockDrag()?.key === noteKey(note) && blockDrag()!.moved;
                        const start = () => shownStart(note);
                        const width = () => Math.max(3, (shownEnd(note) - start()) * pps());
                        const edgeWidth = () => Math.min(EDGE_GRAB, width() / 3);
                        /** The text next to a block while it moves: the time of
                         *  a dragged edge, or the pitch while it is dragged or
                         *  moved from the keyboard. */
                        const readout = () => {
                          const edge = movedEdge(note);
                          if (edge) return { text: formatSeconds(edge.time, 3), time: edge.time };
                          if (dragging() || nudgedKey() === noteKey(note)) return { text: formatPitch(pitch(), true), time: start() };
                          return null;
                        };
                        return (
                          <>
                            <Show when={Math.abs(note.sung - pitch()) > 0.03}>
                              <div data-sung-marker class="pointer-events-none absolute border-t border-dotted border-(--color-text-dim)"
                                title={`Sung at ${formatPitch(note.sung)}`}
                                style={{ left: `${start() * pps()}px`, width: `${width()}px`, top: `${pitchY(note.sung)}px` }} />
                            </Show>
                            <div
                              data-vocal-note
                              data-edited={isEdited(note) ? "true" : "false"}
                              role="button"
                              tabIndex={0}
                              aria-pressed={selected()}
                              aria-disabled={readOnly() ? "true" : undefined}
                              aria-label={`${formatPitch(pitch())} at ${formatSeconds(note.start)}${isEdited(note) ? ", set by hand" : ""}`}
                              title={readOnly() ? formatPitch(pitch()) : `${formatPitch(pitch())} · drag to set the pitch · Alt for cents · S to split at the pointer · double-click to reset`}
                              class="absolute flex items-center overflow-hidden rounded-sm px-1 font-mono text-[10px] leading-none outline-none focus-visible:outline-2 focus-visible:outline-offset-1 focus-visible:outline-(--color-text)"
                              classList={{
                                "cursor-ns-resize": !readOnly(),
                                "border border-(--color-accent-bright) bg-(--color-accent)/75 text-(--color-on-accent)": isEdited(note),
                                "border border-dashed border-(--color-text-muted) bg-(--color-selected) text-(--color-text-dim)": !isEdited(note),
                                "ring-2 ring-(--color-accent-bright) z-10": selected(),
                                "z-20 shadow-lg": dragging(),
                                "pointer-events-none opacity-35": curveTool(),
                              }}
                              style={{
                                left: `${start() * pps()}px`,
                                width: `${width()}px`,
                                top: `${pitchY(pitch()) - (ROW_HEIGHT - 2) / 2}px`,
                                height: `${ROW_HEIGHT - 2}px`,
                              }}
                              onPointerDown={(event) => onBlockPointerDown(event, note)}
                              onPointerMove={(event) => setHoverPoint({ key: noteKey(note), time: pointerTime(event) })}
                              onPointerLeave={() => setHoverPoint(null)}
                              onDblClick={(event) => {
                                event.stopPropagation();
                                if (!readOnly()) commit(clearNote(edit(), note));
                              }}
                              onFocus={() => { if (!selected()) select(note); }}
                            >
                              <Show when={isEdited(note)}>
                                <span aria-hidden="true" class="mr-0.5 inline-block size-1.5 shrink-0 rotate-45 bg-(--color-on-accent)" />
                              </Show>
                              <Show when={width() > 34}><span class="truncate">{formatPitch(pitch())}</span></Show>
                              <Show when={!readOnly()}>
                                <div data-note-edge="start" aria-hidden="true" class="absolute inset-y-0 left-0 cursor-ew-resize"
                                  style={{ width: `${edgeWidth()}px` }} />
                                <div data-note-edge="end" aria-hidden="true" class="absolute inset-y-0 right-0 cursor-ew-resize"
                                  style={{ width: `${edgeWidth()}px` }} />
                              </Show>
                            </div>
                            <Show when={readout()}>
                              {(shown) => (
                                <div data-drag-label class="pointer-events-none absolute z-30 whitespace-nowrap rounded bg-(--color-surface) px-1.5 py-0.5 font-mono text-[10px] text-(--color-text) shadow"
                                  style={{ left: `${shown().time * pps()}px`, top: `${pitchY(pitch()) - ROW_HEIGHT - 10}px` }}>
                                  {shown().text}
                                </div>
                              )}
                            </Show>
                          </>
                        );
                      }}
                    </For>

                    <For each={shownBend()}>
                      {(point, index) => {
                        const pitch = () => linePitchAt(point[0]);
                        return (
                          <Show when={pitch() !== null}>
                            <div data-bend-point={index()} role="button" tabIndex={curveTool() ? 0 : -1}
                              aria-label={`Bend ${formatBend(point[1])} at ${formatSeconds(point[0], 3)}. Delete removes it.`}
                              title={curveTool() ? "Drag to move this bend · double-click or Delete removes it" : undefined}
                              class="absolute z-30 size-2.5 -translate-x-1/2 -translate-y-1/2 rounded-full border border-(--color-bg) bg-(--color-accent-bright) outline-none focus-visible:ring-2 focus-visible:ring-(--color-text)"
                              classList={{ "pointer-events-none opacity-50": !curveTool(), "cursor-grab": curveTool() }}
                              style={{ left: `${point[0] * pps()}px`, top: `${pitchY(pitch()!)}px` }}
                              onPointerDown={(event) => startBendDrag(event, index())}
                              onDblClick={(event) => { event.stopPropagation(); removeBend(index()); }}
                              onKeyDown={(event) => {
                                if (event.key !== "Delete" && event.key !== "Backspace") return;
                                event.preventDefault();
                                event.stopPropagation();
                                removeBend(index());
                              }} />
                          </Show>
                        );
                      }}
                    </For>
                    <Show when={bendDrag()?.moved ? bendDrag() : null}>
                      {(drag) => (
                        <Show when={drag().curve[drag().index]}>
                          {(point) => (
                            <div data-bend-readout class="pointer-events-none absolute z-40 whitespace-nowrap rounded bg-(--color-surface) px-1.5 py-0.5 font-mono text-[10px] text-(--color-text) shadow"
                              style={{ left: `${point()[0] * pps() + 8}px`, top: `${pitchY(linePitchAt(point()[0]) ?? maxPitch()) - ROW_HEIGHT - 10}px` }}>
                              {formatBend(point()[1])} at {formatSeconds(point()[0], 3)}
                            </div>
                          )}
                        </Show>
                      )}
                    </Show>

                    <Show when={playheadTime() !== null && playheadTime()! >= 0 && playheadTime()! <= duration()}>
                      <div data-vocal-playhead class="pointer-events-none absolute bottom-0 top-0 z-20 w-px bg-(--color-play)" style={{ left: `${playheadTime()! * pps()}px` }} />
                    </Show>
                  </div>
                </div>
              </div>
            </div>
            <Show when={!view() && !error()}>
              <p class="pointer-events-none absolute inset-0 grid place-items-center text-xs text-(--color-text-muted)">Listening to the take…</p>
            </Show>
            <Show when={error()}>
              <p role="alert" class="absolute left-1/2 top-10 z-30 -translate-x-1/2 rounded border border-(--color-record)/50 bg-(--color-surface) px-3 py-1.5 text-xs text-(--color-text)">
                {error()}
              </p>
            </Show>
          </div>

          <Show when={!readOnly()}>
            <div class="shrink-0 border-t border-(--color-border-strong) bg-(--color-surface)">
              <div class="flex items-center gap-1 px-2 py-1" role="group" aria-label="Lane">
                <For each={CURVE_FIELDS}>
                  {(field) => (
                    <button class="toggle rounded px-2 py-0.5 text-[10px]"
                      aria-pressed={lane() === field}
                      onClick={() => setLane(field)}>
                      {CURVE_CONTROLS[field].label}
                      <Show when={edit()[field].length >= 2}><span aria-hidden="true"> ·</span><span class="sr-only"> (changes over time)</span></Show>
                    </button>
                  )}
                </For>
                <span data-hint class="ml-auto min-w-0 text-right text-[10px] text-(--color-text-muted)">{hintArea() === "lane" ? LANE_HINT : curveTool() ? CURVE_HINT : GRID_HINT}</span>
              </div>
              <div class="flex">
                <div class="shrink-0 border-r border-(--color-border-strong)" style={{ width: `${KEY_WIDTH}px` }} />
                <div ref={laneScroll} class="min-w-0 flex-1 overflow-hidden" onPointerEnter={() => setHintArea("lane")}>
                  <svg
                    data-lane={lane()}
                    aria-label={`${CURVE_CONTROLS[lane()].label} over time`}
                    class="block cursor-crosshair touch-none"
                    width={contentWidth()}
                    height={LANE_HEIGHT}
                    onPointerDown={onLanePointerDown}
                  >
                    <rect x="0" y="0" width="100%" height="100%" fill="var(--color-roll-out-of-scale)" />
                    <line x1="0" x2="100%" y1={laneY(0)} y2={laneY(0)} stroke="var(--color-border)" stroke-dasharray="2 4" />
                    <polyline points={lanePolyline()} fill="none" stroke="var(--color-accent-bright)" stroke-width="1.5"
                      stroke-dasharray={laneCurve().length < 2 ? "4 3" : undefined} opacity={laneCurve().length < 2 ? 0.6 : 0.95} />
                    <Show when={laneCurve().length >= 2}>
                      <For each={laneCurve()}>
                        {(point, index) => (
                          <circle
                            data-lane-point={index()}
                            tabIndex={0}
                            role="button"
                            aria-label={`${CURVE_CONTROLS[lane()].label} ${point[1]} at ${point[0]} s. Delete removes it.`}
                            cx={point[0] * pps()}
                            cy={laneY(point[1])}
                            r="4.5"
                            fill="var(--color-accent-bright)"
                            stroke="var(--color-bg)"
                            stroke-width="1.25"
                            class="cursor-grab focus:outline-none focus:stroke-(--color-text) focus:stroke-2"
                            onDblClick={(event) => { event.stopPropagation(); deleteLanePoint(index()); }}
                            onKeyDown={(event) => {
                              if (event.key !== "Delete" && event.key !== "Backspace") return;
                              event.preventDefault();
                              event.stopPropagation();
                              deleteLanePoint(index());
                            }}
                          />
                        )}
                      </For>
                    </Show>
                  </svg>
                </div>
              </div>
            </div>
          </Show>
        </div>

        <aside class="flex w-72 shrink-0 flex-col gap-4 overflow-y-auto border-l border-(--color-border-strong) bg-(--color-surface) p-3" aria-label="Vocal settings">
          <Show when={!readOnly()} fallback={
            <p data-read-only-reason class="text-xs text-(--color-text-dim)">{readOnlyReason()}</p>
          }>
            <Show when={selectedNote()}>
              {(note) => {
                const noteEdit = () => noteEditOf(note());
                const playhead = () => playheadTime();
                const canSplitAtPlayhead = () => {
                  const time = playhead();
                  return time !== null && time - note().start >= MIN_NOTE_SECONDS && note().end - time >= MIN_NOTE_SECONDS;
                };
                return (
                  <section class="flex flex-col gap-2" aria-label="Selected note">
                    <div class="flex items-center gap-2" onPointerDown={() => openStepUntilRelease()}>
                      <h3 class="text-[11px] font-semibold uppercase tracking-wider text-(--color-text-muted)">Note</h3>
                      <ScrubValue
                        label="Note pitch"
                        value={shownPitch(note())}
                        min={0}
                        max={127}
                        step={0.01}
                        format={(value) => formatPitch(value, true)}
                        onBegin={() => props.onBeginEdit?.()}
                        onChange={(value) => emit(setSoundingPitch(edit(), note(), value))}
                      />
                      <span class="ml-auto text-[10px] text-(--color-text-muted)">{isEdited(note()) ? "Set by hand" : "Automatic"}</span>
                    </div>
                    <div class="flex flex-col gap-1.5" {...beginOnInteraction}>
                      <ParameterControl label="Note vibrato" value={noteEdit()?.vibrato ?? edit().vibrato} min={0} max={2} step={0.01}
                        onInput={(value) => emit(setNoteVibrato(edit(), note(), value))}
                        onReset={() => commit(setNoteVibrato(edit(), note(), null))} />
                      <ParameterControl label="Note drift" value={noteEdit()?.drift ?? edit().drift} min={0} max={2} step={0.01}
                        onInput={(value) => emit(setNoteDrift(edit(), note(), value))}
                        onReset={() => commit(setNoteDrift(edit(), note(), null))} />
                    </div>
                    <div class="flex flex-wrap gap-1">
                      <button class="chip-button hover:chip-button-hover px-2 text-[11px]" disabled={!canSplitAtPlayhead()}
                        title={canSplitAtPlayhead() ? "Split this note where playback is" : "Move playback inside this note to split there"}
                        onClick={() => { const time = playhead(); if (time !== null) splitSelected(time); }}>Split at playhead</button>
                      <button class="chip-button hover:chip-button-hover px-2 text-[11px]" onClick={() => splitSelected((note().start + note().end) / 2)}>Split in half</button>
                      <button class="chip-button hover:chip-button-hover px-2 text-[11px]" disabled={!isEdited(note())} onClick={() => commit(clearNote(edit(), note()))}>Reset note</button>
                    </div>
                  </section>
                );
              }}
            </Show>

            <section class="flex flex-col gap-2" aria-label="Starting points">
              <h3 class="text-[11px] font-semibold uppercase tracking-wider text-(--color-text-muted)">Start from</h3>
              <div class="flex flex-wrap gap-1">
                <For each={startingPoints}>
                  {(point) => (
                    <button class="chip-button hover:chip-button-hover px-2 text-[11px]" title={point.title}
                      onClick={() => commit(point.apply(edit()))}>{point.label}</button>
                  )}
                </For>
              </div>
            </section>

            <section class="flex flex-col gap-2" aria-label="Take">
              <h3 class="text-[11px] font-semibold uppercase tracking-wider text-(--color-text-muted)">Take</h3>
              <div class="grid grid-cols-[5rem_1fr_1fr] items-center gap-2 font-mono text-[10px] text-(--color-text-muted)">
                <span>Key</span>
                <select aria-label="Key root" class="rounded border border-(--color-border) bg-(--color-bg) px-1 py-1 text-(--color-text) outline-none focus:border-(--color-accent)"
                  value={key() ? String(key()!.root) : "any"}
                  onChange={(event) => {
                    const value = event.currentTarget.value;
                    commit({ ...edit(), key: value === "any" ? null : formatKey(Number(value), key()?.scale ?? "major") });
                  }}>
                  <option value="any">Any</option>
                  <For each={KEY_ROOTS}>{(root, index) => <option value={String(index())}>{root}</option>}</For>
                </select>
                <select aria-label="Scale" class="rounded border border-(--color-border) bg-(--color-bg) px-1 py-1 text-(--color-text) outline-none focus:border-(--color-accent) disabled:opacity-40"
                  disabled={!key()}
                  value={key()?.scale ?? "major"}
                  onChange={(event) => { const current = key(); if (current) commit({ ...edit(), key: formatKey(current.root, event.currentTarget.value) }); }}>
                  <For each={KEY_SCALES}>{(scale) => <option value={scale.name}>{scale.name}</option>}</For>
                </select>
              </div>
              <Show when={detectedKey() && !sameKey(detectedKey(), edit().key)}>
                <button class="chip-button hover:chip-button-hover self-start px-2 text-[11px]" title="The key the take seems to be in"
                  onClick={() => commit({ ...edit(), key: detectedKey() })}>Use {detectedKey()}</button>
              </Show>
              <div class="flex flex-col gap-1.5" {...beginOnInteraction}>
                <ParameterControl label="Tune" value={edit().tune} min={0} max={1} step={0.01}
                  onInput={(value) => setField("tune", value)} onReset={() => commit({ ...edit(), tune: 0 })} />
                <ParameterControl label="Glide" value={Math.round(edit().glide * 1000)} min={0} max={500} step={5} unit="ms"
                  onInput={(value) => setField("glide", roundVocal(value / 1000))} onReset={() => commit({ ...edit(), glide: 0.04 })} />
                <ParameterControl label="Vibrato" value={edit().vibrato} min={0} max={2} step={0.01}
                  onInput={(value) => setField("vibrato", value)} onReset={() => commit({ ...edit(), vibrato: 1 })} />
                <ParameterControl label="Drift" value={edit().drift} min={0} max={2} step={0.01}
                  onInput={(value) => setField("drift", value)} onReset={() => commit({ ...edit(), drift: 1 })} />
                <ParameterControl label="Harmony" value={edit().harmony} min={-7} max={7} step={1} unit="steps"
                  onInput={(value) => setField("harmony", Math.round(value))} onReset={() => commit({ ...edit(), harmony: 0 })} />
                <For each={CURVE_FIELDS}>
                  {(field) => (
                    <Show when={edit()[field].length < 2} fallback={
                      <div class="grid grid-cols-[5rem_1fr] items-center gap-2 font-mono text-[10px] text-(--color-text-muted)">
                        <span>{CURVE_CONTROLS[field].label}</span>
                        <button class="justify-self-start rounded px-1.5 py-0.5 text-left text-(--color-text-dim) hover:bg-(--color-hover) hover:text-(--color-text)"
                          onClick={() => setLane(field)}>Changes over time · show lane</button>
                      </div>
                    }>
                      <ParameterControl label={CURVE_CONTROLS[field].label} value={curveConstant(edit()[field])}
                        min={CURVE_CONTROLS[field].min} max={CURVE_CONTROLS[field].max} step={CURVE_CONTROLS[field].step} unit={CURVE_CONTROLS[field].unit}
                        onInput={(value) => setField(field, constantCurve(value))} onReset={() => commit({ ...edit(), [field]: [] })} />
                    </Show>
                  )}
                </For>
              </div>
            </section>
          </Show>
        </aside>
      </div>
    </div>
  );
}
