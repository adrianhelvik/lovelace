import { For, Show, createMemo, createSignal, type JSX } from "solid-js";
import type { Clip as ClipModel, AudioPeaks } from "../types";
import { MIN_CLIP_BARS } from "../snap";
import { isCopyDrag, isMacPlatform, resizedClipLength, trimmedClipStart } from "../clipDrag";
import { PRESET_NAME_MIME } from "../presets";
import { identifyChord } from "../chords";
import { sliceWindow } from "../waveform";
import UiIcon from "./UiIcon";
import { formatBars, formatBeats, formatGainDb, formatSemitones } from "../units";

const RESIZE_HANDLE_PX = 6;
/** Narrower clips hide the hover toolbar. The right-click menu has the same
 *  actions. */
const TOOLBAR_MIN_WIDTH_PX = 112;

interface Props {
  clip: ClipModel;
  beatsPerBar: number;
  pixelsPerBeat: number;
  trackHeight: number;
  trackColor: string;
  selected?: boolean;
  /** Another arrangement instance of the phrase currently focused on canvas. */
  phraseSibling?: boolean;
  /** Number of placements backed by this phrase across the song. */
  phraseUseCount?: number;
  /** When the parent track is locked, the clip can still be selected and
   *  context-menu'd, but no move / resize is allowed (no drag, no edge-grab). */
  locked?: boolean;
  /** Snap granularity in bars (0 = off) for resizing. Move snapping is done by
   *  the app (so a multi-clip drag stays in lockstep). */
  snapBars: number;
  /** Live move offset (in bars) of the in-progress arrangement drag, or `null`
   *  when no drag is active. Selected clips render shifted by this amount; the
   *  commit happens once on pointer-up so the session isn't churned mid-drag
   *  (which would tear down this element via `<For>` reconciliation). */
  dragDeltaBars?: number | null;
  /** Vertical offset (px) from this clip's lane to the lane it will land on
   *  in the in-progress drag, or `null` when no drag is active. Selected clips
   *  render shifted by it. */
  dragOffsetYPx?: number | null;
  /** Longest length (bars) a right-edge resize may reach: for an audio clip,
   *  what remains of its source. Absent means no limit. */
  maxLengthBars?: number;
  /** Earliest start (bars) a left-edge trim may reach: for an audio clip, the
   *  start of its source. Absent means bar 0. */
  minStartBars?: number;
  /** Length change (bars) of a group resize another selected clip is
   *  dragging, or `null` when none is live. The clip previews it. */
  groupResizeDeltaBars?: number | null;
  /** Reports the length change of a live right-edge resize, `null` when it
   *  ends, so the other selected clips can preview it. */
  onResizePreview?: (deltaBars: number | null) => void;
  /** Open one undo step when a resize starts and close it when it ends, so
   *  the gesture undoes as one step. */
  onOpenUndoStep?: () => void;
  onCloseUndoStep?: () => void;
  /** Click. `additive` (shift-click) toggles this clip in/out of the
   *  selection without starting a drag. */
  onSelect?: (additive: boolean) => void;
  onOpen?: () => void;
  onToggleMute?: () => void;
  onToggleLoop?: () => void;
  /** Detach this linked placement into an independently editable phrase. */
  onMakeUnique?: () => void;
  /** Right-click on the clip body — opens a context menu. */
  onContextMenu?: (e: MouseEvent) => void;
  /** A move drag began on this clip. `copy` is true when the copy key
   *  (Cmd on a Mac, Ctrl elsewhere) was held. */
  onMoveStart?: (anchorClipId: number, copy?: boolean) => void;
  /** Move-drag progress: `dxBars` is the *unsnapped* delta from drag start.
   *  `freeMove` is true when the user holds Alt to bypass snap-to-grid.
   *  `clientY` is the pointer's position, which App resolves to a lane. */
  onMoveMove?: (anchorClipId: number, dxBars: number, freeMove: boolean, clientY: number) => void;
  /** The move drag ended — commit whatever `dragDeltaBars` settled on. */
  onMoveEnd?: () => void;
  /** Commit a new clip length (right-edge resize ends — single setSession). */
  onResize?: (clipId: number, newLengthBars: number) => void;
  /** Commit a new clip start (left-edge resize ends — trims/extends from the
   *  left; the right edge stays put). */
  onResizeLeft?: (clipId: number, newStartBars: number) => void;
  /** Browser-sidebar dropped a pattern JSON on this clip. App resolves the
   *  resize confirmation. */
  onDropPattern?: (clipId: number, patternJson: string) => void;
  /** Assign a dropped shared/global sound directly to this placement. */
  onDropInstrument?: (instrument: { expression: string; name?: string }) => void;
  /** When true, the playhead is currently inside this clip's bar range — the
   *  clip glows with an accent ring so the user can see which clip is
   *  actually sounding right now. Cosmetic. */
  live?: boolean;
  /** Per-bucket peak envelope (0..1) when the parent track is a sample
   *  instrument. When set, Clip renders a waveform thumbnail in place of
   *  the note-preview rectangles (matches Ableton/Bitwig sample-clip
   *  display). A stereo source (`right` set) draws two mirrored lanes (L on
   *  top, R on bottom); mono draws a single combined lane. Length doesn't
   *  have to match anything — it's stretched to fit the clip width. */
  samplePeaks?: AudioPeaks;
  /** For a trimmed audio clip, the fraction [start, end] (0..1) of the source
   *  waveform the clip retains. When set, only that slice of `samplePeaks` is
   *  drawn (stretched to fill the clip), so a trimmed clip shows just its kept
   *  material. Absent → the whole `samplePeaks` array is drawn. */
  sampleWindow?: { start: number; end: number };
}

type DragState =
  | null
  | { kind: "move" }
  | { kind: "resize" }
  | { kind: "resizeLeft"; originStart: number };

export default function Clip(props: Props): JSX.Element {
  // Live resize deltas (bars) while a resize drag is in progress; null when
  // idle. Right-edge changes the length; left-edge changes the start (the right
  // edge holds, so length follows). Only one is ever non-null.
  const [resizeDeltaBars, setResizeDeltaBars] = createSignal<number | null>(null);
  const [leftDeltaBars, setLeftDeltaBars] = createSignal<number | null>(null);

  const color = () => props.clip.color ?? props.trackColor;
  const contentColor = () => `color-mix(in srgb, ${color()} 78%, white)`;
  const empty = () => !props.clip.audio && !hasWaveform() && props.clip.notes.length === 0;
  const controlsClass = () => props.selected
    ? "opacity-100"
    : "opacity-0 group-hover/clip:opacity-100 group-focus-within/clip:opacity-100";

  const rightEdgeBars = () => props.clip.start_bars + props.clip.length_bars;
  /** Where the clip currently *renders* its start — snapped/clamped while a
   *  left-edge drag is live. */
  const displayStartBars = () => {
    const ld = leftDeltaBars();
    if (ld === null) return props.clip.start_bars;
    return trimmedClipStart({
      rawStartBars: props.clip.start_bars + ld,
      endBars: rightEdgeBars(),
      snapBars: props.snapBars,
      free: altHeld,
      minStartBars: props.minStartBars,
    });
  };
  const displayLengthBars = () => {
    const rd = resizeDeltaBars();
    if (rd !== null) return resizedLength(rd);
    if (leftDeltaBars() !== null) return rightEdgeBars() - displayStartBars();
    const group = props.groupResizeDeltaBars;
    if (group != null) return Math.max(MIN_CLIP_BARS, props.clip.length_bars + group);
    return props.clip.length_bars;
  };
  /** The length a right-edge drag of `deltaBars` gives. Preview and commit
   *  both use it. */
  const resizedLength = (deltaBars: number) => resizedClipLength({
    startBars: props.clip.start_bars,
    rawEndBars: rightEdgeBars() + deltaBars,
    snapBars: props.snapBars,
    free: altHeld,
    maxBars: props.maxLengthBars,
  });
  const baseLeftPx = () => displayStartBars() * props.beatsPerBar * props.pixelsPerBeat;
  const widthPx = () => displayLengthBars() * props.beatsPerBar * props.pixelsPerBeat;
  // Each edge handle takes at most a third of the clip, so a narrow clip keeps
  // its middle free to grab for a move.
  const handlePx = () => Math.min(RESIZE_HANDLE_PX, widthPx() / 3);
  const showToolbar = () => widthPx() >= TOOLBAR_MIN_WIDTH_PX;
  // Selected clips follow the arrangement's live drag delta.
  const moveOffsetPx = () =>
    props.selected && props.dragDeltaBars != null
      ? props.dragDeltaBars * props.beatsPerBar * props.pixelsPerBeat
      : 0;
  const moveOffsetYPx = () =>
    props.selected && props.dragOffsetYPx != null ? props.dragOffsetYPx : 0;

  const [dragState, setDragState] = createSignal<DragState>(null);
  let pointerStartX = 0;

  const noteRange = createMemo(() => {
    if (props.clip.notes.length === 0) return { min: 60, max: 72 };
    const pitches = props.clip.notes.map((n) => n.pitch);
    const min = Math.min(...pitches);
    const max = Math.max(...pitches);
    const padding = Math.max(2, Math.ceil((max - min) * 0.1));
    return { min: min - padding, max: max + padding };
  });

  const totalBeats = () => displayLengthBars() * props.beatsPerBar;
  // Fade regions as a fraction of the clip width (clamped so they never
  // overflow). Drawn as a darkening wedge from each edge.
  const fadeInFrac = () =>
    Math.max(0, Math.min(1, (props.clip.fade_in_beats ?? 0) / Math.max(1e-9, totalBeats())));
  const fadeOutFrac = () =>
    Math.max(0, Math.min(1, (props.clip.fade_out_beats ?? 0) / Math.max(1e-9, totalBeats())));
  // If the clip has no explicit name, look for a chord shape across the
  // distinct unmuted notes — handy for chord-stamping workflows so the
  // arrangement labels read "Am" instead of "3 notes". Falls back to the
  // note-count when no chord matches.
  const autoLabel = () => {
    const pitches = props.clip.notes.filter((n) => !n.muted).map((n) => n.pitch);
    if (pitches.length >= 2) {
      const chord = identifyChord(pitches);
      if (chord) return chord;
    }
    return `${props.clip.notes.length} note${props.clip.notes.length === 1 ? "" : "s"}`;
  };
  const label = () =>
    props.clip.name && props.clip.name.length > 0
      ? props.clip.name
      : autoLabel();

  // Loop period (beats), or null when the clip isn't looping or has no notes.
  // Linked phrases carry their authored period (including trailing silence).
  // Legacy clips infer the smallest whole number of bars containing all notes.
  const loopPeriodBeats = createMemo(() => {
    if (!props.clip.loop || props.clip.notes.length === 0) return null;
    const contentEnd = props.clip.notes.reduce(
      (m, n) => Math.max(m, n.start_beats + n.length_beats),
      0,
    );
    if (contentEnd <= 1e-9) return null;
    return props.clip.loop_unit_beats != null && props.clip.loop_unit_beats > 1e-9
      ? props.clip.loop_unit_beats
      : Math.max(
        props.beatsPerBar,
        Math.ceil(contentEnd / props.beatsPerBar) * props.beatsPerBar,
      );
  });
  // The loop period when it repeats inside the clip, else null.
  const loopUnitBeats = createMemo(() => {
    const unit = loopPeriodBeats();
    return unit != null && unit < totalBeats() - 1e-9 ? unit : null;
  });
  const loopLengthLabel = () => {
    const beats = loopPeriodBeats();
    return beats == null ? null : lengthInBarsOrBeats(beats, props.beatsPerBar);
  };
  const loopBoundaries = createMemo(() => {
    const unit = loopUnitBeats();
    if (unit == null) return [];
    const out: number[] = [];
    for (let b = unit; b < totalBeats() - 1e-9; b += unit) out.push(b);
    return out;
  });
  // Notes drawn in the preview — tiled when the clip loops, clamped to the slot.
  // `repeat` marks every copy after the first pass.
  const previewNotes = createMemo(() => {
    const unit = loopUnitBeats();
    if (unit == null) return props.clip.notes.map((n) => ({ ...n, repeat: false }));
    const slot = totalBeats();
    const out: (ClipModel["notes"][number] & { repeat: boolean })[] = [];
    for (let off = 0; off < slot - 1e-9; off += unit) {
      for (const n of props.clip.notes) {
        const start = off + n.start_beats;
        if (start >= slot - 1e-9) continue;
        const len = Math.min(start + n.length_beats, slot) - start;
        if (len > 1e-9) out.push({ ...n, start_beats: start, length_beats: len, repeat: off > 0 });
      }
    }
    return out;
  });

  // Is there any waveform to draw? (a non-empty left lane).
  const hasWaveform = () => {
    const p = props.samplePeaks;
    return !!p && p.left.length > 0;
  };
  // The peaks actually drawn: the whole source envelope, or — for a trimmed
  // audio clip — just the retained [start, end] slice, stretched to fill. Both
  // lanes slice identically so a stereo clip stays L/R-aligned.
  const windowPeaks = createMemo<AudioPeaks>(() => {
    const peaks = props.samplePeaks;
    if (!peaks || peaks.left.length === 0) return peaks ?? { left: [], right: null };
    return sliceWindow(peaks, props.sampleWindow);
  });

  function onBodyPointerDown(e: PointerEvent) {
    e.stopPropagation();
    if (e.button !== 0) return;
    e.preventDefault();
    if (e.shiftKey) {
      props.onSelect?.(true); // shift-click toggles selection; no drag
      return;
    }
    props.onSelect?.(false);
    if (props.locked) return; // locked tracks: select, but no drag
    pointerStartX = e.clientX;
    setDragState({ kind: "move" });
    props.onMoveStart?.(props.clip.id, isCopyDrag(e));
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
  }

  function onResizePointerDown(e: PointerEvent) {
    e.stopPropagation();
    if (e.button !== 0) return;
    if (props.locked) return; // no resize on locked tracks
    e.preventDefault();
    props.onSelect?.(false);
    props.onOpenUndoStep?.();
    pointerStartX = e.clientX;
    setDragState({ kind: "resize" });
    setResizeDeltaBars(0);
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
  }

  function onLeftResizePointerDown(e: PointerEvent) {
    e.stopPropagation();
    if (e.button !== 0) return;
    if (props.locked) return;
    e.preventDefault();
    props.onSelect?.(false);
    props.onOpenUndoStep?.();
    pointerStartX = e.clientX;
    setDragState({ kind: "resizeLeft", originStart: props.clip.start_bars });
    setLeftDeltaBars(0);
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
  }

  function onPointerMove(e: PointerEvent) {
    const d = dragState();
    if (!d) return;
    const dxBars = (e.clientX - pointerStartX) / (props.beatsPerBar * props.pixelsPerBeat);
    altHeld = e.altKey;
    if (d.kind === "move") {
      props.onMoveMove?.(props.clip.id, dxBars, e.altKey, e.clientY);
    } else if (d.kind === "resizeLeft") {
      setLeftDeltaBars(dxBars);
    } else {
      setResizeDeltaBars(dxBars);
      if (!props.clip.audio) props.onResizePreview?.(resizedLength(dxBars) - props.clip.length_bars);
    }
  }

  // Whether the most recent pointer event had Alt held — left/right resize
  // checks this in their displayLengthBars/displayStartBars to skip the snap.
  let altHeld = false;

  /** Abort whatever resize / move drag is live (used on right-click mid-drag). */
  function cancelDrag() {
    const d = dragState();
    if (!d) return;
    setDragState(null);
    if (d.kind === "move") { props.onMoveEnd?.(); return; }
    if (d.kind === "resizeLeft") setLeftDeltaBars(null);
    else { setResizeDeltaBars(null); props.onResizePreview?.(null); }
    props.onCloseUndoStep?.();
  }

  function onPointerUp() {
    const d = dragState();
    if (!d) return;
    setDragState(null);
    if (d.kind === "move") {
      props.onMoveEnd?.();
    } else if (d.kind === "resizeLeft") {
      const finalStart = displayStartBars();
      setLeftDeltaBars(null);
      if (Math.abs(finalStart - props.clip.start_bars) > 1e-9) {
        props.onResizeLeft?.(props.clip.id, finalStart);
      }
      props.onCloseUndoStep?.();
    } else {
      const finalLen = resizedLength(resizeDeltaBars() ?? 0);
      setResizeDeltaBars(null);
      props.onResizePreview?.(null);
      if (Math.abs(finalLen - props.clip.length_bars) > 1e-9) {
        props.onResize?.(props.clip.id, finalLen);
      }
      props.onCloseUndoStep?.();
    }
  }

  return (
    <div
      class="absolute top-2 bottom-2 rounded-lg overflow-hidden group/clip border transition-shadow focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-(--color-accent-bright)"
      data-clip
      data-clip-id={props.clip.id}
      role="group"
      tabIndex={0}
      aria-label={`${label()} clip${props.clip.muted ? ", muted" : ""}`}
      onKeyDown={(e) => {
        if (e.target !== e.currentTarget) return;
        if (e.key === "Enter") { e.preventDefault(); e.stopPropagation(); props.onOpen?.(); }
        if (e.key === " ") { e.preventDefault(); e.stopPropagation(); props.onSelect?.(e.shiftKey); }
      }}
      classList={{
        "cursor-grab active:cursor-grabbing": !props.locked,
        "cursor-default": !!props.locked,
        "ring-1 ring-(--color-accent-bright)":
          !!props.selected,
        "ring-1 ring-(--color-accent-bright)/70":
          !!props.live && !props.selected,
        "ring-1 ring-inset ring-(--color-sound)/70":
          !!props.phraseSibling && !props.selected && !props.live,
        "opacity-65": !!props.clip.muted,
      }}
      style={{
        left: `${baseLeftPx()}px`,
        width: `${widthPx()}px`,
        transform:
          moveOffsetPx() !== 0 || moveOffsetYPx() !== 0
            ? `translate(${moveOffsetPx()}px, ${moveOffsetYPx()}px)`
            : undefined,
        "z-index": moveOffsetYPx() !== 0 ? 20 : undefined,
        "background-color": `color-mix(in srgb, ${color()} ${props.selected ? 18 : 9}%, var(--color-panel))`,
        "border-color": `color-mix(in srgb, ${color()} ${props.selected || props.live ? 66 : 26}%, transparent)`,
        "box-shadow": props.live ? `inset 0 0 18px color-mix(in srgb, ${color()} 12%, transparent)` : undefined,
      }}
      onPointerDown={onBodyPointerDown}
      onPointerMove={onPointerMove}
      onPointerUp={onPointerUp}
      onPointerCancel={onPointerUp}
      onContextMenu={(e) => {
        // Bail out of any in-progress drag first so a right-click mid-drag
        // doesn't leave the clip (or the arrangement's drag state) stuck.
        cancelDrag();
        props.onContextMenu?.(e);
      }}
      onDblClick={(e) => {
        e.stopPropagation();
        props.onOpen?.();
      }}
      onDragOver={(e) => {
        // Accept a sidebar-pattern drop. Other drag types fall through to the
        // browser's default behaviour.
        if (e.dataTransfer?.types.includes("application/x-lovelace-pattern")) {
          e.preventDefault();
          e.dataTransfer.dropEffect = "copy";
        } else if (!props.locked && e.dataTransfer?.types.includes("application/x-lovelace-instrument")) {
          e.preventDefault();
          e.stopPropagation();
          e.dataTransfer.dropEffect = "copy";
        }
      }}
      onDrop={(e) => {
        const json = e.dataTransfer?.getData("application/x-lovelace-pattern");
        if (json) {
          e.preventDefault();
          e.stopPropagation();
          props.onDropPattern?.(props.clip.id, json);
          return;
        }
        if (props.locked) return;
        const expression = e.dataTransfer?.getData("application/x-lovelace-instrument");
        if (!expression || !props.onDropInstrument) return;
        const name = e.dataTransfer?.getData(PRESET_NAME_MIME) || undefined;
        e.preventDefault();
        e.stopPropagation();
        props.onDropInstrument({ expression, name });
      }}
      title={(() => {
        // Hover tooltip — show the clip's content summary alongside the
        // drag/resize hints. Empty clips still surface the gestures so a
        // fresh clip isn't bare on hover.
        const n = props.clip.notes.length;
        const summary = (() => {
          if (n === 0) return "(empty)";
          let lo = Infinity, hi = -Infinity;
          for (const nn of props.clip.notes) {
            lo = Math.min(lo, nn.pitch);
            hi = Math.max(hi, nn.pitch);
          }
          const NAMES = ["C","C♯","D","D♯","E","F","F♯","G","G♯","A","A♯","B"];
          const fmt = (p: number) => `${NAMES[p % 12]}${Math.floor(p / 12) - 1}`;
          return `${n} note${n === 1 ? "" : "s"} · ${fmt(lo)}–${fmt(hi)}`;
        })();
        if (props.locked) {
          const lock = props.clip.locked
            ? "Clip locked. Unlock it from the right-click menu to move or resize it."
            : "Track locked. Unlock it from the track menu to move or resize its clips.";
          return `${summary}\n${lock}\nshift-click to multi-select · double-click to edit notes`;
        }
        const copyKey = isMacPlatform() ? "⌘" : "Ctrl";
        const base = `drag to move · Alt-drag to move without snapping · ${copyKey}-drag to copy · shift-click to multi-select · drag either edge to resize · double-click to edit notes`;
        return `${summary}\n${base}`;
      })()}
    >
      <div class="absolute inset-y-2 left-0 w-0.5 rounded-r pointer-events-none" style={{ background: color() }} />
      <Show when={fadeInFrac() > 1e-4}>
        <div
          class="absolute inset-y-0 left-0 pointer-events-none"
          style={{
            width: `${fadeInFrac() * 100}%`,
            background: "linear-gradient(to right, rgba(0,0,0,0.6), rgba(0,0,0,0))",
          }}
        />
      </Show>
      <Show when={fadeOutFrac() > 1e-4}>
        <div
          class="absolute inset-y-0 right-0 pointer-events-none"
          style={{
            width: `${fadeOutFrac() * 100}%`,
            background: "linear-gradient(to left, rgba(0,0,0,0.6), rgba(0,0,0,0))",
          }}
        />
      </Show>
      <Show when={widthPx() >= 64}>
        <span
          class={`absolute bottom-1 right-2 text-[10px] font-mono leading-none text-(--color-text-muted) tabular pointer-events-none select-none ${controlsClass()}`}
          title="Clip length"
        >
          {formatBars(displayLengthBars())}
        </span>
      </Show>
      <div class="absolute top-1.5 left-2.5 right-2 flex items-center gap-1.5 text-[10px] font-medium text-(--color-text-dim) pointer-events-none"
        classList={{ "group-hover/clip:pr-17 group-focus-within/clip:pr-17": showToolbar() }}>
        <Show when={props.clip.audio || hasWaveform()}><UiIcon name="audio" size={11} /></Show>
        <span class="truncate">{empty() && !props.clip.name ? "" : label()}</span>
        <Show when={props.clip.loop}>
          <span class="flex shrink-0 items-center gap-0.5" title={loopLengthLabel() ? `Loops every ${loopLengthLabel()}` : "Loops"}>
            <UiIcon name="tile" size={10} />
            <Show when={loopLengthLabel()}>{(text) => <span class="tabular">{text()}</span>}</Show>
          </span>
        </Show>
        <Show when={props.clip.muted}><UiIcon name="mute" size={10} /></Show>
        <Show when={(props.clip.transpose ?? 0) !== 0}>
          <span
            class="shrink-0 px-1 rounded bg-(--color-badge) text-[10px] tabular leading-tight"
            title={`Clip transposed ${props.clip.transpose} semitone${Math.abs(props.clip.transpose ?? 0) === 1 ? "" : "s"}`}
          >
            {formatSemitones(props.clip.transpose ?? 0)}
          </span>
        </Show>
        <Show when={Math.abs((props.clip.gain ?? 1) - 1) > 1e-6}>
          <span
            class="shrink-0 px-1 rounded bg-(--color-badge) text-[10px] tabular leading-tight"
            title="Clip volume"
          >
            {formatGainDb(props.clip.gain ?? 1)}
          </span>
        </Show>
        <Show when={props.clip.comment && props.clip.comment.length > 0}>
          <span
            class="shrink-0 px-1 rounded bg-(--color-badge) leading-tight"
            role="img"
            aria-label="Clip comment"
            title={`Clip comment:\n${props.clip.comment}`}
          >
            <UiIcon name="comment" size={10} />
          </span>
        </Show>
        <Show when={props.locked}>
          <span
            class="shrink-0 px-1 rounded bg-(--color-badge) leading-tight"
            role="img"
            aria-label={props.clip.locked ? "Clip locked" : "Track locked"}
            title={props.clip.locked
              ? "Clip locked. It can't be moved or resized. Unlock it from the right-click menu."
              : "Track locked. Its clips can't be moved or resized. Unlock it from the track menu."}
          >
            <UiIcon name="lock" size={10} />
          </span>
        </Show>
        <Show when={props.clip.pattern_id != null}>
          <span
            class="min-w-0 shrink-[999] truncate rounded bg-(--color-badge) px-1 text-[10px] leading-tight"
            title={`Shared notes${props.phraseUseCount && props.phraseUseCount > 1 ? ` in ${props.phraseUseCount} clips` : ""}. Editing the notes changes every clip that shares them. Make variation gives this clip its own notes.`}
          >
            Shared notes{props.phraseUseCount && props.phraseUseCount > 1 ? ` · ${props.phraseUseCount}` : ""}
          </span>
        </Show>
      </div>
      <Show when={showToolbar()}>
      <div
        class={`absolute top-0.5 right-2 z-10 flex items-center gap-0.5 rounded-md bg-(--color-panel)/95 p-0.5 ${controlsClass()}`}
        onPointerDown={(e) => e.stopPropagation()}
        onDblClick={(e) => e.stopPropagation()}
      >
        <Show when={props.onOpen && !empty()}>
          <button class="flex size-5 items-center justify-center rounded text-(--color-text-dim) hover:bg-(--color-hover) hover:text-(--color-text) focus-visible:outline-1 focus-visible:outline-(--color-accent-bright)" title={props.clip.audio ? "Edit audio clip" : "Edit notes"} aria-label={props.clip.audio ? "Edit audio clip" : "Edit notes"}
            onClick={(e) => { e.stopPropagation(); props.onOpen?.(); }}><UiIcon name={props.clip.audio ? "audio" : "notes"} size={12} /></button>
        </Show>
        <Show when={props.onToggleLoop}>
          <button class="toggle flex size-5 items-center justify-center rounded"
            aria-label={props.clip.loop ? "Stop clip looping" : "Loop clip"} aria-pressed={!!props.clip.loop}
            title={props.clip.loop ? "Stop clip looping" : "Loop clip"}
            onClick={(e) => { e.stopPropagation(); props.onToggleLoop?.(); }}><UiIcon name="tile" size={12} /></button>
        </Show>
        <Show when={props.clip.pattern_id != null && props.onMakeUnique}>
          <button
            class="flex size-5 items-center justify-center rounded text-(--color-text-dim) hover:bg-(--color-hover) hover:text-(--color-text) focus-visible:outline-1 focus-visible:outline-(--color-accent-bright)"
            aria-label="Make variation"
            title="Make variation. Gives this clip its own copy of the notes."
            onClick={(e) => { e.stopPropagation(); props.onMakeUnique?.(); }}
          ><UiIcon name="branch" size={12} /></button>
        </Show>
        <Show when={props.onToggleMute}>
          <button class="toggle flex size-5 items-center justify-center rounded"
            aria-label={props.clip.muted ? "Unmute clip" : "Mute clip"} aria-pressed={!!props.clip.muted}
            title={props.clip.muted ? "Unmute clip" : "Mute clip"}
            onClick={(e) => { e.stopPropagation(); props.onToggleMute?.(); }}><UiIcon name={props.clip.muted ? "mute" : "volume"} size={12} /></button>
        </Show>
      </div>
      </Show>
      <Show when={empty() && props.onOpen}>
        <button class="absolute left-1/2 top-1/2 z-10 flex size-7 -translate-x-1/2 -translate-y-1/2 items-center justify-center rounded-full border border-dashed border-(--color-border-strong) text-(--color-text-muted) hover:border-(--color-text-dim) hover:text-(--color-text) focus-visible:outline-2 focus-visible:outline-(--color-accent-bright)"
          aria-label="Add notes to clip" title="Add notes"
          onPointerDown={(e) => e.stopPropagation()}
          onDblClick={(e) => e.stopPropagation()}
          onClick={(e) => { e.stopPropagation(); props.onOpen?.(); }}><UiIcon name="plus" size={15} /></button>
      </Show>
      <div class="absolute inset-x-2.5 bottom-2.5 top-6 pointer-events-none" style={{ color: contentColor() }}>
        <Show
          when={hasWaveform()}
          fallback={
            <svg
              class="w-full h-full block"
              viewBox={`0 0 ${totalBeats()} ${noteRange().max - noteRange().min + 1}`}
              preserveAspectRatio="none"
            >
              <For each={loopBoundaries()}>
                {(b) => (
                  <line
                    x1={b}
                    y1={0}
                    x2={b}
                    y2={noteRange().max - noteRange().min + 1}
                    stroke="rgba(255,255,255,0.35)"
                    stroke-width="0.06"
                    stroke-dasharray="0.3 0.2"
                  />
                )}
              </For>
              <For each={previewNotes()}>
                {(note) => {
                  const y = noteRange().max - note.pitch;
                  return (
                    <rect
                      x={note.start_beats}
                      y={y}
                      width={note.length_beats}
                      height={0.9}
                      fill="currentColor"
                      opacity={(note.muted ? 0.15 : 0.45 + 0.55 * note.velocity) * (note.repeat ? 0.4 : 1)}
                      rx="0.04"
                    />
                  );
                }}
              </For>
            </svg>
          }
        >
          {/* Sample waveform thumbnail — symmetric vertical bars per peak
              bucket. A mono source draws one lane mirrored about the centre; a
              stereo source draws two mirrored lanes (L on top, R on bottom),
              each about its own mid-line, so the L/R image is legible. Matches
              the convention Ableton / Bitwig / FL Studio use for audio clips. */}
          <Show
            when={windowPeaks().right}
            fallback={
              <svg
                class="w-full h-full block"
                viewBox={`0 0 ${Math.max(1, windowPeaks().left.length)} 2`}
                preserveAspectRatio="none"
              >
                <For each={windowPeaks().left}>
                  {(p, i) => (
                    <rect
                      x={i()}
                      y={1 - p}
                      width={1}
                      height={Math.max(0.02, p * 2)}
                      fill="currentColor" opacity={0.8}
                    />
                  )}
                </For>
              </svg>
            }
          >
            {(right) => (
              <svg
                class="w-full h-full block"
                // Height 4: top lane [0,2] mirrored about y=1, bottom lane [2,4]
                // mirrored about y=3, with a hairline gap at the centre (y=2).
                viewBox={`0 0 ${Math.max(1, windowPeaks().left.length)} 4`}
                preserveAspectRatio="none"
              >
                <For each={windowPeaks().left}>
                  {(p, i) => (
                    <rect
                      x={i()}
                      y={1 - p}
                      width={1}
                      height={Math.max(0.02, p * 2)}
                      fill="currentColor" opacity={0.8}
                    />
                  )}
                </For>
                <For each={right()}>
                  {(p, i) => (
                    <rect
                      x={i()}
                      y={3 - p}
                      width={1}
                      height={Math.max(0.02, p * 2)}
                      fill="currentColor" opacity={0.55}
                    />
                  )}
                </For>
              </svg>
            )}
          </Show>
        </Show>
      </div>
      {/* Edge resize handles (hidden on locked tracks). Left edge trims/extends
          from the start; right edge changes the length. */}
      <Show when={!props.locked}>
        <div
          class="absolute top-0 bottom-0 left-0 cursor-ew-resize hover:bg-(--color-hover)"
          style={{ width: `${handlePx()}px` }}
          onPointerDown={onLeftResizePointerDown}
          onPointerMove={onPointerMove}
          onPointerUp={onPointerUp}
          onPointerCancel={onPointerUp}
          title="drag to trim / extend from the left"
        />
        <div
          class="absolute top-0 bottom-0 right-0 cursor-ew-resize hover:bg-(--color-hover)"
          style={{ width: `${handlePx()}px` }}
          onPointerDown={onResizePointerDown}
          onPointerMove={onPointerMove}
          onPointerUp={onPointerUp}
          onPointerCancel={onPointerUp}
        />
      </Show>
    </div>
  );
}

/** "1 bar", "2 bars", or "3 beats" when the length is not whole bars. */
function lengthInBarsOrBeats(beats: number, beatsPerBar: number): string {
  const bars = beats / beatsPerBar;
  return Math.abs(bars - Math.round(bars)) < 1e-9 ? formatBars(Math.round(bars)) : formatBeats(beats);
}
