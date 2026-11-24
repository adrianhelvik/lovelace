import { formatBeats, formatDecimal, formatGainDb, formatSemitones } from "../units";
import { phraseLengthUnit, rollViewBeats } from "../rollView";
import { modalDialogOpen } from "../modalDialogs";
import drumLanes from "../drumLanes.json";
import {
  For,
  Show,
  createEffect,
  createMemo,
  createSignal,
  onCleanup,
  onMount,
  untrack,
  on,
  type JSX,
} from "solid-js";
import { createPlayheadFollow } from "../playheadFollow";

import type { Clip, Note, Session } from "../types";
import { copyNotes, pasteNotes } from "../clipboard";
import { CHORD_OFF, CHORDS, chordByName, chordIsActive, identifyChord } from "../chords";
import { ARP_DIRECTIONS, ARP_GATES, ARP_RATES, arpeggiate, type ArpDirection } from "../arp";
import {
  CHROMATIC,
  PITCH_CLASS_NAMES,
  SCALES,
  isInScale,
  scaleByName,
  scaleIsActive,
  snapPitchToScale,
  transposeByScaleDegrees,
  diatonicChord,
} from "../scales";
import PianoKeys, { isBlackKey, midiToName } from "./PianoKeys";
import Playhead from "./Playhead";
import InlineEdit from "./InlineEdit";
import { menuButtons, menuItem, menuSeparator, openContextMenu } from "../contextMenu";
import { createTrackPreview, type VoiceParams } from "../preview";
import { createNoteMotionBrush, type NoteMotionBrushPreview, type NoteMotionKind } from "./createNoteMotionBrush";
import DecimalInput from "./DecimalInput";
import {
  beatToCellIdx,
  cellStartBeats,
  cellUnderPointer,
  drawnNoteLength,
  clampShiftToLatest,
  fallbackNoteLength,
  inheritedNoteLength,
  inheritedNoteVelocity,
  latestNoteStart,
  noteIndicesAtCell,
  splitBySpan,
} from "../noteEntry";
import { showToast } from "../toasts";
import { duplicateDistance } from "../duplicateDistance";
import { openingPitch, soundRange } from "../soundRange";
import { glideLines } from "../glideLines";
import { extractVoicing } from "../synthShape";
import { fitsStepRows, setStepVelocity, stepRowsOf, toggleStep } from "../stepRow";
import DrumStepRow from "./DrumStepRow";
import type { MidiEvent } from "../midiInput";
import { SUSTAIN_DOWN_THRESHOLD, midiVelocityToUnit, pitchBendSemitones } from "../midiInput";
import {
  createStepEntryState,
  stepBack,
  stepNoteOff,
  stepNoteOn,
  stepRest,
  type StepEntryState,
} from "../midiStepEntry";
import {
  clampTypingOctave,
  isOctaveDownKey,
  isOctaveUpKey,
  isTypingNoteKey,
  pitchForTypingKey,
} from "../midiTyping";
import NoteExpressionInspector, { type NoteGestureKind } from "./NoteExpressionInspector";
import NoteGestureLane from "./NoteGestureLane";
import { expressionValueAt, readNoteExpressions } from "../noteExpression";
import NoteExpressionSurface from "./NoteExpressionSurface";
import { createPianoRowLayout } from "../pianoRowLayout";
import NoteMotionControls from "./NoteMotionControls";
import { defaultNoteEditScope, resolveNoteEditTarget, type NoteEditScope } from "../noteEditTarget";
import NoteGestureDock from "./NoteGestureDock";
import {
  addNoteGesture,
  allHaveNoteGesture,
  gestureClickTargets,
  gestureDropTargets,
  NOTE_GESTURE_MIME,
  toggleNoteGesture,
  type NoteGesture,
} from "../noteGesture";
import UiIcon from "./UiIcon";
import type { Command } from "./CommandPalette";
import {
  type ExpressionLane,
  VELOCITY_LANE,
  laneDisplay,
  laneWrite,
  laneKey,
  laneFromKey,
  laneLabel,
  customAttrLanes,
} from "../expressionLane";

const KEY_WIDTH = 64;
/** Default piano-roll row height in px. Vertical zoom (sprint 589) scales it
 *  between {@link MIN_ROW_HEIGHT} and {@link MAX_ROW_HEIGHT}; the keyboard column
 *  and every hit-test read the live value so they stay pixel-aligned. */
const BASE_ROW_HEIGHT = 18;
const MIN_ROW_HEIGHT = 8;
const MAX_ROW_HEIGHT = 48;
const HEADER_HEIGHT = 36;
const RULER_HEIGHT = 28;
const VELOCITY_STRIP_HEIGHT = 96;
const VELOCITY_BAR_WIDTH = 8;
const MIN_PITCH = 12; // C0
const MAX_PITCH = 108; // C8
const inPitchRange = (pitch: number) => pitch >= MIN_PITCH && pitch <= MAX_PITCH;

/** Tell the user that `count` notes were left out because they fell outside
 *  the rows of the roll. */
function warnOutsidePitchRange(count: number) {
  if (count === 0) return;
  const what = count === 1 ? "1 note" : `${count} notes`;
  showToast(`${what} did not fit between ${midiToName(MIN_PITCH)} and ${midiToName(MAX_PITCH)}.`, "warn");
}

/** GM percussion-channel mapping for the "drum view" lane labels. Pitches are
 *  the standard MIDI drum kit (channel 10): kick at 36, snare at 38, hats at
 *  42 / 46, toms at 45 / 47 / 50, crash at 49, ride at 51. Drum mode tints
 *  these rows in the piano keys and dims everything else in the grid — the
 *  underlying notes array still stores plain MIDI pitches, so the emitter and
 *  MIDI export are unchanged. The rows live in drumLanes.json, so a Rust test
 *  can render each row through `drum_kit()`. */
export const DRUM_LANES: Record<number, string> = Object.fromEntries(
  drumLanes.map((lane) => [lane.pitch, lane.name]),
);
/** Pitch that the drum view auto-scrolls into view when activated (the kick).
 *  Centring on the kick keeps the snare / hat lanes visible just above. */
const DRUM_FOCUS_PITCH = 38;

/** Preset clip colours (a clip can override its track colour). */
export const CLIP_COLORS = [
  "#e0686e", "#d99a5e", "#dcc06b", "#8fc06b",
  "#5fb8b8", "#5f9fe0", "#a87fdc", "#8a8f99",
] as const;

/** Grid options: subdivisions per beat → label (a 1/4 note = one beat).
 *  Triplet grids (e.g. 1/8T = 3 per beat) snap to thirds. */
export const GRID_OPTIONS: Array<{ value: number; label: string }> = [
  { value: 1, label: "1/4 note" },
  { value: 1.5, label: "1/4 triplet" },
  { value: 2, label: "1/8 note" },
  { value: 3, label: "1/8 triplet" },
  { value: 4, label: "1/16 note" },
  { value: 6, label: "1/16 triplet" },
  { value: 8, label: "1/32 note" },
  { value: 16, label: "1/64 note" },
];

interface Props {
  /** Independent phrases expose note content, not placement transforms. */
  phraseMode?: boolean;
  /** Sets the length of the phrase a clip plays. The length field shows for
   *  such a clip when this is given. */
  onChangePhraseLength?: (bars: number) => void;
  onAudition?: () => void;
  clip: Clip;
  beatsPerBar: number;
  pixelsPerBeat: number;
  trackColor: string;
  /** Notes from other clips, in this clip's beat-space, drawn faintly behind
   *  the real notes for arrangement context (non-interactive). */
  ghostNotes: Note[];
  /** Snap granularity, in subdivisions per beat (1 = quarter note … 16 = 1/64). */
  gridSubdivisions: number;
  /** Active scale root pitch class (0 = C … 11 = B). */
  scaleRootPc: number;
  /** Active scale name (a key into {@link SCALES}); "Chromatic" disables it. */
  scaleName: string;
  /** Chord-stamp shape (a key into {@link CHORDS}); "—" disables it. */
  chordName: string;
  /** Transport position, in beats relative to this clip's start. */
  playheadBeats: number;
  isPlaying: boolean;
  onChangeGrid: (subdivisions: number) => void;
  onChangeScale: (rootPc: number, scaleName: string) => void;
  onChangeChord: (chordName: string) => void;
  /** Commit a clip edit. The updater form `(prev) => next` reads the freshest
   *  clip at apply time, so burst writers (step erase, chord step-entry) that
   *  fire faster than a Solid prop round-trip never build on a stale
   *  `props.clip` (sprint 590 — killed the paint/chord shadow-array hacks). */
  onChange: (next: Clip | ((prev: Clip) => Clip)) => void;
  /** Number of clips sharing this clip's pattern (Tier 1.1), when it's a linked
   *  instance — drives the "editing updates N clips" banner. 0 / absent when the
   *  clip is standalone. */
  patternInstances?: number;
  /** Detach this clip from its shared pattern ("make unique"). */
  onMakeUnique?: () => void;
  /** Start playback at an absolute beat (the ruler converts clip-relative). */
  onSeekBeat: (beat: number) => void;
  onClose: () => void;
  /** Step to the next / previous clip on the same track in time order, or
   *  null when there's nothing in that direction. The App layer decides what
   *  "same track" means and resolves wrap-around. */
  onStepClip?: (dir: 1 | -1) => void;
  /** Whether stepping forwards / backwards would land on a different clip
   *  (drives the disabled state on the ◀ / ▶ buttons). */
  hasPrevClip?: boolean;
  hasNextClip?: boolean;
  /** When true, the piano roll opens in "drum view" — GM kit lane labels on
   *  the piano keys, non-kit rows dimmed, step mode auto-enabled, scrolled
   *  onto the kit. Persisted per-track. */
  drumView?: boolean;
  /** Toggle the persisted per-track `drum_view` flag. */
  onChangeDrumView?: (next: boolean) => void;
  /** The edited track's instrument expression, so the note preview auditions
   *  with its oscillator / filter / envelope rather than a generic saw. */
  instrument?: string;
  /** Display identity of the shared sound behind `instrument`. */
  soundName?: string;
  /** Open the Track panel at the sound. */
  onOpenSound?: () => void;
  /** Open the Track panel at the effects. */
  onOpenEffects?: () => void;
  /** Number of project phrases currently referencing this sound. */
  soundUsageCount?: number;
  /** Full session + stable track id used to prepare the exact native playback
   * graph for piano-roll auditioning. */
  session?: Session;
  trackId?: number;
  /** Browser assets can be dropped directly onto the open roll's track. */
  onDropInstrument?: (expression: string) => void;
  /** Put the audio file at `path` on the kit's pad on `pitch`. */
  onDropFileOnPad?: (pitch: number, path: string) => void;
  onDropEffect?: (kind: string) => void;
  onDropEffectChain?: (json: string) => void;
  onDropPattern?: (json: string) => void;
  onOpenMotion?: () => void;
  onBeginNoteEdit?: () => void;
  /** Open and close one undo step around a pointer gesture on the grid, from
   *  press to release, so a drag undoes as one step even when it pauses. */
  onOpenUndoStep?: () => void;
  onCloseUndoStep?: () => void;
  /** Contextual commands contributed while this piano roll is open. */
  onRegisterCommands?: (commands: Command[] | null) => void;
  /** Scale the roll's horizontal zoom by `factor` (the App owns the clamp).
   *  Wired to ⌘/Ctrl-wheel and trackpad pinch inside the grid; the roll keeps
   *  the beat under the cursor fixed while the scale changes. */
  onZoomBy?: (factor: number) => void;
  /** True while another view covers the roll. It then takes no keys. */
  inactive?: boolean;
  /** True while the person works in the song above the roll. F then fits
   *  the song, so the roll leaves it alone. */
  songHasFocus?: boolean;
  /** Set the zoom, in pixels per beat, to fit the phrase to the roll. */
  onSetZoom?: (pixelsPerBeat: number) => void;
  /** Register (or clear, with `null`) this roll's live-MIDI handler with the App
   *  (sprint 589). The App forwards incoming MIDI here only when this track is
   *  NOT the armed recording target, so playing the controller with the roll
   *  open auditions through the track's timbre without any arming ritual. */
  onRegisterMidi?: (handler: ((ev: MidiEvent) => void) | null) => void;
}

type Drag =
  | {
      kind: "move";
      // Where each *selected* note started, by index, so they all move together.
      origins: Array<{ index: number; startBeats: number; pitch: number }>;
      pointerStartX: number;
      // The pointer's Y in grid-content space at press time. Vertical moves snap
      // to *which row the cursor is over* (floor-difference), not to a rounded
      // pixel delta — so the grabbed note tracks the cursor row-for-row.
      pointerStartGridY: number;
      pitchAtY: (y: number) => number;
      // True when the drag began as an ⌥-copy. The ⌥ that's still held then
      // keeps meaning "copy" — only an ⌥ pressed *mid-drag* switches to the
      // fine (16×-grid) lattice.
      altAtStart: boolean;
      // Index of the grabbed note — its pitch drives the audible preview.
      anchorIndex: number;
      // Last pitch the preview voiced, so dragging only retriggers on a row
      // change (and a plain click stays silent).
      lastPreviewPitch: number;
    }
  // Press on empty grid and drag: the new notes stretch from the pressed cell
  // to the cell under the pointer. Until the pointer leaves the pressed cell
  // they keep the length a plain click gives.
  | {
      kind: "draw";
      /** The drawn notes, and their pitches on the row pressed. */
      drawn: { index: number; pitch: number }[];
      startCell: number;
      clickLength: number;
      stretched: boolean;
      length: number;
      /** Where the press was, to tell which way the drag goes. */
      pointerStartX: number;
      pointerStartY: number;
      /** The row pressed. */
      startPitch: number;
      /** The drag's first clear move decides, for the rest of the drag:
       *  sideways lengthens the notes, up or down moves them to other rows. */
      mode: "length" | "pitch" | null;
      pitchShift: number;
    }
  | { kind: "resize"; origins: { index: number; length: number }[]; originLength: number; pointerStartX: number }
  // Bar drag in the expression lane: relative, like a fader. Each grabbed note
  // keeps its own value and moves by the same amount, so pressing a bar never
  // makes its value jump, however the strip is laid out or clipped.
  | { kind: "velocity"; noteIndex: number; pointerStartY: number; origins: { index: number; value: number }[] }
  // Shift-drag in the velocity strip: a linear velocity ramp from the press
  // point to the cursor, applied to every note whose bar falls between them.
  | { kind: "velRamp"; stripTop: number; stripLeft: number; anchorX: number; anchorVel: number }
  | { kind: "marquee"; x0: number; y0: number; baseSelection: ReadonlySet<number> }
  // Step-mode drag over existing notes: traverse cells along the path and
  // remove matching notes. Empty-grid presses create and immediately grab a
  // note just like normal mode; they never turn into a paint-add gesture.
  | { kind: "stepErase" }
  // Option (Alt) + right-button drag over the grid: a scrub that auditions
  // whatever notes sit under the cursor's time position — FL Studio's
  // Playback/Scrub gesture. No notes are edited; it only drives the preview
  // synth + the sounding-note highlight.
  | { kind: "scrub" }
  // Right-button drag over the grid (no Alt): an eraser that deletes whatever
  // note sits under the cursor as it moves — FL Studio's right-drag erase.
  // Starts only from empty grid (right-click *on* a note opens the note menu,
  // which stops propagation before this handler sees it).
  | { kind: "erase" };

/** Movement, in pixels, after which a drag from a just-placed note picks
 *  between lengthening it and moving it to another row. Larger than a hand's
 *  wobble on a click. */
const DRAW_MODE_PICK_PX = 8;

export default function PianoRoll(props: Props): JSX.Element {
  const totalBeats = () => props.clip.length_bars * props.beatsPerBar;
  const gridWidth = () => totalBeats() * props.pixelsPerBeat;
  const gridHeight = () => rowLayout().totalHeight;
  const gridDenom = () => Math.max(1, props.gridSubdivisions);
  const snap = (beats: number) =>
    Math.max(0, Math.round(beats * gridDenom()) / gridDenom());
  const minLength = () => 1 / gridDenom();
  /** A note starting at or past the clip end never plays, so moves and new
   *  notes stop at the last grid cell. */
  const latestStart = () => latestNoteStart(totalBeats(), gridDenom());
  /** The ⌥-free lattice: 16× the visible grid (≈1px at default zoom) — feels
   *  free, but every position stays representable as a `.lace` fraction
   *  (`beats_to_dur` covers up to 256 steps per beat, triplet grids included).
   *  Raw floats would brick the emit with "cannot represent … as a clean
   *  musical fraction". */
  const fineDenom = () => gridDenom() * 16;
  const fineSnap = (beats: number) =>
    Math.max(0, Math.round(beats * fineDenom()) / fineDenom());
  // Cell math lives in ../noteEntry (unit-tested); this thin wrapper binds the
  // current grid denominator so the call sites stay compact.
  const cellIdxAt = (beat: number) => beatToCellIdx(beat, gridDenom());

  const scale = createMemo(() => scaleByName(props.scaleName));
  const scaleOn = () => scaleIsActive(scale());
  const inScale = (midi: number) => isInScale(midi, props.scaleRootPc, scale());
  /** Snap a pitch to the active scale (no-op when chromatic). New notes and
   *  notes dragged vertically pass through this so a chosen scale "sticks". */
  const snapPitch = (midi: number) =>
    scaleOn() ? snapPitchToScale(midi, props.scaleRootPc, scale()) : midi;

  const chord = createMemo(() => chordByName(props.chordName));
  const chordOn = () => chordIsActive(chord());

  /** Lowest..highest pitch across non-muted notes, formatted "C3..G5".
   *  Empty / all-muted clips read as null (the indicator hides). For a
   *  single-pitch clip we just show that one pitch (no "..."). */
  const pitchRange = createMemo<string | null>(() => {
    let lo = Infinity;
    let hi = -Infinity;
    for (const n of props.clip.notes) {
      if (n.muted) continue;
      if (n.pitch < lo) lo = n.pitch;
      if (n.pitch > hi) hi = n.pitch;
    }
    if (!Number.isFinite(lo)) return null;
    if (lo === hi) return midiToName(lo);
    return `${midiToName(lo)}..${midiToName(hi)}`;
  });
  /** Notes that are currently sounding (non-muted, playhead inside
   *  [start, start+length)). Empty while paused or while the playhead is
   *  outside the clip span. Drives both the keys-lane highlight (pitch set)
   *  and the per-note glow (index set). One memo for both so we only walk
   *  the notes once per playhead tick. */
  const playingNotes = createMemo<{ pitches: ReadonlySet<number>; indices: ReadonlySet<number> }>(() => {
    if (!props.isPlaying) return { pitches: new Set<number>(), indices: new Set<number>() };
    const t = props.playheadBeats;
    if (t < -1e-6 || t > totalBeats() + 1e-6) {
      return { pitches: new Set<number>(), indices: new Set<number>() };
    }
    const pitches = new Set<number>();
    const indices = new Set<number>();
    props.clip.notes.forEach((n, i) => {
      if (n.muted) return;
      if (t >= n.start_beats - 1e-6 && t < n.start_beats + n.length_beats) {
        pitches.add(n.pitch);
        indices.add(i);
      }
    });
    return { pitches, indices };
  });
  const playingPitches = () => playingNotes().pitches;
  const playingIndices = () => playingNotes().indices;

  /** Pitches a fresh click should add: just `[snapPitch(p)]`, or the whole
   *  chord rooted there when chord mode is on. Duplicates are dropped. A
   *  chord tone can fall outside the roll's range. */
  const stampPitches = (clickedPitch: number): number[] => {
    const c = chord();
    // Diatonic stamp: stack in-scale thirds on the clicked degree so the chord
    // quality follows the active scale (Fm on i, A♭ on III…). With the scale
    // off, diatonicChord() falls back to a plain major triad / dominant 7th.
    const raw = c.diatonic
      ? diatonicChord(clickedPitch, props.scaleRootPc, scale(), c.diatonic === "seventh")
      : c.intervals.map((iv) => snapPitch(clickedPitch) + iv);
    const seen = new Set<number>();
    const out: number[] = [];
    for (const p of raw) {
      if (seen.has(p)) continue;
      seen.add(p);
      out.push(p);
    }
    return out;
  };

  // Note-transform settings (UI-only, like the grid/scale pickers).
  const [arpOpen, setArpOpen] = createSignal(false);
  const [quantizeStrength, setQuantizeStrength] = createSignal(1.0);
  const [chopCount, setChopCount] = createSignal(2);
  const [rollRate, setRollRate] = createSignal(0.25); // 1/16 beat in beats
  const [arpDir, setArpDir] = createSignal<ArpDirection>("up");
  const [arpRateIdx, setArpRateIdx] = createSignal(3); // 1/16
  const [arpOctaves, setArpOctaves] = createSignal(1);
  const [arpGate, setArpGate] = createSignal(0.5);
  const [stepMode, setStepMode] = createSignal(false);
  // Vertical zoom (sprint 589): the live row height. ⌘/Ctrl+Shift-wheel scales
  // it; zoom-to-selection sets it to frame the selection. Every row layout and
  // pitch hit-test reads this so the keyboard column stays aligned.
  const [rowHeight, setRowHeight] = createSignal(BASE_ROW_HEIGHT);
  const [pcColors, setPcColors] = createSignal(false);
  const [showGhosts, setShowGhosts] = createSignal(false);
  const [motionOpen, setMotionOpen] = createSignal(false);
  const [noteEditScope, setNoteEditScope] = createSignal<NoteEditScope>("selected");
  const [scopeHovered, setScopeHovered] = createSignal(false);
  const [detailNoteIndex, setDetailNoteIndex] = createSignal<number | null>(null);
  const [detailZoom, setDetailZoom] = createSignal(0);
  const [detailKind, setDetailKind] = createSignal<"bend" | "vibrato" | "tremolo" | "velocity">("bend");
  const [showVelocityLane, setShowVelocityLane] = createSignal(true);
  const [viewportLeft, setViewportLeft] = createSignal(0);
  const [viewportWidth, setViewportWidth] = createSignal(600);
  const detailNote = () => props.clip.notes[detailNoteIndex() ?? -1];
  const rowLayout = createMemo(() => createPianoRowLayout({
    minPitch: MIN_PITCH, maxPitch: MAX_PITCH, rowHeight: rowHeight(),
    expandedPitch: detailNote()?.pitch ?? null,
    expandedHeight: rowHeight() + 162 * detailZoom(),
  }));
  let zoomFrame = 0;
  let zoomTarget = 0;
  onCleanup(() => cancelAnimationFrame(zoomFrame));
  createEffect((previous: string | undefined) => {
    const identity = `${props.clip.id}:${props.clip.notes.length}`;
    if (previous !== undefined && identity !== previous) {
      cancelAnimationFrame(zoomFrame);
      setDetailNoteIndex(null); setDetailZoom(0); zoomTarget = 0;
    }
    return identity;
  });

  createEffect(() => {
    const index = detailNoteIndex();
    if (index !== null && !selection().has(index)) {
      cancelAnimationFrame(zoomFrame);
      setDetailNoteIndex(null); setDetailZoom(0); zoomTarget = 0;
    }
  });

  const [assetDragOver, setAssetDragOver] = createSignal(false);
  const [motionBrush, setMotionBrush] = createSignal<NoteMotionBrushPreview | null>(null);
  const motionBrushController = createNoteMotionBrush({
    getNotes: () => props.clip.notes,
    getSelection: () => selection(),
    getNoteElements: () => gridContentRef?.querySelectorAll<HTMLElement>("[data-note-index]") ?? [],
    onPreview: setMotionBrush,
    onBeginEdit: () => props.onBeginNoteEdit?.(),
    onCommit: (update) => commitNotes(update),
  });
  onCleanup(motionBrushController.cancel);

  function brushedNote(note: Note, index: number): Note {
    const brush = motionBrush();
    if (!brush?.targets.has(index)) return note;
    return { ...note, expression: { ...note.expression, [brush.kind]: brush.source.expression?.[brush.kind] } };
  }

  const [gestureHoverIndex, setGestureHoverIndex] = createSignal<number | null>(null);
  const [settingsOpen, setSettingsOpen] = createSignal(false);
  // Header-grouping menus (sprint 590): the roll header had accreted a flat row
  // of chips that overflowed at 1900px. Related controls now collapse into a
  // few dropdowns — clip overlay, key/scale, entry modes, view toggles — so the
  // always-visible bar stays short and overflow-safe down to 1280px, following
  // the FX-picker's grouped-sections idiom (sprint 562). Only one is open at a
  // time; closeHeaderMenus() clears them all.
  const [clipMenuOpen, setClipMenuOpen] = createSignal(false);
  const [keyMenuOpen, setKeyMenuOpen] = createSignal(false);
  const [entryMenuOpen, setEntryMenuOpen] = createSignal(false);
  const [viewMenuOpen, setViewMenuOpen] = createSignal(false);
  function closeHeaderMenus() {
    setClipMenuOpen(false);
    setKeyMenuOpen(false);
    setEntryMenuOpen(false);
    setViewMenuOpen(false);
    setArpOpen(false);
  }
  /** Open one header menu exclusively (clicking the open one closes it). */
  function toggleHeaderMenu(
    isOpen: () => boolean,
    setOpen: (v: boolean) => void,
  ) {
    const willOpen = !isOpen();
    closeHeaderMenus();
    setOpen(willOpen);
  }

  /** Distinct hue per pitch class (C, C♯, … B). Picked to be visually
   *  distinguishable on the dark panel; not paired with the standard 12-tone
   *  spectral wheel — those tend to muddy on similar-luminance pairs. */
  const PC_COLORS = [
    "#e85d75", "#e8a155", "#d6c44b", "#9bcc4a", // C  C♯ D  D♯
    "#5fc77a", "#4ec3b8", "#5aa9e8", "#7d8de8", // E  F  F♯ G
    "#a575e8", "#cc6dca", "#d75aa3", "#d77a7a", // G♯ A  A♯ B
  ] as const;
  const pitchClassColor = (pitch: number) => PC_COLORS[((pitch % 12) + 12) % 12] ?? PC_COLORS[0];
  /** Either the clip colour (default) or the pitch-class colour for `pitch`. */
  const noteColor = (pitch: number) => (pcColors() ? pitchClassColor(pitch) : clipColor());

  // Selection is a set of note *indices* into props.clip.notes. The roll's own
  // edits replace the whole notes array preserving order (map/filter), so
  // indices are stable across moves/resizes/velocity edits; after a structural
  // change (delete) we clear the selection rather than try to re-map indices.
  // Any other change to the notes (undo, redo, another clip) gives the indices
  // a different meaning, so the selection is cleared then too.
  const [selection, setSelection] = createSignal<ReadonlySet<number>>(new Set<number>());
  const isSelected = (i: number) => selection().has(i);
  const selectOnly = (i: number) => setSelection(new Set<number>([i]));
  const clearSelection = () => setSelection(new Set<number>());
  /** Select the note after (1) or before (-1) the selection, in time order,
   *  then pitch. With nothing selected it selects the first or last note. */
  const selectAdjacentNote = (direction: 1 | -1) => {
    const order = props.clip.notes
      .map((n, i) => ({ n, i }))
      .sort((a, b) => a.n.start_beats - b.n.start_beats || a.n.pitch - b.n.pitch)
      .map((x) => x.i);
    const positions = order.map((i, k) => (selection().has(i) ? k : -1)).filter((k) => k >= 0);
    const firstPosition = positions[0], lastPosition = positions[positions.length - 1];
    const k = firstPosition === undefined || lastPosition === undefined
      ? (direction === 1 ? 0 : order.length - 1)
      : direction === 1
        ? Math.min(order.length - 1, lastPosition + 1)
        : Math.max(0, firstPosition - 1);
    const next = order[k];
    if (next !== undefined) selectOnly(next);
  };
  const toggleInSelection = (i: number) =>
    setSelection((s) => {
      const n = new Set<number>(s);
      if (!n.delete(i)) n.add(i);
      return n;
    });
  const selectAll = () =>
    setSelection(new Set<number>(props.clip.notes.map((_, i) => i)));
  /** The notes at `indices`, in the order given, each with its index. An index
   *  past the end of the notes is left out. */
  const notesAt = (indices: Iterable<number>): { index: number; note: Note }[] =>
    [...indices].flatMap((index) => {
      const note = props.clip.notes[index];
      return note ? [{ index, note }] : [];
    });
  // The notes array the roll last produced or accepted. A different array that
  // the roll did not commit came from outside.
  // Seeded with the notes the roll opens on; the effect below keeps it current.
  let knownNotes: readonly Note[] = untrack(() => props.clip.notes);
  let emitting = false;

  /** Every clip edit from the roll goes through here, so the roll can tell its
   *  own note changes from outside ones. */
  function emitClipChange(next: Clip | ((prev: Clip) => Clip)) {
    emitting = true;
    try {
      props.onChange(next);
    } finally {
      emitting = false;
      knownNotes = props.clip.notes;
    }
  }

  const clipId = createMemo(() => props.clip.id);
  /** What the sound catalogue says about this phrase's sound. */
  const range = createMemo(() => soundRange({ name: props.soundName, expression: props.instrument }));
  /** Where the sound glides from one note to the next. */
  const glides = createMemo(() => {
    const voicing = props.instrument && !props.drumView ? extractVoicing(props.instrument) : null;
    return voicing ? glideLines(props.clip.notes, voicing, props.session?.bpm ?? 120) : [];
  });
  /** The user's pick between the step row and the keys. Null follows the
   *  phrase: the step row when it fits. */
  const [stepRowChoice, setStepRowChoice] = createSignal<boolean | null>(null);
  /** The rows the step grid shows, or null while the keys show: the drum's
   *  row, or a row per pad of a kit. A phrase with a note off those rows shows
   *  the keys, so no note is hidden. The built-in kit keeps its drum view. */
  const stepRows = createMemo(() => stepRowsOf(range()), null, {
    equals: (a, b) => a === b || (!!a && !!b && a.length === b.length && a.every((row, i) => row.pitch === b[i]?.pitch && row.name === b[i]?.name)),
  });
  const stepRowDrum = createMemo(() => {
    const sound = range();
    if (stepRowChoice() === false || !fitsStepRows(sound, props.clip.notes)) return null;
    if (props.drumView && sound.kind !== "kit") return null;
    return stepRows();
  });
  createEffect(on(clipId, () => clearSelection(), { defer: true }));
  createEffect(on(() => props.clip.notes, (notes) => {
    if (emitting || notes === knownNotes) {
      knownNotes = notes;
      return;
    }
    knownNotes = notes;
    // A drag keeps the note indices from its press. After an outside change
    // they point at other notes.
    cancelNoteGestures();
    clearSelection();
    setNoteInspector(null);
    setNoteGestureLane(null);
  }, { defer: true }));

  const soleSelectedIdx = () => {
    const sel = selection();
    if (sel.size !== 1) return null;
    const [idx] = sel;
    return idx ?? null;
  };
  const soleSelectedNote = () => {
    const idx = soleSelectedIdx();
    return idx === null ? undefined : props.clip.notes[idx];
  };
  const noteEditTarget = createMemo(() => resolveNoteEditTarget(noteEditScope(), selection(), props.clip.notes.length));


  /** Name of the chord currently formed by the selected notes — null when
   *  fewer than 2 selected notes, or when the pitches don't match anything in
   *  the catalog. Pure UI hint, not used by emit. */
  const selectedChordName = createMemo(() => {
    const sel = selection();
    if (sel.size < 2) return null;
    const pitches: number[] = [];
    sel.forEach((i) => {
      const n = props.clip.notes[i];
      if (n && !n.muted) pitches.push(n.pitch);
    });
    return identifyChord(pitches);
  });

  const [drag, setDrag] = createSignal<Drag | null>(null);
  // Active editing gestures are tracked on `window`, not on the DOM node that
  // received the press. Note edits replace note objects (and therefore their
  // rendered nodes), while a drag can also cross into the keys/sidebar. A
  // stable window target keeps move + release delivery intact in both cases.
  let activePointerId: number | null = null;

  function stopWindowPointerTracking() {
    activePointerId = null;
    window.removeEventListener("pointermove", onWindowPointerMove);
    window.removeEventListener("pointerup", onWindowPointerEnd);
    window.removeEventListener("pointercancel", onWindowPointerEnd);
    window.removeEventListener("blur", onWindowBlur);
  }

  function startWindowPointerTracking(e: PointerEvent) {
    stopWindowPointerTracking();
    activePointerId = e.pointerId;
    window.addEventListener("pointermove", onWindowPointerMove);
    window.addEventListener("pointerup", onWindowPointerEnd);
    window.addEventListener("pointercancel", onWindowPointerEnd);
    window.addEventListener("blur", onWindowBlur);
  }

  function onWindowPointerMove(e: PointerEvent) {
    if (e.pointerId !== activePointerId) return;
    onPointerMove(e);
  }

  function onWindowPointerEnd(e: PointerEvent) {
    if (e.pointerId !== activePointerId) return;
    onPointerUp();
  }

  function onWindowBlur() {
    onPointerUp();
  }

  onCleanup(stopWindowPointerTracking);

  // One pointer gesture on the grid, from press to release, is one undo step.
  // The release is caught on `window` in its own listener, so a press that
  // starts no drag (a Shift-click, a plain click on a note) still closes it.
  let undoStepOpen = false;

  function openPointerUndoStep() {
    closePointerUndoStep();
    undoStepOpen = true;
    props.onOpenUndoStep?.();
    window.addEventListener("pointerup", closePointerUndoStep, true);
    window.addEventListener("pointercancel", closePointerUndoStep, true);
    window.addEventListener("blur", closePointerUndoStep);
  }

  function closePointerUndoStep() {
    if (!undoStepOpen) return;
    undoStepOpen = false;
    window.removeEventListener("pointerup", closePointerUndoStep, true);
    window.removeEventListener("pointercancel", closePointerUndoStep, true);
    window.removeEventListener("blur", closePointerUndoStep);
    props.onCloseUndoStep?.();
  }

  onCleanup(closePointerUndoStep);
  const [marqueeRect, setMarqueeRect] = createSignal<
    { x: number; y: number; w: number; h: number } | null
  >(null);
  const [hoverPitch, setHoverPitch] = createSignal<number | null>(null);

  // Last length / velocity the user drew or resized this roll session. New
  // notes inherit these (FL "next note matches the last") — null until the
  // first edit, when they fall back to the grid cell / a mezzo-forte default.
  // Signals, not consts: they persist for the life of this open roll, not the
  // app. See ../noteEntry for the inheritance rules.
  const [lastLength, setLastLength] = createSignal<number | null>(null);
  const [lastVelocity, setLastVelocity] = createSignal<number | null>(null);
  // Which per-note expression the bottom strip draws (sprint 591). Velocity is
  // the default and the only lane digit-keys and inheritance touch; Pan and any
  // custom attribute present in the clip are drawable with the same gestures.
  const [expressionLane, setExpressionLane] = createSignal<ExpressionLane>(VELOCITY_LANE);
  const [noteInspector, setNoteInspector] = createSignal<{
    idx: number;
    x: number;
    y: number;
  } | null>(null);
  const [noteGestureLane, setNoteGestureLane] = createSignal<{
    idx: number;
    kind: NoteGestureKind;
  } | null>(null);
  // Inline "new attribute" name entry in the lane selector (replaces the old
  // window.prompt path). Non-null = the input is open with its current text.
  const [newAttrName, setNewAttrName] = createSignal<string | null>(null);
  /** Custom-attribute options for the lane selector: every attr present in the
   *  clip, plus the currently-selected attr lane even before any note carries it
   *  (so a freshly-created "+ new attr" lane shows selected, not blank, until you
   *  draw the first value). */
  const laneSelectorAttrs = (): ExpressionLane[] => {
    const attrs = customAttrLanes(props.clip.notes);
    const active = expressionLane();
    if (active.kind === "attr" && !attrs.some((l) => laneKey(l) === laneKey(active))) {
      return [...attrs, active].sort((a, b) => laneLabel(a).localeCompare(laneLabel(b)));
    }
    return attrs;
  };
  const activeNoteGesture = () => {
    const state = noteGestureLane();
    const note = state ? props.clip.notes[state.idx] : undefined;
    return state && note ? { ...state, note } : null;
  };

  // Note preview (option-drag scrubbing). The frontend sends note events only;
  // Rust owns the same persistent synth/effect graph used by playback.
  const preview = createTrackPreview();
  onCleanup(() => preview.dispose());
  createEffect(() => {
    if (props.session && props.trackId != null) {
      // Resolves false when superseded or failed; it never rejects.
      void preview.setTrack(props.session, props.trackId);
    }
  });
  /** Sound `active` at the pitch playback gives each note: the clip transpose
   *  moves every note of the clip. */
  function soundNotes(active: ReadonlyMap<number, VoiceParams>) {
    const shift = clipTranspose();
    if (shift === 0) {
      preview.setSounding(active);
      return;
    }
    const shifted = new Map<number, VoiceParams>();
    for (const [pitch, voice] of active) shifted.set(Math.max(0, Math.min(127, pitch + shift)), voice);
    preview.setSounding(shifted);
  }
  // While scrubbing: the cursor's beat position (drives the scrub line) and the
  // indices of notes currently under it (drives the sounding-note highlight).
  const [scrubBeat, setScrubBeat] = createSignal<number | null>(null);
  const [scrubIndices, setScrubIndices] = createSignal<ReadonlySet<number>>(
    new Set<number>(),
  );
  /** Non-muted notes sounding at `beat`: their indices (for the glow) plus a
   *  pitch → loudest-velocity map (for the preview voices). */
  function notesAtBeat(beat: number): {
    indices: Set<number>;
    active: Map<number, { velocity: number; pan: number }>;
  } {
    const indices = new Set<number>();
    const active = new Map<number, { velocity: number; pan: number }>();
    props.clip.notes.forEach((n, i) => {
      if (n.muted) return;
      if (beat >= n.start_beats - 1e-6 && beat < n.start_beats + n.length_beats) {
        indices.add(i);
        const prev = active.get(n.pitch);
        // Louder note wins the shared voice; audition it at its own pan so the
        // Pan lane is audible while scrubbing.
        if (prev === undefined || n.velocity > prev.velocity) {
          active.set(n.pitch, { velocity: n.velocity, pan: n.attributes?.pan ?? 0 });
        }
      }
    });
    return { indices, active };
  }
  /** Move the scrub cursor to `beat`, auditioning the notes there. The preview
   *  diff starts notes the cursor just entered and releases notes it left. */
  function updateScrub(beat: number) {
    const clamped = Math.max(0, Math.min(totalBeats(), beat));
    setScrubBeat(clamped);
    const { indices, active } = notesAtBeat(clamped);
    setScrubIndices(indices);
    soundNotes(active);
  }
  /** End a scrub: silence every preview voice and clear the highlight. */
  function endScrub() {
    preview.stopAll();
    setScrubBeat(null);
    setScrubIndices(new Set<number>());
  }
  /** Pitches currently under the scrub cursor — feeds the keys-lane highlight. */
  const scrubPitches = createMemo<ReadonlySet<number>>(() => {
    const out = new Set<number>();
    scrubIndices().forEach((i) => {
      const n = props.clip.notes[i];
      if (n) out.add(n.pitch);
    });
    return out;
  });
  /** Pitches lit on the keys lane: the transport's sounding notes during
   *  playback, plus whatever the scrub cursor is over. */
  const litPitches = createMemo<ReadonlySet<number>>(() => {
    const out = new Set<number>(playingPitches());
    scrubPitches().forEach((p) => out.add(p));
    return out;
  });
  /** Whether note `i` should glow — playing under the transport or scrubbed. */
  const isLit = (i: number) => playingIndices().has(i) || scrubIndices().has(i);

  // Click-to-audition on the left keyboard column (sprint 587). Pressing a key
  // voices that pitch through the same `preview` synth the roll already uses —
  // so it carries the track's own timbre — and dragging across keys glisses
  // (the preview diff releases the old pitch and starts the new). A one-shot
  // window pointer-up ends the audition wherever the release lands.
  let keyAuditioning = false;
  function auditionKey(pitch: number) {
    soundNotes(new Map([[pitch, 0.9]]));
  }
  function onKeyPress(pitch: number) {
    keyAuditioning = true;
    auditionKey(pitch);
    const up = () => {
      keyAuditioning = false;
      preview.stopAll();
      window.removeEventListener("pointerup", up);
    };
    window.addEventListener("pointerup", up);
  }
  function onKeyGliss(pitch: number) {
    if (keyAuditioning) auditionKey(pitch);
  }

  // A note moved with the arrow keys plays where it landed, so a melody can
  // be placed by ear. Each press plays it again, also when only its time
  // changed. A key held on the keyboard or a MIDI controller wins.
  const NUDGE_SOUND_MS = 250;
  let nudgeSound: { release?: ReturnType<typeof setTimeout>; attack?: ReturnType<typeof setTimeout>; pitches: string } = { pitches: "" };
  function stopNudgeSound() {
    clearTimeout(nudgeSound.release);
    clearTimeout(nudgeSound.attack);
    nudgeSound = { pitches: "" };
  }
  onCleanup(stopNudgeSound);
  function soundMovedNotes(notes: readonly Note[], indices: ReadonlySet<number>) {
    if (keyAuditioning || liveHeld.size > 0 || liveSustained.size > 0) return;
    const active = new Map<number, VoiceParams>();
    for (const i of indices) {
      const note = notes[i];
      if (note && !note.muted) active.set(note.pitch, { velocity: note.velocity, pan: note.attributes?.pan ?? 0 });
    }
    if (active.size === 0) return;
    const pitches = [...active.keys()].sort().join(" ");
    const again = pitches === nudgeSound.pitches && nudgeSound.release !== undefined;
    stopNudgeSound();
    const release = () => {
      nudgeSound = { pitches: "" };
      if (!keyAuditioning && liveHeld.size === 0 && liveSustained.size === 0) preview.stopAll();
    };
    // The same pitches still sounding would only be held on. Release them,
    // then start them again one audio block or so later.
    if (again) {
      preview.stopAll();
      nudgeSound.attack = setTimeout(() => soundNotes(active), 15);
    } else {
      soundNotes(active);
    }
    nudgeSound.pitches = pitches;
    nudgeSound.release = setTimeout(release, NUDGE_SOUND_MS);
  }

  // --- Live play + step entry (sprint 589, "play it in") -------------------
  // A MIDI controller played with the roll open — or computer-keyboard musical
  // typing — auditions polyphonically through the same `preview` synth (so it
  // carries the track's timbre) and, with step entry on, writes what's played at
  // a moving step cursor. The App routes non-armed live MIDI here (armed
  // recording wins — see App.handleMidiEvent), so a note never double-voices;
  // musical typing feeds the same voiceOn/voiceOff edges so no hardware is
  // required. Sharing the scrub preview means live play and mouse-scrub can't
  // sound at once — acceptable, since you do one or the other.
  const liveHeld = new Map<number, number>(); // pitch -> unit velocity (key down)
  const liveSustained = new Map<number, number>(); // pedal-held pitches
  let livePedalDown = false;
  function reconcileLive() {
    const active = new Map<number, number>(liveSustained);
    for (const [p, v] of liveHeld) active.set(p, v);
    soundNotes(active);
  }

  const [stepEntry, setStepEntry] = createSignal(false);
  let stepState: StepEntryState = createStepEntryState(0);
  const [stepCursorBeat, setStepCursorBeat] = createSignal(0);
  /** Point the step cursor at the playhead (snapped), or 0 — called when step
   *  entry is switched on so tapping in a part starts where you're looking. */
  function resetStepCursor() {
    const at = snap(Math.max(0, props.playheadBeats));
    stepState = createStepEntryState(at);
    setStepCursorBeat(at);
  }
  function toggleStepEntry() {
    setStepEntry((v) => {
      if (!v) resetStepCursor();
      return !v;
    });
  }
  /** Write a played note at the step cursor (skipping a cell that already holds
   *  that pitch) and mirror the machine's advanced cursor into the signal. A
   *  chord's notes arrive as separate key-downs microseconds apart — faster than
   *  `props.clip` round-trips back through the App — so each write folds over the
   *  *freshest* notes via the {@link commitNotes} updater. The second and third
   *  chord notes therefore append to the first instead of clobbering it, with no
   *  shadow array to bridge the gap (sprint 590). */
  function writeStepped(pitch: number, velocity: number) {
    const r = stepNoteOn(stepState, pitch, velocity, gridDenom());
    stepState = r.state;
    if (r.write) {
      const w = r.write;
      const cell = cellIdxAt(w.startBeats);
      let newIdx: number | null = null;
      const denom = gridDenom();
      commitNotes((prev) => {
        if (noteIndicesAtCell(prev, w.pitch, cell, denom).length > 0) return prev;
        newIdx = prev.length;
        return [
          ...prev,
          { pitch: w.pitch, start_beats: w.startBeats, length_beats: w.lengthBeats, velocity: w.velocity },
        ];
      });
      if (newIdx != null) {
        setSelection(new Set<number>([newIdx]));
        setLastVelocity(w.velocity);
      }
    }
    setStepCursorBeat(stepState.cursorBeat);
  }
  function releaseStepped(pitch: number) {
    const r = stepNoteOff(stepState, pitch, gridDenom());
    stepState = r.state;
    setStepCursorBeat(stepState.cursorBeat);
  }
  function stepInsertRest() {
    stepState = stepRest(stepState, gridDenom());
    setStepCursorBeat(stepState.cursorBeat);
  }
  function stepBackspace() {
    const r = stepBack(stepState, gridDenom());
    stepState = r.state;
    setStepCursorBeat(stepState.cursorBeat);
    const cell = cellIdxAt(r.removeBeat);
    const remaining = props.clip.notes.filter((n) => cellIdxAt(n.start_beats) !== cell);
    if (remaining.length !== props.clip.notes.length) {
      clearSelection();
      commitNotes(remaining);
    }
  }

  // Voice edges shared by MIDI + musical typing.
  function voiceOn(pitch: number, velocity: number) {
    // Re-strike a pedal-held or already-down pitch cleanly (drop then re-add).
    if (liveSustained.delete(pitch) || liveHeld.has(pitch)) liveHeld.delete(pitch);
    liveHeld.set(pitch, velocity);
    reconcileLive();
    if (!stepEntry()) return;
    if (inPitchRange(pitch)) writeStepped(pitch, velocity);
    else warnOutsidePitchRange(1);
  }
  function voiceOff(pitch: number) {
    const v = liveHeld.get(pitch);
    liveHeld.delete(pitch);
    if (livePedalDown && v !== undefined) liveSustained.set(pitch, v);
    reconcileLive();
    if (stepEntry()) releaseStepped(pitch);
  }
  function livePedal(down: boolean) {
    if (down) {
      livePedalDown = true;
      return;
    }
    if (!livePedalDown) return;
    livePedalDown = false;
    liveSustained.clear();
    reconcileLive();
  }
  function stopLiveVoicing() {
    liveHeld.clear();
    liveSustained.clear();
    livePedalDown = false;
    preview.setBend(0);
    preview.stopAll();
  }

  /** Live MIDI forwarded by the App when this roll's track isn't the armed
   *  recording target (the App enforces that precedence, so no double-voicing). */
  function handleIncomingMidi(ev: MidiEvent) {
    if (ev.kind === "bend") {
      preview.setBend(pitchBendSemitones(ev.bend));
      return;
    }
    if (ev.kind === "cc") {
      if (ev.controller === 64) livePedal(ev.value >= SUSTAIN_DOWN_THRESHOLD);
      return;
    }
    if (ev.kind === "on") voiceOn(ev.note, midiVelocityToUnit(ev.velocity));
    else voiceOff(ev.note);
  }
  onMount(() => props.onRegisterMidi?.(handleIncomingMidi));
  onCleanup(() => {
    props.onRegisterMidi?.(null);
    stopLiveVoicing();
  });

  // Computer-keyboard musical typing (task 4). Off by default so letter keys
  // keep their normal shortcut meaning; the header's ⌨ toggle turns it on.
  const [musicalTyping, setMusicalTyping] = createSignal(false);
  const [typingOctave, setTypingOctave] = createSignal(0);
  // key char (lowercased) -> the pitch it started, so key-up releases the same
  // note even if the octave was shifted while it was held.
  const typingHeld = new Map<string, number>();
  function onTypingKeyUp(e: KeyboardEvent) {
    const k = e.key.toLowerCase();
    const pitch = typingHeld.get(k);
    if (pitch !== undefined) {
      typingHeld.delete(k);
      voiceOff(pitch);
    }
  }

  /** Delete every note whose body lies under the cursor (matching pitch row,
   *  with a beat inside [start, start+length)). Drives the right-drag eraser —
   *  called per move, recomputing from the live notes so deleted ones don't
   *  come back and fast drags don't re-trigger on the same note. */
  function eraseAt(e: PointerEvent) {
    const { beat, pitch } = eventToCell(e);
    const drop = new Set<number>();
    props.clip.notes.forEach((n, i) => {
      if (
        n.pitch === pitch &&
        beat >= n.start_beats - 1e-9 &&
        beat < n.start_beats + n.length_beats
      ) {
        drop.add(i);
      }
    });
    if (drop.size === 0) return;
    commitNotes(props.clip.notes.filter((_, i) => !drop.has(i)));
    clearSelection();
  }

  // Middle-click pan state. Mirrors Arrangement's hand-tool gesture (sprint
  // 324). Lives outside the Drag union because it concurrently coexists with
  // hover-pitch tracking and shouldn't block other event handlers.
  let panStart: { x: number; y: number; sx: number; sy: number } | null = null;
  let gridRef: HTMLDivElement | undefined;
  // The note/grid layer inside the scroll viewport. The ruler is a sticky
  // sibling that occupies `RULER_HEIGHT` of flow above it, so pointer maths
  // must be relative to *this* element, not the scroll container.
  let gridContentRef: HTMLDivElement | undefined;
  let keysScrollRef: HTMLDivElement | undefined;

  onMount(() => {
    if (!gridRef) return;
    setViewportWidth(gridRef.clientWidth);
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(() => {
      if (gridRef) setViewportWidth(gridRef.clientWidth);
    });
    observer.observe(gridRef);
    onCleanup(() => observer.disconnect());
  });

  // Open on the notes. An empty phrase opens on the rows that suit its sound,
  // and drum view on the kick and snare rows.
  function centreOnOpeningPitch() {
    requestAnimationFrame(() => {
      if (!gridRef) return;
      const pitch = props.drumView ? DRUM_FOCUS_PITCH : openingPitch(props.clip.notes, range(), DRUM_FOCUS_PITCH);
      const viewportH = gridRef.clientHeight;
      gridRef.scrollTop = Math.max(0, pitchToY(pitch) - viewportH / 2 + rowHeight() / 2);
      if (keysScrollRef) keysScrollRef.scrollTop = gridRef.scrollTop;
    });
  }
  createEffect(on(clipId, () => {
    setStepRowChoice(null);
    centreOnOpeningPitch();
  }, { defer: true }));

  // Drum view auto-enables step mode (drum-grid UX) — flip stepMode on when
  // the view turns on, but only on transitions (don't fight the user if they
  // turn step mode off while drum view is on).
  createEffect((prev: boolean | undefined) => {
    const dv = !!props.drumView;
    if (dv && !prev) setStepMode(true);
    return dv;
  });
  // When drum view toggles on, scroll the kick/snare rows into the middle.
  createEffect((prev: boolean | undefined) => {
    const dv = !!props.drumView;
    if (dv && !prev && gridRef) {
      requestAnimationFrame(() => {
        if (!gridRef) return;
        const targetY = pitchToY(DRUM_FOCUS_PITCH);
        const viewportH = gridRef.clientHeight;
        gridRef.scrollTop = Math.max(0, targetY - viewportH / 2 + rowHeight() / 2);
        if (keysScrollRef) keysScrollRef.scrollTop = gridRef.scrollTop;
      });
    }
    return dv;
  });

  // While playing, the view follows the playhead inside this clip's span,
  // until the person scrolls away.
  const follow = createPlayheadFollow();
  createEffect(on(() => props.isPlaying, (playing) => { if (playing) follow.restart(); }));
  createEffect(() => {
    const beats = props.playheadBeats;
    if (!props.isPlaying || !gridRef) return;
    if (beats < -1e-6 || beats > totalBeats() + 1e-6) return;
    const to = follow.step({ scrollLeft: gridRef.scrollLeft, width: gridRef.clientWidth, covered: 0 }, beats * props.pixelsPerBeat);
    if (to == null) return;
    gridRef.scrollLeft = to;
    follow.landed(gridRef.scrollLeft);
  });

  function syncKeysScroll() {
    if (gridRef && keysScrollRef) {
      keysScrollRef.scrollTop = gridRef.scrollTop;
      setViewportLeft(gridRef.scrollLeft);
      setViewportWidth(gridRef.clientWidth);
    }
  }

  /** True after the person zoomed this phrase. The roll then keeps their
   *  zoom when the phrase's length changes. */
  let zoomedByHand = false;
  /** Zoom so the phrase and a little room after it fill the roll's width.
   *  A clip that repeats a short phrase does not open as a long ruler. */
  function fitToPhrase() {
    if (zoomedByHand || !props.onSetZoom || !gridRef) return;
    const width = gridRef.clientWidth;
    if (width <= 0) return;
    const phraseBars = phraseLengthBars();
    const shown = phraseBars == null ? totalBeats() : rollViewBeats(phraseBars * props.beatsPerBar, totalBeats(), props.beatsPerBar);
    props.onSetZoom((width - 8) / Math.max(1, shown));
  }
  const phraseBeats = createMemo(totalBeats);
  createEffect(on(clipId, () => { zoomedByHand = false; setTimeout(fitToPhrase, 0); }));
  createEffect(on(phraseBeats, () => setTimeout(fitToPhrase, 0), { defer: true }));

  /** Zoom by `factor`, keeping the beat under `anchorClientX` stationary.
   *  The App applies (and clamps) the new pixels-per-beat synchronously, so
   *  the corrected scrollLeft can be computed right after the callback. */
  function zoomBy(factor: number, anchorClientX: number) {
    zoomedByHand = true;
    if (!props.onZoomBy || !gridRef || !gridContentRef) return;
    const prev = props.pixelsPerBeat;
    const rect = gridContentRef.getBoundingClientRect();
    const beatAtCursor = (anchorClientX - rect.left) / prev;
    props.onZoomBy(factor);
    const next = props.pixelsPerBeat;
    if (next === prev) return;
    const viewport = gridRef.getBoundingClientRect();
    gridRef.scrollLeft = Math.max(
      0,
      beatAtCursor * next - (anchorClientX - viewport.left),
    );
  }

  /** Scale ROW_HEIGHT by `factor`, keeping the pitch under `anchorClientY`
   *  stationary (sprint 589 vertical zoom). Clamped to sane bounds. */
  function zoomRows(factor: number, anchorClientY: number) {
    if (!gridRef || !gridContentRef) return;
    const prev = rowHeight();
    const next = Math.max(MIN_ROW_HEIGHT, Math.min(MAX_ROW_HEIGHT, prev * factor));
    if (next === prev) return;
    const rect = gridContentRef.getBoundingClientRect();
    const pitch = rowLayout().yToPitch(anchorClientY - rect.top);
    const oldTop = pitchToY(pitch);
    setRowHeight(next);
    gridRef.scrollTop = Math.max(0, gridRef.scrollTop + pitchToY(pitch) - oldTop);
    syncKeysScroll();
  }

  /** ⌘/Ctrl-wheel zooms horizontally (trackpad pinches arrive as ctrl+wheel with
   *  small fractional deltas, discrete notches as ±100ish — exp smooths both).
   *  Add Shift for vertical (row-height) zoom. Plain wheel falls through to the
   *  browser's scroll. */
  function onGridWheel(e: WheelEvent) {
    if (!(e.ctrlKey || e.metaKey)) return;
    if (e.shiftKey) {
      e.preventDefault();
      zoomRows(Math.exp(-e.deltaY * 0.01), e.clientY);
      return;
    }
    if (!props.onZoomBy) return;
    e.preventDefault();
    zoomBy(Math.exp(-e.deltaY * 0.01), e.clientX);
  }

  /** Frame the selected notes (or all content when nothing is selected) on both
   *  axes: fit their pitch span to the row height and their beat span to the
   *  horizontal zoom, then scroll to centre them. Bound key F + a header button. */
  function zoomToSelection() {
    const sel = selection();
    const notes = (
      sel.size > 0 ? [...sel].map((i) => props.clip.notes[i]) : props.clip.notes
    ).filter((n): n is Note => !!n && !n.muted);
    if (notes.length === 0 || !gridRef) return;
    let loP = Infinity, hiP = -Infinity, loB = Infinity, hiB = -Infinity;
    for (const n of notes) {
      loP = Math.min(loP, n.pitch);
      hiP = Math.max(hiP, n.pitch);
      loB = Math.min(loB, n.start_beats);
      hiB = Math.max(hiB, n.start_beats + n.length_beats);
    }
    const viewH = Math.max(1, gridRef.clientHeight - RULER_HEIGHT);
    const viewW = Math.max(1, gridRef.clientWidth);
    const rows = hiP - loP + 1 + 4; // pad two rows above and below
    setRowHeight(Math.max(MIN_ROW_HEIGHT, Math.min(MAX_ROW_HEIGHT, viewH / rows)));
    const beatsSpan = Math.max(minLength(), hiB - loB) * 1.1;
    zoomedByHand = true;
    if (props.onZoomBy) props.onZoomBy((viewW / beatsSpan) / props.pixelsPerBeat);
    // Scroll after the new zoom/row-height have been applied to the layout.
    requestAnimationFrame(() => {
      if (!gridRef) return;
      const midY = pitchToY((loP + hiP) / 2) + rowHeight() / 2;
      gridRef.scrollTop = Math.max(0, midY - (gridRef.clientHeight - RULER_HEIGHT) / 2);
      gridRef.scrollLeft = Math.max(0, loB * props.pixelsPerBeat - viewW * 0.05);
    });
  }

  // WKWebView (Tauri on macOS) reports trackpad pinch through the
  // nonstandard gesture events rather than ctrl+wheel — `scale` is
  // cumulative, so each step applies the ratio against the previous one.
  onMount(() => {
    const el = gridRef;
    if (!el) return;
    let lastScale = 1;
    const onStart = (e: Event) => {
      lastScale = 1;
      e.preventDefault();
    };
    const onChange = (e: Event) => {
      e.preventDefault();
      const g = e as Event & { scale?: number; clientX?: number };
      if (typeof g.scale !== "number" || g.scale <= 0) return;
      zoomBy(g.scale / lastScale, g.clientX ?? 0);
      lastScale = g.scale;
    };
    el.addEventListener("gesturestart", onStart);
    el.addEventListener("gesturechange", onChange);
    onCleanup(() => {
      el.removeEventListener("gesturestart", onStart);
      el.removeEventListener("gesturechange", onChange);
    });
  });

  function rowToPitch(row: number): number {
    return MAX_PITCH - row;
  }

  function pitchToY(pitch: number): number {
    return rowLayout().pitchToY(pitch);
  }

  /** Pointer position in grid *content* pixels — i.e. relative to the
   *  note/grid layer's top-left. The element scrolls with the content, so its
   *  client rect already folds in the scroll offset *and* the ruler's height. */
  function eventToGridXY(e: MouseEvent | PointerEvent): { x: number; y: number } {
    if (!gridContentRef) return { x: 0, y: 0 };
    const rect = gridContentRef.getBoundingClientRect();
    return { x: e.clientX - rect.left, y: e.clientY - rect.top };
  }

  function eventToCell(e: MouseEvent | PointerEvent): { beat: number; pitch: number } {
    const { x, y } = eventToGridXY(e);
    const beat = Math.max(0, x / props.pixelsPerBeat);
    return { beat, pitch: rowLayout().yToPitch(y) };
  }

  /** Commit a notes edit. Pass an array to replace the notes wholesale, or an
   *  updater `(prev) => next` to derive them from the freshest clip at apply
   *  time — the latter is what burst writers (step erase, chord step-entry) use
   *  so a run of synchronous commits each sees the prior one, without a shadow
   *  array to bridge the Solid prop round-trip. */
  function commitNotes(next: Note[] | ((prev: Note[]) => Note[])) {
    emitClipChange((prev) => ({
      ...prev,
      notes: typeof next === "function" ? next(prev.notes) : next,
    }));
  }

  /** The notes a dock button click acts on: the selection, or every note. */
  const gestureTargets = () => gestureClickTargets(selection(), props.clip.notes.length);

  /** The dock's words for {@link gestureTargets}. */
  const gestureTargetLabel = () => {
    const selected = selection().size;
    if (selected > 0) return selected === 1 ? "1 note selected" : `${selected} notes selected`;
    const count = props.clip.notes.length;
    return count === 1 ? "1 note" : `All ${count} notes`;
  };

  function toggleGestureOnTargets(gesture: NoteGesture) {
    const targets = gestureTargets();
    if (targets.size === 0) return;
    props.onBeginNoteEdit?.();
    commitNotes(toggleNoteGesture(props.clip.notes, targets, gesture));
  }

  function addGestureByDrop(gesture: NoteGesture, droppedIndex: number) {
    const targets = gestureDropTargets(selection(), droppedIndex);
    props.onBeginNoteEdit?.();
    commitNotes(props.clip.notes.map((note, index) =>
      targets.has(index) ? addNoteGesture(note, gesture) : note,
    ));
  }

  function noteIndexAtPoint(clientX: number, clientY: number): number | null {
    if (!gridContentRef || clientX < 0 || clientY < 0) return null;
    const element = document.elementFromPoint(clientX, clientY);
    const note = element?.closest<HTMLElement>("[data-note-index]");
    if (!note || !gridContentRef.contains(note)) return null;
    const index = Number(note.dataset.noteIndex);
    return Number.isInteger(index) && props.clip.notes[index] ? index : null;
  }

  function hoverGestureAt(clientX: number, clientY: number) {
    setGestureHoverIndex(noteIndexAtPoint(clientX, clientY));
  }

  function dropGestureAt(gesture: NoteGesture, clientX: number, clientY: number) {
    const index = noteIndexAtPoint(clientX, clientY);
    setGestureHoverIndex(null);
    if (index !== null) addGestureByDrop(gesture, index);
  }

  const INSTRUMENT_MIME = "application/x-lovelace-instrument";
  const EFFECT_MIME = "application/x-lovelace-effect";
  const EFFECT_CHAIN_MIME = "application/x-lovelace-effect-chain";
  const PATTERN_MIME = "application/x-lovelace-pattern";
  function assetDropKind(event: DragEvent) {
    const types = Array.from(event.dataTransfer?.types ?? []);
    if (types.includes(INSTRUMENT_MIME)) return "instrument" as const;
    if (types.includes(EFFECT_CHAIN_MIME)) return "chain" as const;
    if (types.includes(EFFECT_MIME)) return "effect" as const;
    if (types.includes(PATTERN_MIME)) return "pattern" as const;
    return null;
  }
  function onRollAssetDragOver(event: DragEvent) {
    if (event.dataTransfer?.types.includes(NOTE_GESTURE_MIME)) return;
    if (!assetDropKind(event)) return;
    event.preventDefault();
    event.dataTransfer!.dropEffect = "copy";
    setAssetDragOver(true);
  }
  function onRollAssetDrop(event: DragEvent) {
    setAssetDragOver(false);
    const kind = assetDropKind(event);
    if (!kind) return;
    event.preventDefault();
    const transfer = event.dataTransfer!;
    if (kind === "instrument") props.onDropInstrument?.(transfer.getData(INSTRUMENT_MIME));
    if (kind === "effect") props.onDropEffect?.(transfer.getData(EFFECT_MIME));
    if (kind === "chain") props.onDropEffectChain?.(transfer.getData(EFFECT_CHAIN_MIME));
    if (kind === "pattern") props.onDropPattern?.(transfer.getData(PATTERN_MIME));
  }

  /** Merge `patch` into the note at `idx` (one commit / undo step). */
  function patchNote(idx: number, patch: Partial<Note>) {
    commitNotes(props.clip.notes.map((n, i) => (i === idx ? { ...n, ...patch } : n)));
  }

  /** Set / clear one per-note attribute (Tier 1.2). `undefined` removes the key;
   *  an emptied map is dropped so the note round-trips byte-identically to a
   *  plain note. `velocity` keeps its own typed field — it never lives here. */
  function setNoteAttr(idx: number, key: string, value: number | undefined) {
    const n = props.clip.notes[idx];
    if (!n) return;
    const attrs: Record<string, number> = { ...(n.attributes ?? {}) };
    if (value === undefined) delete attrs[key];
    else attrs[key] = value;
    patchNote(idx, { attributes: Object.keys(attrs).length ? attrs : undefined });
  }

  /** Set / clear one attribute of the one selected note. */
  function setSoleNoteAttr(key: string, value: number | undefined) {
    const idx = soleSelectedIdx();
    if (idx !== null) setNoteAttr(idx, key, value);
  }

  function onGridPointerDown(e: PointerEvent) {
    // A press on the grid dismisses any open header dropdown (the menus
    // themselves stopPropagation, so this only fires for outside clicks).
    closeHeaderMenus();
    if (e.button === 0 || e.button === 2) openPointerUndoStep();
    // ⌥ with either button scrubs. A two-finger trackpad click can arrive as
    // a left click, and ⌥ means listen, never draw.
    const scrubs = e.altKey && (e.button === 2 || (e.button === 0 && !e.shiftKey && !e.metaKey && !e.ctrlKey));
    if (scrubs) {
      e.preventDefault();
      setDrag({ kind: "scrub" });
      updateScrub(eventToGridXY(e).x / props.pixelsPerBeat);
      startWindowPointerTracking(e);
      return;
    }
    if (e.button === 2) {
      // Right-button drag on empty grid (right-clicks on notes are handled by
      // the note itself and never reach here). The matching onContextMenu
      // suppresses the native menu so the drag isn't interrupted.
      e.preventDefault();
      // Right-drag erases notes the cursor passes over. A right press
      // outside the selection lets go of it, as a left press does.
      setSelection(new Set<number>());
      setDrag({ kind: "erase" });
      eraseAt(e);
      startWindowPointerTracking(e);
      return;
    }
    if (e.button !== 0) return;
    e.preventDefault();
    if (e.shiftKey || e.metaKey || e.ctrlKey) {
      // Rubber-band select. Shift-drag *adds* intersecting notes to the
      // current selection; ⌘-drag (Ctrl on non-mac) starts a fresh one.
      const { x, y } = eventToGridXY(e);
      const base = e.shiftKey ? selection() : new Set<number>();
      setDrag({ kind: "marquee", x0: x, y0: y, baseSelection: base });
      if (!e.shiftKey) clearSelection();
      setMarqueeRect({ x, y, w: 0, h: 0 });
      startWindowPointerTracking(e);
      return;
    }
    // Draw a note (or, in chord mode, a whole chord) in the cell under the
    // pointer. Dragging right stretches it to the cell under the pointer. Step
    // mode gives a one-cell note, normal mode the last-drawn length and
    // velocity.
    const { beat, pitch } = eventToCell(e);
    const startCell = Math.min(cellUnderPointer(beat, gridDenom()), cellUnderPointer(latestStart(), gridDenom()));
    const startBeats = cellStartBeats(startCell, gridDenom());
    const length = Math.min(
      stepMode() ? fallbackNoteLength(gridDenom()) : inheritedNoteLength(lastLength(), gridDenom()),
      totalBeats() - startBeats,
    );
    const velocity = inheritedNoteVelocity(lastVelocity());
    const stamped = stampPitches(pitch);
    const pitches = stamped.filter(inPitchRange);
    warnOutsidePitchRange(stamped.length - pitches.length);
    if (pitches.length === 0) return;
    const base = props.clip.notes.length;
    const added: Note[] = pitches.map((p) => ({
      pitch: p,
      start_beats: startBeats,
      length_beats: length,
      velocity,
    }));
    commitNotes([...props.clip.notes, ...added]);
    const newIndices = added.map((_, k) => base + k);
    setSelection(new Set<number>(newIndices));
    // Audition what was just placed (the whole chord in chord mode). The voices
    // hold while the note is stretched and release on pointer-up.
    soundNotes(new Map(added.map((n) => [n.pitch, { velocity: n.velocity, pan: n.attributes?.pan ?? 0 }])));
    setDrag({
      kind: "draw", drawn: added.map((n, k) => ({ index: base + k, pitch: n.pitch })), startCell, clickLength: length, stretched: false, length,
      pointerStartX: e.clientX, pointerStartY: e.clientY, startPitch: pitch, mode: null, pitchShift: 0,
    });
    startWindowPointerTracking(e);
  }

  /** Velocity at a vertical position inside the strip (0 at the bottom, 1 at
   *  the top). */
  function velAtY(clientY: number, stripTop: number): number {
    return Math.max(0, Math.min(1, 1 - (clientY - stripTop) / VELOCITY_STRIP_HEIGHT));
  }

  /** Shift-drag in the velocity strip (whether you start on a bar or between
   *  bars) draws a velocity ramp. Bars without Shift fall through to the
   *  single/multi handler. */
  function onVelStripPointerDown(e: PointerEvent) {
    if (!e.shiftKey) return;
    e.preventDefault();
    openPointerUndoStep();
    const rect = (e.currentTarget as HTMLElement).getBoundingClientRect();
    setDrag({
      kind: "velRamp",
      stripTop: rect.top,
      stripLeft: rect.left,
      anchorX: e.clientX - rect.left,
      anchorVel: velAtY(e.clientY, rect.top),
    });
    startWindowPointerTracking(e);
    applyVelRamp(e.clientX, e.clientY, e.clientX - rect.left, velAtY(e.clientY, rect.top), rect.left, rect.top);
  }

  function applyVelRamp(
    clientX: number,
    clientY: number,
    anchorX: number,
    anchorVel: number,
    stripLeft: number,
    stripTop: number,
  ) {
    const lane = expressionLane();
    const curX = clientX - stripLeft;
    const curVel = velAtY(clientY, stripTop);
    const lo = Math.min(anchorX, curX);
    const hi = Math.max(anchorX, curX);
    const denom = curX - anchorX;
    const notes = props.clip.notes.map((n) => {
      const nx = n.start_beats * props.pixelsPerBeat;
      if (nx < lo - 0.5 || nx > hi + 0.5) return n;
      const t = Math.abs(denom) < 0.5 ? 1 : (nx - anchorX) / denom;
      const v = Math.max(0, Math.min(1, anchorVel + (curVel - anchorVel) * t));
      return laneWrite(n, lane, v);
    });
    commitNotes(notes);
  }

  function onVelocityBarPointerDown(e: PointerEvent, idx: number) {
    if (e.shiftKey) return; // Shift-drag is owned by the strip's ramp handler
    e.stopPropagation();
    e.preventDefault();
    openPointerUndoStep();
    // Grab a bar that's part of a multi-selection and every selected note
    // moves by the same amount, keeping their differences.
    const grp = isSelected(idx) && selection().size > 1 ? [...selection()] : [idx];
    if (!isSelected(idx)) selectOnly(idx);
    const lane = expressionLane();
    const origins = grp.flatMap((index) => {
      const note = props.clip.notes[index];
      return note ? [{ index, value: laneDisplay(note, lane) }] : [];
    });
    setDrag({ kind: "velocity", noteIndex: idx, pointerStartY: e.clientY, origins });
    startWindowPointerTracking(e);
  }

  /** Move every grabbed note's lane value by the pointer's vertical travel
   *  since the press: the strip's full height is the whole 0..1 range. */
  function applyVelocityDrag(clientY: number, d: { noteIndex: number; pointerStartY: number; origins: { index: number; value: number }[] }) {
    const lane = expressionLane();
    const delta = (d.pointerStartY - clientY) / VELOCITY_STRIP_HEIGHT;
    const next = new Map(d.origins.map((o) => [o.index, Math.max(0, Math.min(1, o.value + delta))]));
    commitNotes(props.clip.notes.map((n, i) => {
      const v = next.get(i);
      return v === undefined ? n : laneWrite(n, lane, v);
    }));
    // On the velocity lane, the value you just set is what the next placed note
    // inherits (FL). Other lanes don't feed note inheritance.
    const grabbed = next.get(d.noteIndex);
    if (lane.kind === "velocity" && grabbed !== undefined) setLastVelocity(grabbed);
  }

  function onNotePointerDown(e: PointerEvent, idx: number, mode: "move" | "resize") {
    // Stop the press reaching the grid (so a right-click on a note opens the
    // note menu rather than starting the grid eraser). For the right button we
    // start no drag at all — selection + menu are handled by onNoteContextMenu.
    e.stopPropagation();
    if (e.button !== 0) return;
    const pressed = props.clip.notes[idx];
    if (!pressed) return;
    e.preventDefault();
    openPointerUndoStep();
    if (e.shiftKey && mode === "move") {
      // Shift+click toggles a note in/out of the selection (no drag).
      toggleInSelection(idx);
      return;
    }
    if (mode === "move" && stepMode()) {
      // Step mode: clicking a note removes it (the toggle-off half of step
      // editing). The resize handle still works for lengthening a step.
      // Dragging continues as an erase gesture over subsequent cells.
      const removed = props.clip.notes[idx];
      commitNotes(props.clip.notes.filter((_, i) => i !== idx));
      clearSelection();
      if (removed) {
        setDrag({ kind: "stepErase" });
        startWindowPointerTracking(e);
      }
      return;
    }
    // Plain click on an unselected note selects only it; clicking a note that's
    // already part of the selection keeps the selection so the whole group can
    // be dragged together.
    if (!isSelected(idx)) {
      const previousTop = pitchToY(pressed.pitch);
      if (detailNoteIndex() !== null) {
        cancelAnimationFrame(zoomFrame);
        setDetailNoteIndex(null); setDetailZoom(0); zoomTarget = 0;
      }
      selectOnly(idx);
      if (gridRef) {
        gridRef.scrollTop += pitchToY(pressed.pitch) - previousTop;
        syncKeysScroll();
      }
    }

    if (mode === "move") {
      let anchorIndex = idx;
      if (e.altKey) {
        // ⌥-drag — duplicate the selection in place and drag the *copies*,
        // leaving the originals untouched (the standard DAW copy gesture).
        const src = notesAt([...selection()].sort((a, b) => a - b));
        const copies = src.map(({ note }) => ({ ...note }));
        const base = props.clip.notes.length;
        commitNotes([...props.clip.notes, ...copies]);
        const newIndices = copies.map((_, k) => base + k);
        setSelection(new Set<number>(newIndices));
        anchorIndex = base + src.findIndex(({ index }) => index === idx);
      }
      const sel = selection();
      const origins = notesAt(sel).map(({ index, note }) => ({
        index,
        startBeats: note.start_beats,
        pitch: note.pitch,
      }));
      setDrag({
        kind: "move",
        origins,
        pointerStartX: e.clientX,
        pointerStartGridY: eventToGridXY(e).y,
        pitchAtY: detailNoteIndex() === idx
          ? ((height: number) => (y: number) => MAX_PITCH - Math.floor(y / height))(rowHeight())
          : rowLayout().yToPitch,
        altAtStart: e.altKey,
        anchorIndex,
        lastPreviewPitch: props.clip.notes[anchorIndex]?.pitch ?? -1,
      });
    } else {
      setDrag({
        kind: "resize",
        origins: notesAt(selection()).map(({ index, note }) => ({
          index,
          length: note.length_beats,
        })),
        originLength: pressed.length_beats,
        pointerStartX: e.clientX,
      });
    }
    startWindowPointerTracking(e);
  }

  function onPanPointerDown(e: PointerEvent) {
    // A press in the grid gives it the keyboard, so note keys reach it and not
    // a field, such as the phrase length, that had focus.
    if (gridRef && document.activeElement !== gridRef && !(e.target as Element).closest?.("input, textarea, select, button")) {
      gridRef.focus({ preventScroll: true });
    }
    if (e.button !== 1 || !gridRef) return;
    e.preventDefault();
    panStart = {
      x: e.clientX,
      y: e.clientY,
      sx: gridRef.scrollLeft,
      sy: gridRef.scrollTop,
    };
    startWindowPointerTracking(e);
  }

  function onGridPointerMove(e: PointerEvent) {
    // The same event bubbles to window during a gesture; only window should
    // apply it. With no gesture active, the grid still owns hover feedback.
    if (activePointerId !== null) return;
    onPointerMove(e);
  }

  function onPointerMove(e: PointerEvent) {
    if (panStart && gridRef) {
      gridRef.scrollLeft = panStart.sx - (e.clientX - panStart.x);
      gridRef.scrollTop = panStart.sy - (e.clientY - panStart.y);
      return;
    }
    const d = drag();
    if (!d) {
      setHoverPitch(eventToCell(e).pitch);
      return;
    }
    const beatsPerPx = 1 / props.pixelsPerBeat;

    if (d.kind === "move") {
      const dxRaw = (e.clientX - d.pointerStartX) * beatsPerPx;
      // Rows crossed = (row under cursor now) − (row under cursor at press).
      // Flooring both ends, rather than rounding the pixel delta, means the
      // note shifts exactly when the cursor enters the next row.
      const dyRows =
        d.pitchAtY(d.pointerStartGridY) -
        d.pitchAtY(eventToGridXY(e).y);
      // Modifier locks while dragging:
      //   Shift held  → pitch is locked (vertical motion ignored)
      //   ⌘ / Ctrl    → time is locked (horizontal motion ignored)
      //   ⌥ pressed mid-drag → fine grid (16× the visible grid) for sub-grid
      //     placement. ⌥ held *since* the press means "this is a copy-drag"
      //     instead, so it keeps the full grid until released and re-pressed.
      const lockPitch = e.shiftKey;
      const lockTime = e.metaKey || e.ctrlKey;
      const free = e.altKey && !d.altAtStart;
      if (!e.altKey && d.altAtStart) d.altAtStart = false;
      // Snap the *delta* (anchored on the first note) so the group keeps shape.
      const [anchor] = d.origins;
      if (!anchor) return;
      const toGrid = free ? fineSnap : snap;
      const dx = lockTime
        ? 0
        : clampShiftToLatest(
            d.origins.map((o) => o.startBeats),
            toGrid(Math.max(0, anchor.startBeats + dxRaw)) - anchor.startBeats,
            latestStart(),
          );
      const byIndex = new Map(d.origins.map((o) => [o.index, o]));
      const notes = props.clip.notes.map((n, i) => {
        const o = byIndex.get(i);
        if (!o) return n;
        const newPitch = lockPitch || dyRows === 0
          ? o.pitch
          : snapPitch(Math.max(MIN_PITCH, Math.min(MAX_PITCH, o.pitch - dyRows)));
        return {
          ...n,
          start_beats: Math.max(0, o.startBeats + dx),
          pitch: newPitch,
        };
      });
      commitNotes(notes);
      // Audition the grabbed note when it lands on a new row, so dragging a
      // melody around is audible. Horizontal moves stay silent.
      const moved = notes[d.anchorIndex];
      if (moved && moved.pitch !== d.lastPreviewPitch) {
        d.lastPreviewPitch = moved.pitch;
        soundNotes(new Map([[moved.pitch, { velocity: moved.velocity, pan: moved.attributes?.pan ?? 0 }]]));
      }
    } else if (d.kind === "draw") {
      if (d.mode == null) {
        const dx = Math.abs(e.clientX - d.pointerStartX), dy = Math.abs(e.clientY - d.pointerStartY);
        if (Math.max(dx, dy) < DRAW_MODE_PICK_PX) return;
        d.mode = dx >= dy ? "length" : "pitch";
      }
      if (d.mode === "pitch") {
        const wanted = eventToCell(e).pitch - d.startPitch;
        // The whole chord moves together and stays inside the roll.
        const pressedPitches = d.drawn.map((n) => n.pitch);
        const low = Math.min(...pressedPitches), high = Math.max(...pressedPitches);
        const shift = Math.max(MIN_PITCH - low, Math.min(MAX_PITCH - high, wanted));
        if (shift === d.pitchShift) return;
        d.pitchShift = shift;
        const drawn = new Map(d.drawn.map(({ index, pitch }) => [index, pitch + shift]));
        const notes = props.clip.notes.map((n, i) => {
          const pitch = drawn.get(i);
          return pitch === undefined ? n : { ...n, pitch };
        });
        commitNotes(notes);
        soundNotes(new Map(d.drawn.flatMap(({ index }) => {
          const n = notes[index];
          return n ? [[n.pitch, { velocity: n.velocity, pan: n.attributes?.pan ?? 0 }] as const] : [];
        })));
        return;
      }
      const pointerCell = cellUnderPointer(eventToCell(e).beat, gridDenom());
      if (pointerCell !== d.startCell) d.stretched = true;
      const length = d.stretched
        ? drawnNoteLength(d.startCell, pointerCell, gridDenom(), totalBeats())
        : d.clickLength;
      if (length === d.length) return;
      d.length = length;
      const drawn = new Set(d.drawn.map((n) => n.index));
      commitNotes(props.clip.notes.map((n, i) => (drawn.has(i) ? { ...n, length_beats: length } : n)));
    } else if (d.kind === "resize") {
      const dx = (e.clientX - d.pointerStartX) * beatsPerPx;
      // ⌥ while resizing sizes on the fine grid (16× finer, one fine step as
      // the floor); otherwise snap, with the grid cell as the floor.
      const newLength = e.altKey
        ? Math.max(1 / fineDenom(), fineSnap(d.originLength + dx))
        : Math.max(minLength(), snap(d.originLength + dx));
      const delta = newLength - d.originLength;
      const floor = e.altKey ? 1 / fineDenom() : minLength();
      const origins = new Map(d.origins.map((o) => [o.index, o.length]));
      const notes = props.clip.notes.map((n, i) => {
        const length = origins.get(i);
        return length === undefined
          ? n
          : { ...n, length_beats: Math.max(floor, length + delta) };
      });
      commitNotes(notes);
      // Resizing a note sets the length the *next* note inherits (FL).
      setLastLength(newLength);
    } else if (d.kind === "velocity") {
      applyVelocityDrag(e.clientY, d);
    } else if (d.kind === "velRamp") {
      applyVelRamp(e.clientX, e.clientY, d.anchorX, d.anchorVel, d.stripLeft, d.stripTop);
    } else if (d.kind === "marquee") {
      const { x, y } = eventToGridXY(e);
      const rx = Math.min(d.x0, x);
      const ry = Math.min(d.y0, y);
      const rw = Math.abs(x - d.x0);
      const rh = Math.abs(y - d.y0);
      setMarqueeRect({ x: rx, y: ry, w: rw, h: rh });
      const next = new Set<number>(d.baseSelection);
      props.clip.notes.forEach((n, i) => {
        const nx0 = n.start_beats * props.pixelsPerBeat;
        const nx1 = nx0 + Math.max(4, n.length_beats * props.pixelsPerBeat);
        const ny0 = pitchToY(n.pitch);
        const ny1 = ny0 + rowLayout().heightForPitch(n.pitch);
        const intersects = nx0 < rx + rw && nx1 > rx && ny0 < ry + rh && ny1 > ry;
        if (intersects) next.add(i);
      });
      setSelection(next);
    } else if (d.kind === "stepErase") {
      const { beat, pitch } = eventToCell(e);
      const cellIdx = cellUnderPointer(beat, gridDenom());
      const pitches = stampPitches(pitch);
      if (pitches.length === 0) return;
      const denom = gridDenom();
      // Skip a commit when cursor jitter stays inside an already-empty cell.
      // The updater still folds over the freshest notes so fast erase moves
      // cannot resurrect a note from stale props.
      const cur = props.clip.notes;
      const needsWork = pitches.some(
        (p) => noteIndicesAtCell(cur, p, cellIdx, denom).length > 0,
      );
      if (!needsWork) return;
      commitNotes((prev) => {
        let notes = prev;
        for (const p of pitches) {
          const drop = new Set(noteIndicesAtCell(notes, p, cellIdx, denom));
          if (drop.size > 0) notes = notes.filter((_, i) => !drop.has(i));
        }
        return notes;
      });
      clearSelection();
    } else if (d.kind === "scrub") {
      updateScrub(eventToGridXY(e).x / props.pixelsPerBeat);
    } else if (d.kind === "erase") {
      eraseAt(e);
    }
  }

  /** Stop the active drag and the motion brush without applying any more of
   *  them. The notes they were editing stay as they are. */
  function cancelNoteGestures() {
    motionBrushController.cancel();
    if (!drag()) return;
    onPointerUp();
    closePointerUndoStep();
  }

  function onPointerUp() {
    stopWindowPointerTracking();
    const d = drag();
    // A note drawn by a drag sets the length the next clicked note takes.
    if (d?.kind === "draw" && d.stretched) setLastLength(d.length);
    if (d?.kind === "scrub") endScrub();
    // Release any placement / drag preview voices (scrub cleans up its own).
    else if (d) preview.stopAll();
    setDrag(null);
    setMarqueeRect(null);
    panStart = null;
  }

  function nudgeSelected(dBeats: number, dPitch: number): Note[] | undefined {
    const sel = selection();
    if (sel.size === 0) return;
    const shift = clampShiftToLatest(notesAt(sel).map(({ note }) => note.start_beats), dBeats, latestStart());
    if (shift === 0 && dPitch === 0) return;
    const notes = props.clip.notes.map((n, i) =>
      sel.has(i)
        ? {
            ...n,
            start_beats: Math.max(0, n.start_beats + shift),
            pitch: Math.max(MIN_PITCH, Math.min(MAX_PITCH, n.pitch + dPitch)),
          }
        : n,
    );
    commitNotes(notes);
    return notes;
  }

  /** Move a set of notes by `steps` scale degrees (up = positive), staying in
   *  key. Off-scale notes snap to the nearest degree first (ties down). With
   *  the scale off this degrades to a plain `steps`-semitone shift — never a
   *  dead key. Pitches clamp to the roll's range. Selection is preserved so
   *  repeated ↑/↑ walks the scale. */
  function transposeByDegrees(indices: ReadonlySet<number>, steps: number): Note[] | undefined {
    if (indices.size === 0) return;
    const rootPc = props.scaleRootPc;
    const sc = scale();
    const notes = props.clip.notes.map((n, i) =>
      indices.has(i)
        ? {
            ...n,
            pitch: Math.max(
              MIN_PITCH,
              Math.min(MAX_PITCH, transposeByScaleDegrees(n.pitch, rootPc, sc, steps)),
            ),
          }
        : n,
    );
    commitNotes(notes);
    return notes;
  }

  function deleteSelected() {
    const sel = selection();
    if (sel.size === 0) return;
    const inspected = noteInspector();
    const gesture = noteGestureLane();
    if (inspected && sel.has(inspected.idx)) setNoteInspector(null);
    if (gesture && sel.has(gesture.idx)) setNoteGestureLane(null);
    commitNotes(props.clip.notes.filter((_, i) => !sel.has(i)));
    clearSelection();
  }

  function openNoteInspectorAt(idx: number, anchor: { x: number; y: number }) {
    const note = props.clip.notes[idx];
    if (!note) return;
    if (!selection().has(idx)) selectOnly(idx);
    setNoteEditScope("selected");
    const expressions = readNoteExpressions(note);
    const existing = (["bend", "vibrato", "tremolo"] as const).find(
      (kind) => expressions[kind] !== undefined,
    );
    setNoteInspector({ idx, ...anchor });
    if (existing) setNoteGestureLane({ idx, kind: existing });
  }

  onMount(() => {
    const doc = gridRef?.ownerDocument;
    if (!doc) return;
    let dismissedByPointer = false;
    const outsideDetail = (target: EventTarget | null) => {
      if (detailNoteIndex() == null || !(target instanceof Element)) return false;
      return !target.closest("[data-note-detail]") &&
        target.closest<HTMLElement>("[data-note-index]")?.dataset.noteIndex !== String(detailNoteIndex());
    };
    const pointer = (event: PointerEvent) => {
      dismissedByPointer = false;
      if ((event.button !== 0 && event.button !== 2) || !outsideDetail(event.target)) return;
      dismissedByPointer = true;
      event.preventDefault();
      event.stopImmediatePropagation();
      animateDetailZoom(0);
      clearSelection();
    };
    const context = (event: MouseEvent) => {
      if (!dismissedByPointer && !outsideDetail(event.target)) return;
      dismissedByPointer = false;
      event.preventDefault();
      event.stopImmediatePropagation();
      animateDetailZoom(0);
      clearSelection();
    };
    doc.addEventListener("pointerdown", pointer, true);
    doc.addEventListener("contextmenu", context, true);
    onCleanup(() => {
      doc.removeEventListener("pointerdown", pointer, true);
      doc.removeEventListener("contextmenu", context, true);
    });
  });

  function animateDetailZoom(target: number) {
    cancelAnimationFrame(zoomFrame);
    zoomTarget = Math.max(0, Math.min(1, target));
    const initial = detailZoom();
    const start = performance.now();
    const note = detailNote();
    const scrollStart = gridRef?.scrollTop ?? 0;
    const top = note ? pitchToY(note.pitch) : 0;
    const viewHeight = gridRef?.clientHeight ?? 600;
    const neededScroll = zoomTarget > initial ? Math.max(0, top - scrollStart + rowHeight() + 162 * zoomTarget + RULER_HEIGHT + 16 - viewHeight) : 0;
    const reduced = gridRef?.ownerDocument.defaultView?.matchMedia?.("(prefers-reduced-motion: reduce)").matches;
    const tick = (now: number) => {
      const t = reduced ? 1 : Math.min(1, (now - start) / 180);
      const eased = 1 - (1 - t) ** 3;
      setDetailZoom(initial + (zoomTarget - initial) * eased);
      if (gridRef && neededScroll) gridRef.scrollTop = scrollStart + neededScroll * eased;
      syncKeysScroll();
      if (t < 1) zoomFrame = requestAnimationFrame(tick);
      else if (zoomTarget === 0) setDetailNoteIndex(null);
    };
    zoomFrame = requestAnimationFrame(tick);
  }

  function focusNote(index: number, kind?: "bend" | "vibrato" | "tremolo" | "velocity", scope: NoteEditScope = "selected") {
    const note = props.clip.notes[index];
    if (!note) return;
    const oldTop = pitchToY(note.pitch);
    if (!selection().has(index)) selectOnly(index);
    setNoteEditScope(scope);
    if (detailNoteIndex() !== index) { setDetailZoom(0); setDetailNoteIndex(index); zoomTarget = 0; }
    setDetailKind(kind ?? (note.expression?.bend ? "bend" : note.expression?.vibrato ? "vibrato" : note.expression?.tremolo ? "tremolo" : "velocity"));
    setNoteInspector(null); setNoteGestureLane(null); setMotionOpen(false);
    if (gridRef) gridRef.scrollTop += pitchToY(note.pitch) - oldTop;
    animateDetailZoom(1);
  }

  function onNoteDoubleClick(e: MouseEvent, idx: number) {
    e.preventDefault();
    e.stopPropagation();
    focusNote(idx);
  }

  function updateInspectedNote(note: Note) {
    const inspected = noteInspector();
    if (!inspected || !props.clip.notes[inspected.idx]) return;
    const targets = noteEditTarget().indices;
    commitNotes(props.clip.notes.map((current, idx) => targets.has(idx)
      ? { ...current, expression: note.expression }
      : current));
  }

  /** Set the `muted` flag on the given note indices (undefined when clearing,
   *  so unity-state clips stay free of the field). */
  function setNotesMuted(indices: Iterable<number>, muted: boolean) {
    const want = new Set<number>(indices);
    if (want.size === 0) return;
    commitNotes(
      props.clip.notes.map((n, i) =>
        want.has(i) ? { ...n, muted: muted ? true : undefined } : n,
      ),
    );
  }

  /** Right-click on a note: select it (unless it's already in the selection,
   *  then act on the whole group) and offer mute/unmute + delete. */
  function onMotionContextMenu(event: MouseEvent, index: number, kind: NoteMotionKind) {
    event.preventDefault();
    event.stopPropagation();
    const source = props.clip.notes[index];
    if (!source?.expression?.[kind]) return;
    const label = kind === "bend" ? "pitch bend" : kind;
    openContextMenu(event, [
      menuItem(`Edit ${label}…`, () => focusNote(index, kind)),
      menuSeparator,
      menuItem(`Remove ${label}`, () => {
        if (props.clip.notes[index] !== source) return;
        props.onBeginNoteEdit?.();
        commitNotes((notes) => notes.map((note, i) => {
          if (i !== index) return note;
          const expression = { ...note.expression };
          delete expression[kind];
          return { ...note, expression: Object.keys(expression).length ? expression : undefined };
        }));
      }, { danger: true }),
    ]);
  }

  function onNoteContextMenu(e: MouseEvent, idx: number) {
    const anchor = { x: e.clientX, y: e.clientY };
    if (!isSelected(idx)) selectOnly(idx);
    const sel = selection();
    const n = sel.size;
    const multi = n > 1;
    const allMuted = [...sel].every((i) => props.clip.notes[i]?.muted);
    const clickedPitch = props.clip.notes[idx]?.pitch;
    openContextMenu(e, [
      menuItem(multi ? `Edit expressions for ${n} notes…` : "Edit note expressions…", () => openNoteInspectorAt(idx, anchor)),
      menuSeparator,
      menuItem(
        allMuted
          ? multi
            ? `Unmute ${n} notes`
            : "Unmute note"
          : multi
            ? `Mute ${n} notes`
            : "Mute note",
        () => setNotesMuted(sel, !allMuted),
      ),
      menuSeparator,
      // Quick selection helpers — useful when shaping one row of a beat-grid.
      clickedPitch != null && menuItem("Select all of this pitch", () => {
        const next = new Set<number>();
        props.clip.notes.forEach((nn, i) => {
          if (nn.pitch === clickedPitch) next.add(i);
        });
        setSelection(next);
      }),
      menuSeparator,
      // Per-note ratchet shortcut — fast access to the popover's Chop tool
      // without leaving the right-click flow. Splits each selected note into N
      // equal back-to-back pieces, inheriting pitch/velocity/muted.
      menuButtons(multi ? `Ratchet ${n} notes` : "Ratchet note", [
        { label: "×2", title: "split each into 2", onSelect: () => ratchetNotes(sel, 2) },
        { label: "×3", title: "split each into 3", onSelect: () => ratchetNotes(sel, 3) },
        { label: "×4", title: "split each into 4", onSelect: () => ratchetNotes(sel, 4) },
        { label: "×6", title: "split each into 6", onSelect: () => ratchetNotes(sel, 6) },
        { label: "×8", title: "split each into 8", onSelect: () => ratchetNotes(sel, 8) },
      ]),
      menuSeparator,
      menuItem(multi ? `Delete ${n} notes` : "Delete note", () => deleteSelected(), {
        danger: true,
        hint: "⌫",
      }),
    ]);
  }

  /** Alt+wheel on a note nudges its velocity in 0.05 steps (fine adjust),
   *  Shift+Alt+wheel does 0.10 (coarse). A multi-selection that contains the
   *  scrolled note fans the same delta out to every selected note so a
   *  group's relative dynamics survive (additive clamp to 0..1).
   *  Any other wheel falls through to the grid, which scrolls or zooms. */
  function onNoteWheel(e: WheelEvent, idx: number) {
    if (!e.altKey || e.ctrlKey || e.metaKey) return;
    e.preventDefault();
    e.stopPropagation();
    const coarse = e.shiftKey;
    const stepBase = coarse ? 0.10 : 0.05;
    const delta = e.deltaY < 0 ? stepBase : -stepBase;
    const want = isSelected(idx) && selection().size > 1 ? selection() : new Set<number>([idx]);
    commitNotes(
      props.clip.notes.map((n, i) =>
        want.has(i)
          ? { ...n, velocity: Math.max(0, Math.min(1, n.velocity + delta)) }
          : n,
      ),
    );
  }

  /** Indices of every note (muted or not) on `pitch` in the current clip. */
  function noteIndicesOnPitch(pitch: number): number[] {
    const out: number[] = [];
    props.clip.notes.forEach((n, i) => {
      if (n.pitch === pitch) out.push(i);
    });
    return out;
  }

  /** Stamp evenly-spaced notes on `pitch` across the whole clip span at
   *  `rateBeats` intervals. Existing cells on this pitch are kept — we never
   *  clobber a user-placed note, only fill the gaps. Each fill note's length
   *  is `rateBeats` (so the row looks like a continuous gate). */
  function fillRow(pitch: number, rateBeats: number) {
    const span = totalBeats();
    if (rateBeats <= 0 || span <= 0) return;
    const epsilon = rateBeats / 2;
    const existing = props.clip.notes
      .filter((n) => n.pitch === pitch)
      .map((n) => n.start_beats)
      .sort((a, b) => a - b);
    const occupied = (beat: number) =>
      existing.some((s) => Math.abs(s - beat) < epsilon);
    const made: Note[] = [];
    for (let beat = 0; beat + 1e-6 < span; beat += rateBeats) {
      if (occupied(beat)) continue;
      made.push({
        pitch,
        start_beats: beat,
        length_beats: Math.min(rateBeats, span - beat),
        velocity: 0.8,
      });
    }
    if (made.length === 0) return;
    const base = props.clip.notes.length;
    commitNotes([...props.clip.notes, ...made]);
    setSelection(new Set<number>(made.map((_, k) => base + k)));
  }

  /** Right-click on a pitch row (the piano-keys lane): per-pitch shortcuts.
   *  In drum view the row labels are kit names, but the same ops apply —
   *  "clear all kicks", "fill snares every 1/4", etc. */
  function onPitchContextMenu(pitch: number, e: MouseEvent) {
    const onPitch = noteIndicesOnPitch(pitch);
    const count = onPitch.length;
    const anyUnmuted = props.clip.notes.some((n) => n.pitch === pitch && !n.muted);
    const label =
      props.drumView && DRUM_LANES[pitch]
        ? `${DRUM_LANES[pitch]} (${midiToName(pitch)})`
        : midiToName(pitch);
    openContextMenu(e, [
      menuItem(`${label} — ${count} ${count === 1 ? "note" : "notes"}`, () => {}, {
        disabled: true,
      }),
      menuSeparator,
      count > 0 &&
        menuItem("Select all on this pitch", () => setSelection(new Set<number>(onPitch))),
      count > 0 &&
        menuItem(
          anyUnmuted ? "Mute all on this pitch" : "Unmute all on this pitch",
          () => setNotesMuted(onPitch, anyUnmuted),
        ),
      menuSeparator,
      menuButtons("Fill row", [
        { label: "1/4", title: "every quarter note", onSelect: () => fillRow(pitch, 1) },
        { label: "1/8", title: "every eighth note", onSelect: () => fillRow(pitch, 0.5) },
        { label: "1/16", title: "every sixteenth note", onSelect: () => fillRow(pitch, 0.25) },
        { label: "1/32", title: "every thirty-second note", onSelect: () => fillRow(pitch, 0.125) },
      ]),
      menuSeparator,
      count > 0 &&
        menuItem(
          `Clear ${count} ${count === 1 ? "note" : "notes"} on this pitch`,
          () => {
            const drop = new Set(onPitch);
            commitNotes(props.clip.notes.filter((_, i) => !drop.has(i)));
            clearSelection();
          },
          { danger: true },
        ),
    ]);
  }

  function copySelected() {
    const sel = selection();
    if (sel.size === 0) return;
    copyNotes(notesAt([...sel].sort((a, b) => a - b)).map(({ note }) => note));
  }

  /** Append the buffered notes anchored at the playhead (snapped to the grid;
   *  clamped to the clip start) and select them so the fresh copy can be
   *  dragged into place. Notes that would start past the clip end are left
   *  out. */
  function pasteAtPlayhead() {
    const incoming = pasteNotes();
    if (!incoming || incoming.length === 0) return;
    const anchor = snap(Math.max(0, props.playheadBeats));
    const placed = keepInsideClip(incoming.map((n) => ({ ...n, start_beats: n.start_beats + anchor })));
    if (placed.length === 0) return;
    const base = props.clip.notes.length;
    commitNotes([...props.clip.notes, ...placed]);
    setSelection(new Set<number>(placed.map((_, k) => base + k)));
  }

  /** Drop the notes that would start at or past the clip end, where they would
   *  never play, and tell the user how many were left out. */
  function keepInsideClip(notes: Note[]): Note[] {
    const { inside, outside } = splitBySpan(notes, totalBeats());
    if (outside > 0) {
      const what = outside === 1 ? "1 note" : `${outside} notes`;
      showToast(`${what} did not fit before the ${props.phraseMode ? "phrase" : "clip"} end.`, "warn");
    }
    return inside;
  }

  /** Repeat the selected notes one pattern length later and select the
   *  copies. {@link duplicateDistance} gives the pattern length. Copies that
   *  would start past the clip end are left out. */
  function duplicateSelectedNotes() {
    const src = notesAt([...selection()].sort((a, b) => a - b)).map(({ note }) => note);
    if (src.length === 0) return;
    const minStart = Math.min(...src.map((n) => n.start_beats));
    const maxEnd = Math.max(...src.map((n) => n.start_beats + n.length_beats));
    const distance = duplicateDistance(minStart, maxEnd, props.beatsPerBar);
    const base = props.clip.notes.length;
    const copies = keepInsideClip(src.map((n) => ({ ...n, start_beats: n.start_beats + distance })));
    if (copies.length === 0) return;
    commitNotes([...props.clip.notes, ...copies]);
    setSelection(new Set<number>(copies.map((_, k) => base + k)));
  }

  /** Seek the transport to the ruler position the user clicked (snapped). */
  function onRulerPointerDown(e: PointerEvent) {
    if (e.button !== 0 || !gridRef) return;
    const { x } = eventToGridXY(e);
    e.preventDefault();
    e.stopPropagation();
    const relBeats = snap(Math.max(0, x / props.pixelsPerBeat));
    props.onSeekBeat(props.clip.start_bars * props.beatsPerBar + relBeats);
  }

  /** The grid start nearest `beats`, or the last grid cell when the nearest
   *  one is the clip end, where a note never plays. */
  const snappedStartInside = (beats: number) => Math.min(snap(beats), latestStart());

  /** Snap starts (and lengths) to the grid — selected notes only if any are
   *  selected, otherwise the whole clip. */
  function quantizeNotes() {
    const sel = selection();
    const strength = quantizeStrength();
    // Move `strength` of the way toward the snapped value, then round to a fine
    // 1/64-of-a-beat grid so partial results stay representable in `.lace`.
    const q64 = (v: number) => Math.round(v * 64) / 64;
    const toward = (v: number, target: number) => q64(v + (target - v) * strength);
    const apply = (n: Note) => ({
      ...n,
      start_beats: Math.max(0, toward(n.start_beats, snappedStartInside(n.start_beats))),
      length_beats: Math.max(1 / 64, toward(n.length_beats, Math.max(minLength(), snap(n.length_beats)))),
    });
    const notes = props.clip.notes.map((n, i) =>
      sel.size === 0 || sel.has(i) ? apply(n) : n,
    );
    commitNotes(notes);
  }

  /** Quantize the *starts* of target notes to the grid but leave their lengths
   *  alone — useful when a part is rhythmically off but the note durations are
   *  intentionally varied (sustain held until a specific point). Honors the
   *  same `quantizeStrength` as the full quantize. */
  function quantizeStartsOnly() {
    const sel = selection();
    const strength = quantizeStrength();
    const q64 = (v: number) => Math.round(v * 64) / 64;
    const toward = (v: number, target: number) => q64(v + (target - v) * strength);
    const apply = (n: Note) => ({
      ...n,
      start_beats: Math.max(0, toward(n.start_beats, snappedStartInside(n.start_beats))),
    });
    const notes = props.clip.notes.map((n, i) =>
      sel.size === 0 || sel.has(i) ? apply(n) : n,
    );
    commitNotes(notes);
  }

  createEffect(() => {
    const count = selection().size;
    props.onRegisterCommands?.([
      { id: "roll-shape", label: "Shape note motion", group: "Notes", keywords: "pitch vibrato tremolo expression", run: () => focusNote([...selection()][0] ?? 0) },
      { id: "roll-duplicate", label: "Duplicate selected notes", group: "Notes", shortcut: "⌘D", disabled: count === 0, run: duplicateSelectedNotes },
      { id: "roll-delete", label: "Delete selected notes", group: "Notes", shortcut: "⌫", disabled: count === 0, run: deleteSelected },
      { id: "roll-octave-up", label: "Octave up", group: "Notes", disabled: count === 0, run: () => nudgeSelected(0, 12) },
      { id: "roll-octave-down", label: "Octave down", group: "Notes", disabled: count === 0, run: () => nudgeSelected(0, -12) },
      { id: "roll-quantize", label: "Quantize selected notes", group: "Notes", disabled: count === 0, run: quantizeNotes },
    ]);
  });
  onCleanup(() => props.onRegisterCommands?.(null));

  const clipTranspose = () => props.clip.transpose ?? 0;
  /** Set the clip's non-destructive pitch offset (clamped to ±4 octaves);
   *  `undefined` when it lands on 0 so the project file stays tidy. */
  function setClipTranspose(semitones: number) {
    const v = Math.max(-48, Math.min(48, Math.round(semitones)));
    emitClipChange({ ...props.clip, transpose: v === 0 ? undefined : v });
  }

  const clipGain = () => props.clip.gain ?? 1.0;
  /** Set the clip's gain (0..1, snapped to 5% steps); `undefined` at unity. */
  function setClipGain(g: number) {
    const v = Math.max(0, Math.min(1, Math.round(g * 20) / 20));
    emitClipChange({ ...props.clip, gain: Math.abs(v - 1) < 1e-9 ? undefined : v });
  }

  /** Clip fades, in beats. Clamped to [0, clip length]; `undefined` at 0. */
  const clipLengthBeats = () => props.clip.length_bars * props.beatsPerBar;
  const clipFadeIn = () => props.clip.fade_in_beats ?? 0;
  const clipFadeOut = () => props.clip.fade_out_beats ?? 0;
  const fadeStep = () => Math.max(0.25, props.beatsPerBar / 4); // a quarter-bar
  function setClipFadeIn(beats: number) {
    const v = Math.max(0, Math.min(clipLengthBeats(), Math.round(beats * 16) / 16));
    emitClipChange({ ...props.clip, fade_in_beats: v < 1e-6 ? undefined : v });
  }
  function setClipFadeOut(beats: number) {
    const v = Math.max(0, Math.min(clipLengthBeats(), Math.round(beats * 16) / 16));
    emitClipChange({ ...props.clip, fade_out_beats: v < 1e-6 ? undefined : v });
  }
  /** Compact beat label: "0", "1", "1.5", "2.25"… (no trailing zeros). */

  /** Effective colour: the clip's own colour, else the track colour. */
  const clipColor = () => props.clip.color ?? props.trackColor;
  const [colorOpen, setColorOpen] = createSignal(false);
  function setClipColor(c: string | undefined) {
    emitClipChange({ ...props.clip, color: c });
    setColorOpen(false);
  }

  /** Length in bars of the phrase being edited, or null for a clip that plays
   *  no phrase. In phrase mode the clip is the phrase. */
  const phraseLengthBars = (): number | null => {
    if (props.phraseMode) return props.clip.length_bars;
    if (!props.onChangePhraseLength || props.clip.pattern_id == null) return null;
    const beats = props.clip.loop_unit_beats;
    return beats != null && beats > 1e-9 ? beats / props.beatsPerBar : null;
  };

  const looping = () => !!props.clip.loop;
  const toggleLoop = () =>
    emitClipChange({ ...props.clip, loop: looping() ? undefined : true });
  /** Loop period in beats (or null when not looping / wouldn't repeat). Linked
   *  phrases preserve authored trailing silence; legacy clips infer whole bars. */
  const loopUnitBeats = createMemo(() => {
    if (!looping() || props.clip.notes.length === 0) return null;
    const contentEnd = props.clip.notes.reduce(
      (m, n) => Math.max(m, n.start_beats + n.length_beats),
      0,
    );
    if (contentEnd <= 1e-9) return null;
    const unit = props.clip.loop_unit_beats != null && props.clip.loop_unit_beats > 1e-9
      ? props.clip.loop_unit_beats
      : Math.max(
        props.beatsPerBar,
        Math.ceil(contentEnd / props.beatsPerBar) * props.beatsPerBar,
      );
    return unit < totalBeats() - 1e-9 ? unit : null;
  });
  const loopBoundaries = createMemo(() => {
    const unit = loopUnitBeats();
    if (unit == null) return [];
    const out: number[] = [];
    for (let b = unit; b < totalBeats() - 1e-9; b += unit) out.push(b);
    return out;
  });

  /** Move notes to the nearest pitch in the active scale — selected notes only
   *  if any are selected, otherwise the whole clip. No-op when chromatic. */
  /** Selection helpers that key off the active scale. `inScale=true` selects
   *  every note whose pitch is in the scale; `inScale=false` selects every
   *  note that isn't — useful for finding (and fixing) accidentals. */
  function selectByScale(want: boolean) {
    if (!scaleOn()) return;
    const next = new Set<number>();
    props.clip.notes.forEach((n, i) => {
      if (inScale(n.pitch) === want) next.add(i);
    });
    setSelection(next);
  }

  function snapNotesToScale() {
    if (!scaleOn()) return;
    const sel = selection();
    const notes = props.clip.notes.map((n, i) =>
      sel.size === 0 || sel.has(i) ? { ...n, pitch: snapPitch(n.pitch) } : n,
    );
    commitNotes(notes);
  }

  /** Replace the target notes (selection, or the whole clip if nothing is
   *  selected) with an arpeggio of the current settings, then select the
   *  fresh notes. Chords are detected by time overlap; each is stepped at the
   *  chosen rate over its own span. */
  function applyArp() {
    const sel = selection();
    const targets = notesAt(sel.size === 0 ? props.clip.notes.map((_, i) => i) : sel);
    const rate = ARP_RATES[arpRateIdx()];
    if (targets.length === 0 || !rate) return;
    const targetSet = new Set<number>(targets.map(({ index }) => index));
    const targetNotes = targets.map(({ note }) => note);
    const arpNotes = arpeggiate(targetNotes, {
      rate: rate.beats,
      direction: arpDir(),
      octaves: arpOctaves(),
      gate: arpGate(),
    });
    if (arpNotes.length === 0) return;
    cancelAnimationFrame(zoomFrame);
    setDetailNoteIndex(null); setDetailZoom(0); zoomTarget = 0;
    const kept = props.clip.notes.filter((_, i) => !targetSet.has(i));
    const base = kept.length;
    commitNotes([...kept, ...arpNotes]);
    setSelection(new Set<number>(arpNotes.map((_, k) => base + k)));
    setArpOpen(false);
  }

  /** Nudge each note's start (± up to half a grid cell) and velocity (±0.1) by
   *  a small random amount — selected notes only if any are selected. Jittered
   *  starts land on the fine lattice so they stay `.lace`-representable. */
  function humanizeNotes() {
    const sel = selection();
    const jitterBeats = (1 / gridDenom()) * 0.5;
    const rand = () => (Math.random() - 0.5) * 2; // -1 … 1
    const apply = (n: Note): Note => ({
      ...n,
      start_beats: fineSnap(n.start_beats + rand() * jitterBeats),
      velocity: Math.max(0, Math.min(1, n.velocity + rand() * 0.1)),
    });
    const notes = props.clip.notes.map((n, i) =>
      sel.size === 0 || sel.has(i) ? apply(n) : n,
    );
    commitNotes(notes);
  }

  /** For every target note, add a *copy* an octave (12 semitones) above or
   *  below — leaves the original in place. Copies that would land outside the
   *  roll's rows are left out, and a toast says how many. The newly-added
   *  notes get added to the selection so a further transform can act on the
   *  doubled set. */
  function doubleOctave(direction: -1 | 1) {
    const sel = selection();
    const targetIdx = sel.size === 0 ? new Set<number>(props.clip.notes.map((_, i) => i)) : sel;
    if (targetIdx.size === 0) return;
    const added: Note[] = [];
    let outside = 0;
    for (const { note: n } of notesAt(targetIdx)) {
      const p = n.pitch + 12 * direction;
      if (!inPitchRange(p)) {
        outside++;
        continue;
      }
      added.push({ ...n, pitch: p });
    }
    warnOutsidePitchRange(outside);
    if (added.length === 0) return;
    const firstCopy = props.clip.notes.length;
    const notes = [...props.clip.notes, ...added];
    commitNotes(notes);
    // Select the originals + the new copies so iterative doubling stacks
    // (e.g. press Double ↑oct twice and both octaves end up selected).
    const next = new Set<number>(targetIdx);
    for (let i = firstCopy; i < notes.length; i++) next.add(i);
    setSelection(next);
  }

  /** Mirror each target note's pitch around the centre of the target range
   *  (max + min) / 2 — the classic compositional retrograde. So if the range
   *  is C4..C5, C4 becomes C5, D4 → A♯4, etc. Pitches clamp to MIDI 0..127.
   *  Time / length / velocity / muted stay. */
  function invertPitches() {
    const sel = selection();
    const target = sel.size === 0 ? new Set<number>(props.clip.notes.map((_, i) => i)) : sel;
    const pitches = notesAt(target).map(({ note }) => note.pitch);
    if (pitches.length === 0) return;
    const sum = Math.min(...pitches) + Math.max(...pitches);
    const apply = (n: Note): Note => ({ ...n, pitch: Math.max(0, Math.min(127, sum - n.pitch)) });
    const notes = props.clip.notes.map((n, i) => (target.has(i) ? apply(n) : n));
    commitNotes(notes);
  }

  /** Indices of the notes a transform should act on: the selection, or every
   *  note when nothing is selected. */
  function transformTargetIndices(): ReadonlySet<number> {
    const sel = selection();
    return sel.size === 0 ? new Set<number>(props.clip.notes.map((_, i) => i)) : sel;
  }

  /** Remap the velocity of every target note through `f` (clamped to 0…1) and
   *  commit. Helper behind the Velocity tools. */
  function mapTargetVelocities(f: (vel: number, ctx: { idx: number; order: number; count: number }) => number) {
    const target = transformTargetIndices();
    if (target.size === 0) return;
    // Time-sorted order of the targets, so "fade" tools ramp along the timeline.
    const ordered = notesAt(target)
      .sort((a, b) => a.note.start_beats - b.note.start_beats || a.index - b.index)
      .map(({ index }) => index);
    const orderOf = new Map<number, number>();
    ordered.forEach((i, k) => orderOf.set(i, k));
    const count = ordered.length;
    const notes = props.clip.notes.map((n, idx) =>
      target.has(idx)
        ? { ...n, velocity: Math.max(0, Math.min(1, f(n.velocity, { idx, order: orderOf.get(idx)!, count }))) }
        : n,
    );
    commitNotes(notes);
  }

  /** Squeeze velocities toward their mean (`factor` < 1) or stretch them away
   *  (`factor` > 1). 0.5 = halve the spread, 1.6 = exaggerate it. */
  function scaleVelocitySpread(factor: number) {
    const target = transformTargetIndices();
    const vels = notesAt(target).map(({ note }) => note.velocity);
    if (vels.length === 0) return;
    const mean = vels.reduce((s, v) => s + v, 0) / vels.length;
    mapTargetVelocities((v) => mean + (v - mean) * factor);
  }

  /** Add a small random wobble (±`amount`) to each target note's velocity. */
  function randomizeVelocities(amount = 0.18) {
    mapTargetVelocities((v) => v + (Math.random() - 0.5) * 2 * amount);
  }

  /** Linear velocity ramp across the time-sorted targets. `up` => 0.25→1.0,
   *  otherwise 1.0→0.25. A single target is left untouched. */
  function fadeVelocities(up: boolean) {
    mapTargetVelocities((_v, { order, count }) => {
      if (count <= 1) return _v;
      const t = order / (count - 1);
      return up ? 0.25 + 0.75 * t : 1.0 - 0.75 * t;
    });
  }

  /** Legato: extend each target note's end to the start of the next event
   *  (the next distinct start time among the targets) — chords sustain to the
   *  next event, runs of notes connect seamlessly. Never shortens. */
  function legatoNotes() {
    const target = transformTargetIndices();
    const starts = Array.from(
      new Set(
        props.clip.notes.filter((_, i) => target.has(i)).map((n) => n.start_beats),
      ),
    ).sort((a, b) => a - b);
    const EPS = 1e-9;
    const notes = props.clip.notes.map((n, i) => {
      if (!target.has(i)) return n;
      const next = starts.find((s) => s > n.start_beats + EPS);
      if (next == null) return n;
      const newEnd = Math.max(n.start_beats + n.length_beats, next);
      return { ...n, length_beats: newEnd - n.start_beats };
    });
    commitNotes(notes);
  }

  /** Strum: stagger each chord's notes (notes that share a start) low-to-high
   *  by a fixed step, keeping their lengths. */
  function strumNotes() {
    const target = transformTargetIndices();
    const STEP = 1 / 32; // beats between successive chord notes
    // Group target indices by start time.
    const byStart = new Map<number, { index: number; pitch: number }[]>();
    props.clip.notes.forEach((n, i) => {
      if (!target.has(i)) return;
      const chord = byStart.get(n.start_beats);
      if (chord) chord.push({ index: i, pitch: n.pitch });
      else byStart.set(n.start_beats, [{ index: i, pitch: n.pitch }]);
    });
    const offsetFor = new Map<number, number>();
    for (const [, chord] of byStart) {
      if (chord.length < 2) continue;
      const ordered = [...chord].sort((a, b) => a.pitch - b.pitch);
      ordered.forEach(({ index }, k) => offsetFor.set(index, k * STEP));
    }
    const notes = props.clip.notes.map((n, i) => {
      const off = offsetFor.get(i);
      return off ? { ...n, start_beats: n.start_beats + off } : n;
    });
    commitNotes(notes);
  }

  /** Join: merge runs of consecutive same-pitch target notes whose ends touch
   *  (gap ≤ 1/64 of a beat) or overlap. Velocity / muted-ness of the head note
   *  win; the merged note's length stretches to cover the run. The inverse of
   *  Chop — useful for cleaning up post-quantize / post-paste duplication. */
  function joinNotes() {
    const target = transformTargetIndices();
    if (target.size === 0) return;
    const GAP = 1 / 64;
    // Sort target indices by pitch then start so we can walk runs without
    // mutating original-array indices.
    const ordered = notesAt(target).sort((a, b) =>
      a.note.pitch - b.note.pitch || a.note.start_beats - b.note.start_beats,
    );
    const dropped = new Set<number>();
    // Track-side mutated copies of head notes so the next iteration sees the
    // extended length when chaining A-B-C runs.
    const mutated = new Map<number, Note>();
    let head: { index: number; note: Note } | null = null;
    for (const { index: i, note } of ordered) {
      const cur = mutated.get(i) ?? note;
      if (head === null) {
        head = { index: i, note: cur };
        continue;
      }
      if (cur.pitch === head.note.pitch && cur.start_beats <= head.note.start_beats + head.note.length_beats + GAP) {
        const newEnd = Math.max(head.note.start_beats + head.note.length_beats, cur.start_beats + cur.length_beats);
        head.note = { ...head.note, length_beats: newEnd - head.note.start_beats };
        mutated.set(head.index, head.note);
        dropped.add(i);
      } else {
        head = { index: i, note: cur };
      }
    }
    if (dropped.size === 0 && mutated.size === 0) return;
    const notes = props.clip.notes
      .map((n, i) => mutated.get(i) ?? n)
      .filter((_, i) => !dropped.has(i));
    commitNotes(notes);
    // Selection: the surviving heads, re-indexed against the new list.
    const survivingHeads = new Set<number>();
    let outIdx = 0;
    for (let i = 0; i < props.clip.notes.length; i++) {
      if (dropped.has(i)) continue;
      if (mutated.has(i) || (target.has(i) && !dropped.has(i))) survivingHeads.add(outIdx);
      outIdx++;
    }
    setSelection(survivingHeads);
  }

  /** Split each note in `indices` into `n` equal back-to-back pieces, keeping
   *  pitch / velocity / muted. Notes that would produce sub-1/256β pieces stay
   *  intact. Selects the freshly-made pieces afterwards. */
  function ratchetNotes(indices: Iterable<number>, n: number) {
    const target = new Set<number>(indices);
    if (target.size === 0 || n < 2) return;
    const kept: Note[] = [];
    const made: Note[] = [];
    props.clip.notes.forEach((note, i) => {
      if (!target.has(i)) {
        kept.push(note);
        return;
      }
      const piece = note.length_beats / n;
      if (piece < 1 / 256) {
        kept.push(note);
        return;
      }
      for (let k = 0; k < n; k++) {
        made.push({ ...note, start_beats: note.start_beats + k * piece, length_beats: piece });
      }
    });
    const base = kept.length;
    commitNotes([...kept, ...made]);
    setSelection(new Set<number>(made.map((_, k) => base + k)));
  }

  /** Chop: ratchet every transform target by `chopCount`. The popover-driven
   *  variant of `ratchetNotes`. */
  function chopNotes() {
    const n = Math.max(2, Math.min(16, Math.round(chopCount())));
    ratchetNotes(transformTargetIndices(), n);
  }

  /** Roll / note-repeat: replace each target note with a stream of pulses at a
   *  fixed rate (in beats) — like FL Studio's "Note Repeat" / Ableton's
   *  "Repeat". Differs from Chop (count-based): the rate is fixed, so a short
   *  note produces 1 pulse and a long note many. Each pulse length = `rate`;
   *  the final pulse is clamped if the note's length doesn't divide evenly. */
  function rollNotes(rate: number) {
    const target = transformTargetIndices();
    if (target.size === 0) return;
    const r = Math.max(1 / 256, rate);
    const kept: Note[] = [];
    const made: Note[] = [];
    props.clip.notes.forEach((note, i) => {
      if (!target.has(i)) {
        kept.push(note);
        return;
      }
      const count = Math.max(1, Math.floor(note.length_beats / r + 1e-9));
      if (count < 2) {
        kept.push(note);
        return;
      }
      for (let k = 0; k < count; k++) {
        const start = note.start_beats + k * r;
        const end = Math.min(note.start_beats + note.length_beats, start + r);
        made.push({ ...note, start_beats: start, length_beats: Math.max(1 / 256, end - start) });
      }
    });
    const base = kept.length;
    commitNotes([...kept, ...made]);
    setSelection(new Set<number>(made.map((_, k) => base + k)));
  }

  /** Multiply or replace each target note's length. `mode` is either a scale
   *  factor ({k:"scale", factor}) or an absolute set ({k:"set", beats}).
   *  Length is clamped to [1/256, the clip's beat span] so a note never
   *  vanishes or runs past the clip. */
  function transformTargetLengths(mode: { k: "scale"; factor: number } | { k: "set"; beats: number }) {
    const target = transformTargetIndices();
    if (target.size === 0) return;
    const spanBeats = props.clip.length_bars * props.beatsPerBar;
    const notes = props.clip.notes.map((n, i) => {
      if (!target.has(i)) return n;
      const wanted = mode.k === "scale" ? n.length_beats * mode.factor : mode.beats;
      const maxLen = Math.max(1 / 256, spanBeats - n.start_beats);
      return { ...n, length_beats: Math.max(1 / 256, Math.min(wanted, maxLen)) };
    });
    commitNotes(notes);
  }

  /** Retrograde: mirror the target notes' positions in time within their
   *  bounding span — the last note becomes the first, etc. Pitches and lengths
   *  are kept; only start times flip. (Needs ≥2 distinct positions to matter.) */
  function reverseNotes() {
    const target = transformTargetIndices();
    if (target.size === 0) return;
    let lo = Infinity;
    let hi = -Infinity;
    for (const { note: n } of notesAt(target)) {
      lo = Math.min(lo, n.start_beats);
      hi = Math.max(hi, n.start_beats + n.length_beats);
    }
    if (!(hi > lo)) return;
    const notes = props.clip.notes.map((n, i) =>
      target.has(i) ? { ...n, start_beats: Math.max(0, lo + hi - (n.start_beats + n.length_beats)) } : n,
    );
    commitNotes(notes);
  }

  function onKeyDown(e: KeyboardEvent) {
    if (modalDialogOpen()) return;
    if (e.defaultPrevented || props.inactive) return;
    // Don't hijack typing in the clip-name field (or any other input).
    const target = e.target as HTMLElement | null;
    if (target && (target.tagName === "INPUT" || target.tagName === "TEXTAREA")) {
      return;
    }
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      if (detailNoteIndex() != null) {
        animateDetailZoom(0);
      } else if (motionOpen()) {
        setMotionOpen(false);
      } else if (noteInspector()) {
        setNoteInspector(null);
      } else if (settingsOpen() || arpOpen() || colorOpen() || clipMenuOpen() || keyMenuOpen() || entryMenuOpen() || viewMenuOpen()) {
        setSettingsOpen(false);
        setArpOpen(false);
        setColorOpen(false);
        closeHeaderMenus();
      } else if (musicalTyping()) {
        setMusicalTyping(false);
      } else if (selection().size > 0) {
        clearSelection();
      } else {
        props.onClose();
      }
      return;
    }
    const sole = soleSelectedIdx();
    if (e.key === "Enter" && sole !== null && !e.metaKey && !e.ctrlKey) {
      openNoteInspectorAt(sole, {
        x: Math.max(12, window.innerWidth / 2 - 190),
        y: Math.max(12, window.innerHeight / 2 - 250),
      });
      e.preventDefault();
      return;
    }
    const mod = e.metaKey || e.ctrlKey;
    /** A key press that edits notes is one undo step. The repeats of a held
     *  key start no step, so they join the press's step while they come
     *  faster than the history's merge window. */
    const beginKeyEdit = () => {
      if (!e.repeat) props.onBeginNoteEdit?.();
    };
    // Musical typing (task 4): when on, the A/W rows play notes and Z/X shift the
    // octave — swallowing those keys so they don't fire the normal shortcuts.
    // Modifier combos (⌘C etc.) still pass through untouched.
    if (musicalTyping() && !mod) {
      if (isOctaveDownKey(e.key)) {
        setTypingOctave((o) => clampTypingOctave(o - 1));
        e.preventDefault();
        return;
      }
      if (isOctaveUpKey(e.key)) {
        setTypingOctave((o) => clampTypingOctave(o + 1));
        e.preventDefault();
        return;
      }
      if (isTypingNoteKey(e.key)) {
        e.preventDefault();
        const k = e.key.toLowerCase();
        if (!e.repeat && !typingHeld.has(k)) {
          const pitch = pitchForTypingKey(k, typingOctave());
          if (pitch != null) {
            typingHeld.set(k, pitch);
            voiceOn(pitch, 0.8);
          }
        }
        return;
      }
    }
    // Step-entry transport: in step-entry mode → inserts a rest and Backspace
    // steps back, clearing that cell (removing the note just entered). Step entry
    // owns these keys while it's on — nudge/delete-by-arrow resume once it's off.
    if (stepEntry() && !mod) {
      if (e.key === "ArrowRight") {
        stepInsertRest();
        e.preventDefault();
        return;
      }
      if (e.key === "Backspace") {
        beginKeyEdit();
        stepBackspace();
        e.preventDefault();
        return;
      }
    }
    if ((e.key === "f" || e.key === "F") && !mod) {
      if (props.songHasFocus) return;
      e.preventDefault();
      zoomToSelection();
      return;
    }
    if (mod && (e.key === "a" || e.key === "A")) {
      e.preventDefault();
      selectAll();
      return;
    }
    if (mod && (e.key === "c" || e.key === "C")) {
      e.preventDefault();
      copySelected();
      return;
    }
    if (mod && (e.key === "x" || e.key === "X")) {
      e.preventDefault();
      beginKeyEdit();
      copySelected();
      deleteSelected();
      return;
    }
    if (mod && (e.key === "v" || e.key === "V")) {
      e.preventDefault();
      beginKeyEdit();
      pasteAtPlayhead();
      return;
    }
    if (mod && (e.key === "d" || e.key === "D")) {
      e.preventDefault();
      beginKeyEdit();
      duplicateSelectedNotes();
      return;
    }
    if (e.key === "Backspace" || e.key === "Delete") {
      if (selection().size === 0) return;
      beginKeyEdit();
      deleteSelected();
      e.preventDefault();
      return;
    }
    if (mod && !e.altKey && !e.shiftKey && (e.key === "ArrowLeft" || e.key === "ArrowRight")) {
      // ⌘←/⌘→ open the previous / next phrase on the same track without
      // leaving the piano roll, as they select it in the arrangement.
      if (props.onStepClip) {
        e.preventDefault();
        props.onStepClip(e.key === "ArrowLeft" ? -1 : 1);
      }
      return;
    }
    if (e.altKey && !mod && !e.shiftKey && (e.key === "ArrowLeft" || e.key === "ArrowRight")) {
      // ⌥←/⌥→ select the previous / next note in time.
      e.preventDefault();
      selectAdjacentNote(e.key === "ArrowLeft" ? -1 : 1);
      return;
    }
    if ((e.key === "m" || e.key === "M") && !mod && selection().size > 0) {
      // M — toggle mute on the current note selection (mirrors the
      // right-click menu's mute item, and the arrangement-level M for
      // clips). Only fires with a real selection so a stray keypress
      // doesn't silently flip every note in the clip.
      e.preventDefault();
      beginKeyEdit();
      const sel = selection();
      const allMuted = [...sel].every((i) => props.clip.notes[i]?.muted);
      setNotesMuted(sel, !allMuted);
      return;
    }
    if ((e.key === "q" || e.key === "Q") && !mod) {
      // Q — quantize the current note selection (or every note when nothing
      // is selected). Same algorithm as the popover's Quantize button.
      // Mirrors the arrangement-level Q for clips, so the gesture is
      // consistent across views.
      e.preventDefault();
      beginKeyEdit();
      quantizeNotes();
      return;
    }
    if ((e.key === "h" || e.key === "H") && !mod) {
      // H — toggle ghost notes (the faint other-clips overlay). Mirrors
      // the header's "Ghosts" button without forcing the user to reach for
      // the mouse mid-edit.
      e.preventDefault();
      setShowGhosts((v) => !v);
      return;
    }
    if (!mod && /^[0-9]$/.test(e.key) && selection().size > 0) {
      // 1..9 → 10..90% velocity; 0 → 100%. Matches Ableton / FL Studio.
      // Only fires with a real selection so stray digit presses don't
      // flatten every velocity in the clip. The arrangement-level marker-
      // jump shortcut (sprint 77) uses the same digits but only fires
      // when no clip is open, so the two don't collide.
      e.preventDefault();
      beginKeyEdit();
      const v = e.key === "0" ? 1.0 : Number(e.key) / 10;
      const sel = selection();
      commitNotes(props.clip.notes.map((n, i) => (sel.has(i) ? { ...n, velocity: v } : n)));
      setLastVelocity(v);
      return;
    }
    if (selection().size === 0) return;
    const step = 1 / gridDenom();
    if (e.key.startsWith("Arrow")) beginKeyEdit();
    const moved = selection();
    let notes: Note[] | undefined;
    if (e.key === "ArrowLeft") {
      notes = nudgeSelected(-step, 0);
      e.preventDefault();
    } else if (e.key === "ArrowRight") {
      notes = nudgeSelected(step, 0);
      e.preventDefault();
    } else if (e.key === "ArrowUp" || e.key === "ArrowDown") {
      // Vertical nudge. ⇧ = ±octave (unchanged); ⌥ = chromatic ±1 semitone
      // (the old plain-arrow behaviour, relocated deliberately); plain ↑/↓ now
      // move by one *scale degree* so a melody walks the scale in key. With the
      // scale off, degree-transpose degrades to a semitone, so ⌥ and plain
      // coincide — no dead keys either way.
      const dir = e.key === "ArrowUp" ? 1 : -1;
      if (e.shiftKey) {
        notes = nudgeSelected(0, 12 * dir);
      } else if (e.altKey) {
        notes = nudgeSelected(0, dir);
      } else {
        notes = transposeByDegrees(selection(), dir);
      }
      e.preventDefault();
    }
    if (notes) soundMovedNotes(notes, moved);
  }

  onMount(() => {
    window.addEventListener("keydown", onKeyDown);
    window.addEventListener("keyup", onTypingKeyUp);
    onCleanup(() => {
      window.removeEventListener("keydown", onKeyDown);
      window.removeEventListener("keyup", onTypingKeyUp);
    });
  });

  const totalSubBeats = () => totalBeats() * gridDenom();
  /** Snap positions between beats. Left out when they would sit closer than
   *  4 px, where they would read as a grey wash instead of lines. */
  const minorSnaps = createMemo(() => {
    if (props.pixelsPerBeat / gridDenom() < 4) return [];
    const denom = gridDenom();
    return Array.from({ length: totalSubBeats() }, (_, i) => i / denom).filter(
      (b) => b % 1 !== 0,
    );
  });

  return (
    <div
      class="absolute inset-0 z-50 flex flex-col bg-(--color-bg)"
      classList={{ "ring-2 ring-inset ring-(--color-accent-bright)": assetDragOver() }}
      role="dialog"
      aria-label="Piano roll"
      onDragOver={onRollAssetDragOver}
      onDragLeave={(event) => {
        if (event.currentTarget === event.target) setAssetDragOver(false);
      }}
      onDrop={onRollAssetDrop}
      onDragEnd={() => {
        setAssetDragOver(false);
        setGestureHoverIndex(null);
      }}
    >
      <Show when={(props.patternInstances ?? 0) > 1}>
        <div class="flex items-center gap-2 px-5 py-1 bg-(--color-accent)/15 border-b border-(--color-accent)/40 text-[11px] text-(--color-text-dim) shrink-0">
          <span>Shared notes · {props.patternInstances} clips</span>
          <Show when={props.onMakeUnique}>
            <button
              class="ml-auto chip-button hover:chip-button-hover px-2"
              onClick={() => props.onMakeUnique!()}
              title="Give this clip its own copy of the notes, so edits stay in this clip"
            >
              Make variation
            </button>
          </Show>
        </div>
      </Show>
      <header
        class="relative z-40 flex items-center gap-1 px-3 bg-(--color-surface) border-b border-(--color-border-strong) shrink-0"
        style={{ height: `${HEADER_HEIGHT}px` }}
      >
        <div class="flex min-w-0 items-center gap-2">
          <div class="relative shrink-0">
            <button
              class="block w-3.5 h-3.5 rounded-sm border border-black/30 shadow-sm"
              style={{ "background-color": clipColor() }}
              disabled={props.phraseMode}
              onClick={() => setColorOpen((v) => !v)}
              title="clip colour"
            />
            <Show when={!props.phraseMode && colorOpen()}>
              <div class="absolute top-full left-0 mt-1 z-20 bg-(--color-surface) border border-(--color-border-strong) rounded shadow-lg p-2 flex flex-col gap-2">
                <div class="grid grid-cols-4 gap-1">
                  <For each={CLIP_COLORS}>{(c) => (
                    <button
                      class="w-5 h-5 rounded-sm border border-black/30"
                      classList={{ "ring-2 ring-(--color-text)": props.clip.color === c }}
                      style={{ "background-color": c }}
                      onClick={() => setClipColor(c)}
                      title={c}
                    />
                  )}</For>
                </div>
                <button
                  class="text-[10px] font-mono px-1 py-0.5 rounded bg-(--color-panel) hover:bg-(--color-panel-hi) text-(--color-text-muted) hover:text-(--color-text)"
                  classList={{ "ring-1 ring-(--color-text)": props.clip.color == null }}
                  onClick={() => setClipColor(undefined)}
                >
                  Track colour
                </button>
              </div>
            </Show>
          </div>
          <h2 class="text-sm font-semibold whitespace-nowrap">
            <InlineEdit
              value={props.clip.name ?? ""}
              placeholder={`clip ${props.clip.id}`}
              onCommit={(v) =>
                emitClipChange({
                  ...props.clip,
                  name: v.trim() === "" ? undefined : v.trim(),
                })
              }
            />
          </h2>
          <Show when={phraseLengthBars() != null}>
            <label class="flex items-center gap-1 text-[10px] text-(--color-text-muted)" title="Phrase length in bars. A clip longer than its phrase repeats it.">
              <DecimalInput aria-label="Phrase length in bars" min="0.25" step="0.25"
                class="w-11 rounded bg-(--color-bg) px-1 py-1 font-mono text-(--color-text-dim)"
                value={Number(phraseLengthBars()!.toFixed(3))}
                onFocus={() => props.onBeginNoteEdit?.()}
                onInput={(event) => {
                  const bars = Number(event.currentTarget.value);
                  if (!Number.isFinite(bars) || bars < .25) return;
                  if (props.phraseMode) emitClipChange({ ...props.clip, length_bars: bars });
                  else props.onChangePhraseLength?.(bars);
                }} /><span>{phraseLengthUnit(phraseLengthBars()!, props.beatsPerBar)}</span>
            </label>
          </Show>
          <span class="sr-only">{props.clip.notes.length} notes · {pitchRange()}</span>
          <Show when={selectedChordName()}><span class="text-[10px] text-(--color-accent-bright)">{selectedChordName()}</span></Show>
          <Show when={!props.phraseMode}>
          <div class="relative shrink-0">
            <button
              class="icon-button toggle"
              aria-expanded={clipMenuOpen()}
              onClick={() => toggleHeaderMenu(clipMenuOpen, setClipMenuOpen)}
              title="Clip settings — transpose · gain · fades" aria-label="Clip settings"
            >
              <UiIcon name="notes" size={16}/>
            </button>
            <Show when={clipMenuOpen()}>
              <div
                class="absolute top-full left-0 mt-1 z-30 bg-(--color-surface) border border-(--color-border-strong) rounded-lg shadow-2xl p-3 flex flex-col gap-2"
                onPointerDown={(e) => e.stopPropagation()}
              >
          <div class="flex items-center gap-1 text-[10px] font-mono text-(--color-text-muted) tabular">
            <span class="uppercase tracking-wider w-3" title="clip transpose">T</span>
            <button
              class="w-5 h-3.5 leading-none rounded bg-(--color-panel) hover:bg-(--color-panel-hi) hover:text-(--color-text)"
              onClick={() => setClipTranspose(clipTranspose() - 12)}
              title="down an octave"
            >
              −12
            </button>
            <button
              class="w-4 h-3.5 leading-none rounded bg-(--color-panel) hover:bg-(--color-panel-hi) hover:text-(--color-text)"
              onClick={() => setClipTranspose(clipTranspose() - 1)}
              title="down a semitone"
            >
              −
            </button>
            <span
              class="w-10 text-center cursor-pointer hover:text-(--color-text)"
              classList={{ "text-(--color-accent-bright)": clipTranspose() !== 0 }}
              onDblClick={() => setClipTranspose(0)}
              title="clip pitch offset (double-click to reset)"
            >
              {formatSemitones(clipTranspose())}
            </span>
            <button
              class="w-4 h-3.5 leading-none rounded bg-(--color-panel) hover:bg-(--color-panel-hi) hover:text-(--color-text)"
              onClick={() => setClipTranspose(clipTranspose() + 1)}
              title="up a semitone"
            >
              +
            </button>
            <button
              class="w-5 h-3.5 leading-none rounded bg-(--color-panel) hover:bg-(--color-panel-hi) hover:text-(--color-text)"
              onClick={() => setClipTranspose(clipTranspose() + 12)}
              title="up an octave"
            >
              +12
            </button>
          </div>
          <div class="flex items-center gap-1 text-[10px] font-mono text-(--color-text-muted) tabular shrink-0">
            <span class="uppercase tracking-wider" title="clip gain">G</span>
            <button
              class="w-4 h-3.5 leading-none rounded bg-(--color-panel) hover:bg-(--color-panel-hi) hover:text-(--color-text)"
              onClick={() => setClipGain(clipGain() - 0.05)}
              title="quieter"
            >
              −
            </button>
            <span
              class="min-w-9 px-0.5 text-center cursor-pointer hover:text-(--color-text)"
              classList={{ "text-(--color-accent-bright)": clipGain() < 1 }}
              onDblClick={() => setClipGain(1)}
              title="Clip volume. Double-click to reset."
            >
              {formatGainDb(clipGain())}
            </span>
            <button
              class="w-4 h-3.5 leading-none rounded bg-(--color-panel) hover:bg-(--color-panel-hi) hover:text-(--color-text)"
              onClick={() => setClipGain(clipGain() + 0.05)}
              title="louder (max 100%)"
            >
              +
            </button>
          </div>
          <div class="flex items-center gap-1 text-[10px] font-mono text-(--color-text-muted) tabular shrink-0" title="clip fades (beats) — ramp note velocities at the clip edges">
            <span class="uppercase tracking-wider">F</span>
            <span title="fade in" class="text-(--color-text-dim)">⟩</span>
            <button
              class="w-4 h-3.5 leading-none rounded bg-(--color-panel) hover:bg-(--color-panel-hi) hover:text-(--color-text)"
              onClick={() => setClipFadeIn(clipFadeIn() - fadeStep())}
              title="shorter fade-in"
            >
              −
            </button>
            <span
              class="min-w-7 px-0.5 text-center cursor-pointer hover:text-(--color-text)"
              classList={{ "text-(--color-accent-bright)": clipFadeIn() > 0 }}
              onDblClick={() => setClipFadeIn(0)}
              title="Fade-in length. Double-click to clear."
            >
              {formatBeats(clipFadeIn())}
            </span>
            <button
              class="w-4 h-3.5 leading-none rounded bg-(--color-panel) hover:bg-(--color-panel-hi) hover:text-(--color-text)"
              onClick={() => setClipFadeIn(clipFadeIn() + fadeStep())}
              title="longer fade-in"
            >
              +
            </button>
            <span title="fade out" class="text-(--color-text-dim) pl-0.5">⟨</span>
            <button
              class="w-4 h-3.5 leading-none rounded bg-(--color-panel) hover:bg-(--color-panel-hi) hover:text-(--color-text)"
              onClick={() => setClipFadeOut(clipFadeOut() - fadeStep())}
              title="shorter fade-out"
            >
              −
            </button>
            <span
              class="min-w-7 px-0.5 text-center cursor-pointer hover:text-(--color-text)"
              classList={{ "text-(--color-accent-bright)": clipFadeOut() > 0 }}
              onDblClick={() => setClipFadeOut(0)}
              title="Fade-out length. Double-click to clear."
            >
              {formatBeats(clipFadeOut())}
            </span>
            <button
              class="w-4 h-3.5 leading-none rounded bg-(--color-panel) hover:bg-(--color-panel-hi) hover:text-(--color-text)"
              onClick={() => setClipFadeOut(clipFadeOut() + fadeStep())}
              title="longer fade-out"
            >
              +
            </button>
          </div>
              </div>
            </Show>
          </div>
          </Show>
        </div>
        <div class="ml-auto flex items-center gap-2 text-xs text-(--color-text-muted)">
          <div class="flex min-w-0 items-center gap-1" role="group" aria-label="Active modes">
            <Show when={stepMode()}>
              <ModeChip label="Step mode" description="A click on a note deletes it." onTurnOff={() => setStepMode(false)} />
            </Show>
            <Show when={stepEntry()}>
              <ModeChip label="Step input" description="Played notes are written at the step cursor." onTurnOff={toggleStepEntry} />
            </Show>
            <Show when={chordOn()}>
              <ModeChip label={`Chord: ${chord().name}`} description="A click on the grid adds the whole chord." onTurnOff={() => props.onChangeChord(CHORD_OFF.name)} />
            </Show>
            <Show when={scaleOn()}>
              <ModeChip
                label={`Scale: ${PITCH_CLASS_NAMES[props.scaleRootPc]} ${scale().name}`}
                description="New and moved notes land on the nearest row in the scale."
                onTurnOff={() => props.onChangeScale(props.scaleRootPc, CHROMATIC.name)}
              />
            </Show>
            <Show when={musicalTyping()}>
              <ModeChip
                label={typingOctave() === 0 ? "Typing" : `Typing ${typingOctave() > 0 ? "+" : "−"}${Math.abs(typingOctave())} oct`}
                description="Letter keys play notes. Z and X change the octave."
                onTurnOff={() => setMusicalTyping(false)}
              />
            </Show>
          </div>
          <Show when={motionOpen()}>
            <section role="dialog" aria-label="Note motion" class="fixed right-4 top-28 z-80 w-[min(440px,calc(100vw-32px))] max-h-[calc(100vh-128px)] overflow-y-auto rounded-xl border border-(--color-border-strong) bg-(--color-panel) p-3 shadow-2xl"
              onPointerDown={(e) => e.stopPropagation()}
              onKeyDown={(e) => { e.stopPropagation(); if (e.key === "Escape") setMotionOpen(false); }}>
              <header class="mb-3 flex items-center justify-between gap-3 text-[11px]">
                <div class="flex items-center gap-1" data-note-edit-scope onPointerEnter={() => setScopeHovered(true)} onPointerLeave={() => setScopeHovered(false)}>
                  <button class="toggle inline-flex items-center gap-1 rounded-md px-2 py-1 text-[13px] font-medium" disabled={selection().size === 0} aria-pressed={noteEditScope() === "selected"} aria-label={`Edit selected ${selection().size} notes`} onClick={() => setNoteEditScope("selected")}><UiIcon name="pattern" size={12} /> {selection().size}</button>
                  <button class="toggle inline-flex items-center gap-1 rounded-md px-2 py-1 text-[13px] font-medium" aria-pressed={noteEditScope() === "all"} aria-label={`Edit all ${props.clip.notes.length} notes`} onClick={() => setNoteEditScope("all")}><UiIcon name="notes" size={12} /> {props.clip.notes.length}</button>
                  <span class="sr-only" aria-live="polite">{noteEditTarget().label}</span>
                </div>
                <button aria-label="Close note motion" class="icon-button" onClick={() => setMotionOpen(false)}><UiIcon name="close" size={15} /></button>
              </header>
              <NoteMotionControls
                bpm={props.session?.bpm}
                notes={props.clip.notes.filter((_, i) => noteEditTarget().indices.has(i))}
                onBeginEdit={props.onBeginNoteEdit}
                onTransform={(edit) => commitNotes(props.clip.notes.map((note, i) => noteEditTarget().indices.has(i) ? edit(note) : note))}
              />
              <Show when={props.onOpenMotion}>
                <button class="mt-3 w-full rounded-md border border-(--color-border) px-3 py-2 text-[11px] hover:bg-(--color-panel-hi)"
                  onClick={() => { setMotionOpen(false); props.onOpenMotion?.(); }}>Track motion →</button>
              </Show>
            </section>
          </Show>
          <label class="flex items-center gap-1 font-mono">
            <UiIcon name="grid" size={14} class="text-(--color-text-muted)" />
            <select
              class="bg-(--color-bg) border border-(--color-border) rounded px-1 py-0.5 text-(--color-text) outline-none focus:border-(--color-accent)"
              value={props.gridSubdivisions}
              aria-label="Note grid" title="Note grid. Notes snap to it. A click draws a note one grid step long, or as long as the last note you drew or resized. Drag right to draw a longer note."
              onChange={(e) => props.onChangeGrid(Number(e.currentTarget.value))}
            >
              <For each={GRID_OPTIONS}>{(o) => (
                <option value={o.value}>{o.label}</option>
              )}</For>
            </select>
          </label>
          <Show when={stepRowsOf(range()) && (!props.drumView || range().kind === "kit") && !stepRowDrum()}>
            <button
              type="button"
              class="h-7 shrink-0 rounded-md border border-(--color-border) px-2 text-xs text-(--color-text-muted) hover:bg-(--color-hover) hover:text-(--color-text) disabled:opacity-50"
              disabled={!fitsStepRows(range(), props.clip.notes)}
              title={fitsStepRows(range(), props.clip.notes)
                ? range().kind === "kit" ? "Show the kit as one row of steps per pad" : "Show this drum as one row of steps"
                : range().kind === "kit"
                  ? "Some notes are on rows without a pad. Move them to a pad's row to show steps."
                  : "Some notes are on other rows. Move them to the drum's row to show steps."}
              onClick={() => setStepRowChoice(null)}
            >
              Show steps
            </button>
          </Show>
          <Show when={props.onOpenSound || props.onOpenEffects}>
            <div class="flex min-w-0 items-center gap-0.5 rounded-md border border-(--color-border) bg-(--color-surface)">
              <Show when={props.onOpenSound}>
                <button class="flex h-8 max-w-36 items-center gap-1.5 rounded-l-md px-2 text-xs text-(--color-text) hover:bg-(--color-hover)"
                  aria-label={`Open sound ${props.soundName ?? ""}`.trim()} title="Show the sound in the Track panel" onClick={() => props.onOpenSound?.()}>
                  <UiIcon name="sound" size={14} /><span class="truncate">{props.soundName ?? "Sound"}</span>
                </button>
              </Show>
              <Show when={(props.soundUsageCount ?? 0) > 1}>
                <span class="shrink-0 px-1 text-[10px] text-(--color-text-muted)" title={`A change to the sound changes ${props.soundUsageCount} phrases`}>Shared · {props.soundUsageCount}</span>
              </Show>
              <Show when={props.onOpenEffects}>
                <button class="flex h-8 shrink-0 items-center gap-1 whitespace-nowrap rounded px-1.5 text-[10px] text-(--color-text-muted) hover:bg-(--color-hover)"
                  aria-label="Open effects" title="Show the effects in the Track panel" onClick={() => props.onOpenEffects?.()}>
                  <UiIcon name="effects" size={13} />Effects
                </button>
              </Show>
            </div>
          </Show>
          <Show when={props.onOpenMotion}>
            <button class="flex h-8 shrink-0 items-center gap-1 whitespace-nowrap rounded px-1.5 text-[10px] text-(--color-text-muted) hover:bg-(--color-hover)" title="Change this track's sound over time" onClick={() => props.onOpenMotion?.()}><UiIcon name="automation" size={13} />Track motion</button>
          </Show>
          <div class="relative shrink-0">
            <button
              class="icon-button toggle"
              aria-label="Piano roll settings"
              aria-expanded={settingsOpen()}
              title="Piano roll settings"
              onClick={() => {
                setSettingsOpen((open) => !open);
                closeHeaderMenus();
              }}
            >
              <UiIcon name="settings" size={16} />
            </button>
            <Show when={settingsOpen()}>
              <section
                role="dialog"
                aria-label="Piano roll settings"
                class="absolute right-0 top-full mt-1 z-40 w-44 rounded-lg border border-(--color-border-strong) bg-(--color-surface) p-1.5 shadow-2xl"
                onPointerDown={(e) => e.stopPropagation()}
              >
                <button class="chip-button hover:chip-button-hover w-full px-2 text-left" onClick={() => { setSettingsOpen(false); toggleHeaderMenu(keyMenuOpen, setKeyMenuOpen); }}>Key & scale</button>
                <button class="chip-button hover:chip-button-hover w-full px-2 text-left" onClick={() => { setSettingsOpen(false); toggleHeaderMenu(entryMenuOpen, setEntryMenuOpen); }}>Entry</button>
                <button class="chip-button hover:chip-button-hover w-full px-2 text-left" onClick={() => { setSettingsOpen(false); toggleHeaderMenu(viewMenuOpen, setViewMenuOpen); }}>View</button>
                <button class="chip-button hover:chip-button-hover w-full px-2 text-left" onClick={() => { setSettingsOpen(false); setArpOpen(true); }}>Note tools</button>
              </section>
            </Show>
          </div>
          {/* Key / scale — grouped (sprint 590). */}
          <div class="relative shrink-0">
            <Show when={keyMenuOpen()}>
              <div
                class="absolute top-full right-0 mt-1 z-30 w-52 bg-(--color-surface) border border-(--color-border-strong) rounded-lg shadow-2xl p-3 flex flex-col gap-2"
                onPointerDown={(e) => e.stopPropagation()}
              >
                <div class="text-[10px] uppercase tracking-wider text-(--color-text-muted)">Scale</div>
                <div class="flex items-center gap-1 font-mono">
                  <select
                    class="flex-1 bg-(--color-bg) border border-(--color-border) rounded px-1 py-0.5 text-(--color-text) outline-none focus:border-(--color-accent)"
                    value={props.scaleRootPc}
                    onChange={(e) => props.onChangeScale(Number(e.currentTarget.value), props.scaleName)}
                    title="scale root note"
                  >
                    <For each={PITCH_CLASS_NAMES}>{(n, i) => (
                      <option value={i()}>{n}</option>
                    )}</For>
                  </select>
                  <select
                    class="flex-[2] bg-(--color-bg) border border-(--color-border) rounded px-1 py-0.5 text-(--color-text) outline-none focus:border-(--color-accent)"
                    value={props.scaleName}
                    onChange={(e) => props.onChangeScale(props.scaleRootPc, e.currentTarget.value)}
                    title="scale — highlights in-scale rows and snaps notes"
                  >
                    <For each={SCALES}>{(s) => (
                      <option value={s.name}>{s.name}</option>
                    )}</For>
                  </select>
                </div>
                <div class="text-[10px] uppercase tracking-wider text-(--color-text-muted) pt-1">Chord stamp</div>
                <select
                  class="bg-(--color-bg) border border-(--color-border) rounded px-1 py-0.5 text-(--color-text) outline-none focus:border-(--color-accent) font-mono"
                  classList={{ "border-(--color-accent) text-(--color-accent-bright)": chordOn() }}
                  value={props.chordName}
                  onChange={(e) => props.onChangeChord(e.currentTarget.value)}
                  title="chord stamp — a click drops the whole chord rooted on that row"
                >
                  <For each={CHORDS}>{(c) => (
                    <option value={c.name}>{c.name}</option>
                  )}</For>
                </select>
              </div>
            </Show>
          </div>
          {/* Entry modes — grouped (sprint 590). */}
          <div class="relative shrink-0">
            <Show when={entryMenuOpen()}>
              <div
                class="absolute top-full right-0 mt-1 z-30 w-56 bg-(--color-surface) border border-(--color-border-strong) rounded-lg shadow-2xl p-2 flex flex-col gap-1"
                onPointerDown={(e) => e.stopPropagation()}
              >
                <button
                  class="toggle rounded-md px-2 py-1 text-left text-[13px] font-medium"
                  aria-pressed={stepMode()}
                  onClick={() => setStepMode((v) => !v)}
                  title={
                    stepMode()
                      ? "step mode on — click a cell to add a 1-cell note, click a note to remove it"
                      : "step mode — click cells to toggle fixed-length notes (drum-style)"
                  }
                >
                  Step
                </button>
                <button
                  class="toggle rounded-md px-2 py-1 text-left text-[13px] font-medium"
                  aria-pressed={stepEntry()}
                  onClick={toggleStepEntry}
                  title={
                    stepEntry()
                      ? "step entry on — play notes/chords to write them at the cursor; → rest, Backspace back"
                      : "step entry — play a MIDI keyboard or type to lay notes chord-by-chord at the step cursor"
                  }
                >
                  Step In
                </button>
                <button
                  class="toggle rounded-md px-2 py-1 text-left text-[13px] font-medium"
                  aria-pressed={musicalTyping()}
                  onClick={() => setMusicalTyping((v) => !v)}
                  title={
                    musicalTyping()
                      ? "musical typing on — A row = white keys, W row = black, Z/X octave (letter shortcuts paused)"
                      : "musical typing — play notes on the computer keyboard (no MIDI hardware needed)"
                  }
                >
                  ⌨ Typing{musicalTyping() ? ` · ${typingOctave() >= 0 ? "+" : ""}${typingOctave()}` : ""}
                </button>
              </div>
            </Show>
          </div>
          {/* View toggles — grouped (sprint 590). */}
          <div class="relative shrink-0">
            <Show when={viewMenuOpen()}>
              <div
                class="absolute top-full right-0 mt-1 z-30 w-52 bg-(--color-surface) border border-(--color-border-strong) rounded-lg shadow-2xl p-2 flex flex-col gap-1"
                onPointerDown={(e) => e.stopPropagation()}
              >
                <button
                  class="chip-button hover:chip-button-hover px-2 text-left"
                  onClick={() => {
                    zoomToSelection();
                    closeHeaderMenus();
                  }}
                  title="frame the selection (or all notes) — fit them on both axes (F)"
                >
                  Frame selection
                </button>
                <Show when={props.onChangeDrumView}>
                  <button
                    class="toggle rounded-md px-2 py-1 text-left text-[13px] font-medium"
                    aria-pressed={!!props.drumView}
                    onClick={() => props.onChangeDrumView?.(!props.drumView)}
                    title={
                      props.drumView
                        ? "drum view on — kit-lane labels (Kick / Snare / …), non-kit rows dimmed, step mode auto-enabled"
                        : "drum view — lay down beats on labelled GM-kit rows (kick, snare, hats, toms)"
                    }
                  >
                    Drum lanes
                  </button>
                </Show>
                <button
                  class="toggle rounded-md px-2 py-1 text-left text-[13px] font-medium"
                  aria-pressed={pcColors()}
                  onClick={() => setPcColors((v) => !v)}
                  title="colour notes by pitch class — every C is the same hue, every C♯ another, etc."
                >
                  Pitch-class colours
                </button>
                <button
                  class="toggle rounded-md px-2 py-1 text-left text-[13px] font-medium"
                  aria-pressed={showGhosts()}
                  onClick={() => setShowGhosts((v) => !v)}
                  title="Show notes from this track's other clips"
                >
                  Ghost notes
                </button>
              </div>
            </Show>
          </div>
        </div>
        <div class="relative">
          <Show when={arpOpen()}>
            <div
              class="absolute top-full right-0 mt-1 z-20 w-56 bg-(--color-surface) border border-(--color-border-strong) rounded shadow-lg p-3 flex flex-col gap-2 text-xs"
              // Each click on a tool is its own undo step. The capture phase
              // runs before the tool's own click handler commits.
              ref={(el) => el.addEventListener("click", () => props.onBeginNoteEdit?.(), true)}
            >
              <div class="text-[10px] uppercase tracking-wider text-(--color-text-muted)">
                {selection().size > 0
                  ? `${selection().size} selected note${selection().size === 1 ? "" : "s"}`
                  : `all ${props.clip.notes.length} note${props.clip.notes.length === 1 ? "" : "s"}`}
              </div>
              <div class="flex items-center gap-1">
                <button class="chip-button hover:chip-button-hover px-2 flex-1" onClick={quantizeNotes} title="snap start & length toward the grid">Quantize</button>
                <button class="chip-button hover:chip-button-hover px-1.5" onClick={quantizeStartsOnly} title="snap only the note starts toward the grid — keep their lengths">Starts</button>
                <select
                  class="bg-(--color-bg) border border-(--color-border) rounded px-1 py-0.5 text-(--color-text) outline-none focus:border-(--color-accent) font-mono"
                  value={quantizeStrength()}
                  onChange={(e) => setQuantizeStrength(Number(e.currentTarget.value))}
                  title="quantize strength — how far notes move toward the grid"
                >
                  <For each={[1, 0.75, 0.5, 0.25]}>{(v) => (
                    <option value={v}>{Math.round(v * 100)}%</option>
                  )}</For>
                </select>
              </div>
              <div class="grid grid-cols-2 gap-1">
                <button class="chip-button hover:chip-button-hover px-2" onClick={humanizeNotes} title="random timing & velocity wobble">Humanize</button>
                <button class="chip-button hover:chip-button-hover px-2" onClick={legatoNotes} title="extend each note (or chord) to the next event">Legato</button>
                <button class="chip-button hover:chip-button-hover px-2" onClick={strumNotes} title="stagger each chord's notes low → high">Strum</button>
                <button class="chip-button hover:chip-button-hover px-2" onClick={joinNotes} title="merge consecutive same-pitch notes whose ends touch (inverse of Chop)">Join</button>
                <button class="chip-button hover:chip-button-hover px-2" onClick={reverseNotes} title="retrograde — mirror the notes' timing within their span">Reverse</button>
                <button class="chip-button hover:chip-button-hover px-2" onClick={invertPitches} title="mirror each pitch around the centre of the target range — classic compositional retrograde">Invert</button>
                <button class="chip-button hover:chip-button-hover px-2" onClick={() => doubleOctave(1)} title="add a copy of each note an octave above">Double ↑oct</button>
                <button class="chip-button hover:chip-button-hover px-2" onClick={() => doubleOctave(-1)} title="add a copy of each note an octave below">Double ↓oct</button>
                <Show when={scaleOn()}>
                  <button class="chip-button hover:chip-button-hover px-2" onClick={snapNotesToScale} title="move notes to the nearest in-scale pitch">To scale</button>
                  <button class="chip-button hover:chip-button-hover px-2" onClick={() => selectByScale(true)} title="select every note whose pitch is in the scale">Sel. in</button>
                  <button class="chip-button hover:chip-button-hover px-2" onClick={() => selectByScale(false)} title="select every out-of-scale note (accidentals)">Sel. out</button>
                </Show>
              </div>
              <div class="flex items-center gap-1">
                <button class="chip-button hover:chip-button-hover px-2 flex-1" onClick={chopNotes} title="split each note into equal back-to-back pieces (stutter / ratchet)">Chop</button>
                <select
                  class="bg-(--color-bg) border border-(--color-border) rounded px-1 py-0.5 text-(--color-text) outline-none focus:border-(--color-accent) font-mono"
                  value={chopCount()}
                  onChange={(e) => setChopCount(Number(e.currentTarget.value))}
                  title="how many pieces to chop each note into"
                >
                  <For each={[2, 3, 4, 6, 8, 12, 16]}>{(v) => (
                    <option value={v}>×{v}</option>
                  )}</For>
                </select>
              </div>
              <div class="flex items-center gap-1">
                <button class="chip-button hover:chip-button-hover px-2 flex-1" onClick={() => rollNotes(rollRate())} title="repeat each note at a fixed rate to fill its length — like note-repeat / drum-roll">Roll</button>
                <select
                  class="bg-(--color-bg) border border-(--color-border) rounded px-1 py-0.5 text-(--color-text) outline-none focus:border-(--color-accent) font-mono"
                  value={rollRate()}
                  onChange={(e) => setRollRate(Number(e.currentTarget.value))}
                  title="pulse rate for the roll"
                >
                  <option value={1}>1/4</option>
                  <option value={0.5}>1/8</option>
                  <option value={0.25}>1/16</option>
                  <option value={0.125}>1/32</option>
                  <option value={0.0625}>1/64</option>
                  <option value={2 / 3}>1/8T</option>
                  <option value={1 / 3}>1/16T</option>
                </select>
              </div>
              <Show when={scaleOn()}>
                <div class="border-t border-(--color-border) pt-2 flex flex-col gap-1.5">
                  <div class="text-[10px] uppercase tracking-wider text-(--color-text-muted)">Pitch (in scale)</div>
                  <div class="grid grid-cols-4 gap-1">
                    <button class="chip-button hover:chip-button-hover px-1" onClick={() => transposeByDegrees(transformTargetIndices(), 1)} title="move up one scale degree — stays in key">+deg</button>
                    <button class="chip-button hover:chip-button-hover px-1" onClick={() => transposeByDegrees(transformTargetIndices(), -1)} title="move down one scale degree — stays in key">−deg</button>
                    <button class="chip-button hover:chip-button-hover px-1" onClick={() => transposeByDegrees(transformTargetIndices(), scale().intervals.length)} title="move up one octave along the scale">+oct</button>
                    <button class="chip-button hover:chip-button-hover px-1" onClick={() => transposeByDegrees(transformTargetIndices(), -scale().intervals.length)} title="move down one octave along the scale">−oct</button>
                  </div>
                </div>
              </Show>
              <div class="border-t border-(--color-border) pt-2 flex flex-col gap-1.5">
                <div class="text-[10px] uppercase tracking-wider text-(--color-text-muted)">Length</div>
                <div class="grid grid-cols-5 gap-1">
                  <button class="chip-button hover:chip-button-hover px-1" onClick={() => transformTargetLengths({ k: "scale", factor: 2 })} title="double each note's length">×2</button>
                  <button class="chip-button hover:chip-button-hover px-1" onClick={() => transformTargetLengths({ k: "scale", factor: 0.5 })} title="halve each note's length">÷2</button>
                  <button class="chip-button hover:chip-button-hover px-1" onClick={() => transformTargetLengths({ k: "set", beats: 1 })} title="set every note to 1/4 (1 beat)">1/4</button>
                  <button class="chip-button hover:chip-button-hover px-1" onClick={() => transformTargetLengths({ k: "set", beats: 0.5 })} title="set every note to 1/8 (½ beat)">1/8</button>
                  <button class="chip-button hover:chip-button-hover px-1" onClick={() => transformTargetLengths({ k: "set", beats: 0.25 })} title="set every note to 1/16 (¼ beat)">1/16</button>
                </div>
              </div>
              <div class="border-t border-(--color-border) pt-2 flex flex-col gap-1.5">
                <div class="text-[10px] uppercase tracking-wider text-(--color-text-muted)">Velocity</div>
                <div class="grid grid-cols-3 gap-1">
                  <button class="chip-button hover:chip-button-hover px-1" onClick={() => mapTargetVelocities((v) => v * 1.1)} title="raise every target velocity by 10% (clipped at 1)">+10%</button>
                  <button class="chip-button hover:chip-button-hover px-1" onClick={() => mapTargetVelocities((v) => v * 0.9)} title="lower every target velocity by 10%">−10%</button>
                  <button class="chip-button hover:chip-button-hover px-1" onClick={() => randomizeVelocities()} title="random velocity wobble (±18%)">Random</button>
                  <button class="chip-button hover:chip-button-hover px-1" onClick={() => scaleVelocitySpread(0.5)} title="squeeze velocities toward their average">Compress</button>
                  <button class="chip-button hover:chip-button-hover px-1" onClick={() => scaleVelocitySpread(1.6)} title="stretch velocities away from their average">Expand</button>
                  <button class="chip-button hover:chip-button-hover px-1" onClick={() => mapTargetVelocities(() => 0.8)} title="reset every target velocity to the default (0.8)">Reset</button>
                  <button class="chip-button hover:chip-button-hover px-1" onClick={() => fadeVelocities(true)} title="ramp velocity up across the notes (quiet → loud)">Fade in</button>
                  <button class="chip-button hover:chip-button-hover px-1" onClick={() => fadeVelocities(false)} title="ramp velocity down across the notes (loud → quiet)">Fade out</button>
                </div>
              </div>
              <div class="border-t border-(--color-border) pt-2 flex flex-col gap-1.5">
                <div class="text-[10px] uppercase tracking-wider text-(--color-text-muted)">Arpeggiate</div>
                <label class="flex items-center justify-between gap-2 font-mono">
                  <span class="text-(--color-text-muted)">Direction</span>
                  <select
                    class="bg-(--color-bg) border border-(--color-border) rounded px-1 py-0.5 text-(--color-text) outline-none focus:border-(--color-accent)"
                    value={arpDir()}
                    onChange={(e) => setArpDir(e.currentTarget.value as ArpDirection)}
                  >
                    <For each={ARP_DIRECTIONS}>{(d) => (
                      <option value={d.value}>{d.label}</option>
                    )}</For>
                  </select>
                </label>
                <label class="flex items-center justify-between gap-2 font-mono">
                  <span class="text-(--color-text-muted)">Rate</span>
                  <select
                    class="bg-(--color-bg) border border-(--color-border) rounded px-1 py-0.5 text-(--color-text) outline-none focus:border-(--color-accent)"
                    value={arpRateIdx()}
                    onChange={(e) => setArpRateIdx(Number(e.currentTarget.value))}
                  >
                    <For each={ARP_RATES}>{(r, i) => (
                      <option value={i()}>{r.label}</option>
                    )}</For>
                  </select>
                </label>
                <label class="flex items-center justify-between gap-2 font-mono">
                  <span class="text-(--color-text-muted)">Octaves</span>
                  <select
                    class="bg-(--color-bg) border border-(--color-border) rounded px-1 py-0.5 text-(--color-text) outline-none focus:border-(--color-accent)"
                    value={arpOctaves()}
                    onChange={(e) => setArpOctaves(Number(e.currentTarget.value))}
                  >
                    <For each={[1, 2, 3]}>{(n) => (
                      <option value={n}>{n}</option>
                    )}</For>
                  </select>
                </label>
                <label class="flex items-center justify-between gap-2 font-mono">
                  <span class="text-(--color-text-muted)">Gate</span>
                  <select
                    class="bg-(--color-bg) border border-(--color-border) rounded px-1 py-0.5 text-(--color-text) outline-none focus:border-(--color-accent)"
                    value={arpGate()}
                    onChange={(e) => setArpGate(Number(e.currentTarget.value))}
                  >
                    <For each={ARP_GATES}>{(g) => (
                      <option value={g.value}>{g.label}</option>
                    )}</For>
                  </select>
                </label>
                <button class="chip-button hover:chip-button-hover mt-0.5" onClick={applyArp}>
                  Make arpeggio
                </button>
              </div>
            </div>
          </Show>
        </div>
        <Show when={!props.phraseMode}>
        <button
          class="icon-button toggle"
          aria-pressed={looping()}
          onClick={toggleLoop}
          title={
            looping()
              ? "stop tiling the clip's content across its length"
              : "tile the clip's content (rounded to a whole bar) across its length"
          }
          aria-label="Loop clip"
        >
          <UiIcon name="tile" size={16} />
        </button>
        </Show>
        <Show when={!props.phraseMode && props.onStepClip}>
          <button
            class="icon-button"
            disabled={!props.hasPrevClip}
            onClick={() => props.onStepClip?.(-1)}
            title="Open the previous phrase on this track (⌘←)"
            aria-label="Previous clip"
          >
            <UiIcon name="chevronLeft" size={16} />
          </button>
          <button
            class="icon-button"
            disabled={!props.hasNextClip}
            onClick={() => props.onStepClip?.(1)}
            title="Open the next phrase on this track (⌘→)"
            aria-label="Next clip"
          >
            <UiIcon name="chevronRight" size={16} />
          </button>
        </Show>
        <Show when={props.onAudition}>
          <button class="icon-button toggle" aria-label={props.isPlaying ? "Stop phrase" : "Play phrase"} title="Play / stop phrase · Space" aria-pressed={props.isPlaying} onClick={() => props.onAudition?.()}><UiIcon name={props.isPlaying ? "stop" : "play"} size={16} /></button>
        </Show>
        <button class="icon-button toggle" aria-label="Velocity lane" title="Velocity overview" aria-pressed={showVelocityLane()} onClick={() => setShowVelocityLane(!showVelocityLane())}><UiIcon name="velocity" size={16}/></button>
        <button
          class="icon-button"
          onClick={() => props.onClose()}
          aria-label={props.phraseMode ? "Back to phrase canvas" : "Close piano roll"}
          title={props.phraseMode ? "Zoom out to canvas · Esc" : "Close piano roll"}
        >
          <UiIcon name={props.phraseMode ? "chevronLeft" : "close"} size={16} />
        </button>
      </header>

      <Show when={motionBrush()}>{(brush) => <div class="fixed z-[100] pointer-events-none grid h-8 w-8 place-items-center rounded-full border border-(--color-accent-bright) bg-(--color-surface) text-(--color-accent-bright) shadow-lg" style={{ left: `${brush().x + 12}px`, top: `${brush().y - 16}px` }}><UiIcon name={brush().kind === "vibrato" ? "wave" : brush().kind === "tremolo" ? "pulse" : "rise"} size={18} /></div>}</Show>

      <Show when={!stepRowDrum()} fallback={
        <DrumStepRow
          rows={stepRowDrum()!}
          notes={props.clip.notes}
          totalBeats={totalBeats()}
          viewBeats={phraseLengthBars() == null ? undefined : rollViewBeats(phraseLengthBars()! * props.beatsPerBar, totalBeats(), props.beatsPerBar)}
          beatsPerBar={props.beatsPerBar}
          gridDenom={gridDenom()}
          pixelsPerBeat={props.pixelsPerBeat}
          color={clipColor()}
          playheadBeats={props.playheadBeats}
          isPlaying={props.isPlaying}
          onToggle={(pitch, index) => {
            const denom = gridDenom();
            const velocity = inheritedNoteVelocity(lastVelocity());
            commitNotes((notes) => toggleStep(notes, pitch, index, denom, velocity));
          }}
          onVelocity={(pitch, index, velocity) => {
            const denom = gridDenom();
            commitNotes((notes) => setStepVelocity(notes, pitch, index, denom, velocity));
          }}
          onGestureStart={openPointerUndoStep}
          onGestureEnd={closePointerUndoStep}
          onPlayRow={onKeyPress}
          onDropFile={((current) => current.kind === "kit" && current.pads ? props.onDropFileOnPad : undefined)(range())}
          onShowKeys={() => setStepRowChoice(false)}
        />
      }>
      <div class="flex-1 min-h-0 flex overflow-hidden">
        <div class="flex flex-col">
          <div
            class="flex items-center justify-center bg-(--color-surface) border-b border-(--color-border) shrink-0 sticky top-0 z-10"
            style={{ height: `${RULER_HEIGHT}px`, width: `${KEY_WIDTH}px` }}
          >
            <Show when={clipTranspose() !== 0}>
              <span
                aria-label="Clip transpose"
                class="rounded bg-(--color-accent)/15 px-1 font-mono text-[10px] text-(--color-accent-bright) tabular"
                title={`Clip transpose. Every note sounds ${Math.abs(clipTranspose())} ${Math.abs(clipTranspose()) === 1 ? "semitone" : "semitones"} ${clipTranspose() > 0 ? "higher" : "lower"} than its row.`}
              >
                {formatSemitones(clipTranspose())}
              </span>
            </Show>
          </div>
          <div ref={keysScrollRef} class="flex-1 overflow-y-scroll" style={{ "scrollbar-width": "none" }} onWheel={onGridWheel}>
            <PianoKeys
              minPitch={MIN_PITCH}
              maxPitch={MAX_PITCH}
              rowHeight={rowHeight()}
              heightForPitch={rowLayout().heightForPitch}
              width={KEY_WIDTH}
              highlightedPitch={hoverPitch()}
              scaleRootPc={scaleOn() && !props.drumView ? props.scaleRootPc : null}
              inScale={scaleOn() && !props.drumView ? inScale : undefined}
              labelOverride={props.drumView ? DRUM_LANES : undefined}
              onPitchContextMenu={onPitchContextMenu}
              onKeyPress={onKeyPress}
              onKeyGliss={onKeyGliss}
              playingPitches={litPitches()}
            />
          </div>
        </div>

        <div
          ref={(element) => {
            // The grid mounts when the roll opens and when the keys replace
            // the step row. Both times it opens on the rows that suit.
            gridRef = element;
            centreOnOpeningPitch();
          }}
          class="flex-1 overflow-auto relative outline-none"
          tabIndex={-1}
          aria-label="Notes"
          onPointerDown={onPanPointerDown}
          onPointerMove={onGridPointerMove}
          onScroll={() => { syncKeysScroll(); if (gridRef) follow.scrolled(gridRef.scrollLeft); }}
          onWheel={onGridWheel}
        >
          {/* Ruler — click to move the playhead */}
          <div
            class="sticky top-0 z-10 bg-(--color-surface) border-b border-(--color-border) cursor-pointer"
            style={{ height: `${RULER_HEIGHT}px`, width: `${gridWidth()}px` }}
            aria-label="Playback timeline"
            title="Click to play from here"
            onPointerDown={onRulerPointerDown}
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
            ref={gridContentRef}
            data-grid
            class="relative cursor-cell select-none"
            style={{ width: `${gridWidth()}px`, height: `${gridHeight()}px` }}
            onPointerDown={onGridPointerDown}
            onContextMenu={(e) => {
              // Suppress the native menu so the right-drag gestures (erase, and
              // ⌥-scrub) aren't interrupted. Right-clicks on a note open the
              // note menu and stop propagation, so they never reach here.
              e.preventDefault();
            }}
          >
            {/* Pitch row striping. With a scale active: in-scale rows get a
                faint lift, the root row an accent tint, out-of-scale rows
                recede. Chromatic: just the usual black-key tint. In drum
                view, kit-pitch rows get the accent tint and everything else
                is dimmed — the scale/key tinting steps aside. The classList
                entries call signals so they stay reactive when toggled. */}
            <For each={Array.from({ length: MAX_PITCH - MIN_PITCH + 1 }, (_, i) => i)}>
              {(row) => {
                const pitch = rowToPitch(row);
                const isC = pitch % 12 === 0;
                const isPitchClass = (pc: number) => ((pitch % 12) + 12) % 12 === pc;
                const isDrumLane = !!props.drumView && pitch in DRUM_LANES;
                const isDrumNonLane = !!props.drumView && !(pitch in DRUM_LANES);
                return (
                  <div
                    class="absolute left-0 right-0 pointer-events-none"
                    classList={{
                      "bg-(--color-accent)/[0.1]":
                        !props.drumView && scaleOn() && isPitchClass(props.scaleRootPc),
                      "bg-(--color-roll-in-scale)":
                        !props.drumView && scaleOn() && inScale(pitch) && !isPitchClass(props.scaleRootPc),
                      "bg-(--color-roll-out-of-scale)":
                        (!props.drumView && scaleOn() && !inScale(pitch)) || isDrumNonLane,
                      "bg-(--color-roll-black-key)":
                        !props.drumView && !scaleOn() && isBlackKey(pitch),
                      "bg-(--color-accent)/[0.12]": isDrumLane,
                      "border-b border-(--color-border)/60": isC,
                      "border-b border-(--color-border)/15": !isC,
                    }}
                    style={{
                      top: `${pitchToY(pitch)}px`,
                      height: `${rowLayout().heightForPitch(pitch)}px`,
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
            {/* Loop-repeat boundaries — content past the first one is a copy */}
            <For each={loopBoundaries()}>
              {(b) => (
                <div
                  class="absolute top-0 bottom-0 w-0.5 pointer-events-none opacity-70"
                  style={{
                    left: `${b * props.pixelsPerBeat}px`,
                    "background-image":
                      "repeating-linear-gradient(to bottom, var(--color-accent) 0 5px, transparent 5px 9px)",
                  }}
                />
              )}
            </For>
            {/* Snap lines between beats, fainter than the beat lines */}
            <For each={minorSnaps()}>
              {(b) => (
                <div
                  class="absolute top-0 bottom-0 w-px bg-(--color-border)/50 pointer-events-none"
                  style={{ left: `${b * props.pixelsPerBeat}px` }}
                />
              )}
            </For>

            {/* Ghost notes — context from other clips, behind the real notes */}
            <For each={showGhosts() ? props.ghostNotes : []}>
              {(g) => (
                <Show when={g.pitch >= MIN_PITCH && g.pitch <= MAX_PITCH && g.length_beats > 1e-6}>
                  <div
                    class="absolute rounded-sm bg-(--color-roll-ghost) pointer-events-none"
                    style={{
                      left: `${g.start_beats * props.pixelsPerBeat}px`,
                      top: `${pitchToY(g.pitch) + 2}px`,
                      width: `${Math.max(2, g.length_beats * props.pixelsPerBeat)}px`,
                      height: `${rowHeight() - 4}px`,
                    }}
                  />
                </Show>
              )}
            </For>

            {/* Glides, from the pitch of one note to the next, under the notes */}
            <Show when={glides().length > 0}>
              <svg class="absolute inset-0 pointer-events-none overflow-visible" width="100%" height="100%" aria-hidden="true" data-glide-lines>
                <For each={glides()}>
                  {(g) => (
                    <line
                      x1={g.startBeat * props.pixelsPerBeat}
                      y1={pitchToY(g.fromPitch) + rowHeight() / 2}
                      x2={g.endBeat * props.pixelsPerBeat}
                      y2={pitchToY(g.toPitch) + rowHeight() / 2}
                      stroke={noteColor(g.toPitch)}
                      stroke-width="2"
                      stroke-linecap="round"
                      stroke-dasharray="3 2"
                      opacity="0.8"
                    />
                  )}
                </For>
              </svg>
            </Show>

            {/* Notes */}
            <For each={props.clip.notes}>
              {(note, idx) => (
                <PianoNote
                  note={brushedNote(note, idx())}
                  bpm={props.session?.bpm ?? 120}
                  onMotionDrag={(event, kind) => motionBrushController.start(event, idx(), kind)}
                  onMotionContextMenu={(event, kind) => onMotionContextMenu(event, idx(), kind)}
                  motionTarget={motionBrush()?.targets.has(idx())}
                  scopeTarget={scopeHovered() && noteEditTarget().indices.has(idx())}
                  pixelsPerBeat={props.pixelsPerBeat}
                  rowHeight={rowHeight()}
                  pitchToY={pitchToY}
                  trackColor={noteColor(note.pitch)}
                  pitchName={midiToName(note.pitch)}
                  selected={isSelected(idx())}
                  playing={isLit(idx())}
                  onPointerDown={(e, mode) => onNotePointerDown(e, idx(), mode)}
                  onDoubleClick={(e) => onNoteDoubleClick(e, idx())}
                  onContextMenu={(e) => onNoteContextMenu(e, idx())}
                  onWheel={(e) => onNoteWheel(e, idx())}
                  onGestureDrop={addGestureByDrop}
                  gestureHovered={gestureHoverIndex() === idx()}
                  onGestureHover={(hovered) => setGestureHoverIndex(hovered ? idx() : null)}
                  index={idx()}
                />
              )}
            </For>

            <Show when={detailNoteIndex() != null && detailNote()}>
              {(() => {
                const width = () => Math.max(220, Math.min(Math.max(300, detailNote()!.length_beats * props.pixelsPerBeat), viewportWidth() - 20));
                const left = () => Math.max(viewportLeft(), Math.min(detailNote()!.start_beats * props.pixelsPerBeat, viewportLeft() + viewportWidth() - width() - 8));
                return <div data-note-detail class="absolute z-30 overflow-hidden rounded-b-xl border border-t-0 bg-(--color-bg) shadow-xl"
                  style={{ left: `${left()}px`, top: `${pitchToY(detailNote()!.pitch) + rowHeight()}px`, width: `${width()}px`, height: `${154 * detailZoom()}px`, opacity: Math.min(1, detailZoom() * 2), "border-color": noteColor(detailNote()!.pitch), "pointer-events": detailZoom() > 0.8 ? "auto" : "none" }}
                  onPointerDown={(event) => event.stopPropagation()}>
                  <div class="absolute right-9 top-1 z-10 flex items-center gap-0.5" data-note-edit-scope onPointerEnter={() => setScopeHovered(true)} onPointerLeave={() => setScopeHovered(false)}>
                    <button class="toggle h-5 rounded px-1.5 text-[10px]" disabled={selection().size === 0} aria-pressed={noteEditScope() === "selected"} aria-label={`Edit selected ${selection().size} notes`} title={`Selected ${selection().size}`} onClick={() => setNoteEditScope("selected")}><UiIcon name="pattern" size={10} /> {selection().size}</button>
                    <button class="toggle h-5 rounded px-1.5 text-[10px]" aria-pressed={noteEditScope() === "all"} aria-label={`Edit all ${props.clip.notes.length} notes`} title={`All ${props.clip.notes.length}`} onClick={() => setNoteEditScope("all")}><UiIcon name="notes" size={10} /> {props.clip.notes.length}</button>
                  </div>
                  <NoteExpressionSurface note={detailNote()!} notes={props.clip.notes.filter((_, index) => noteEditTarget().indices.has(index))} bpm={props.session?.bpm ?? 120} color={noteColor(detailNote()!.pitch)} initialKind={detailKind()}
                    onBeginEdit={() => props.onBeginNoteEdit?.()}
                    onTransform={(edit) => commitNotes(props.clip.notes.map((note, index) => noteEditTarget().indices.has(index) ? edit(note) : note))}
                    onClose={() => animateDetailZoom(0)} />
                </div>;
              })()}
            </Show>

            {/* Marquee rectangle */}
            <Show when={marqueeRect()}>
              {(r) => (
                <div
                  class="absolute pointer-events-none border border-(--color-accent-bright) bg-(--color-accent)/15"
                  style={{
                    left: `${r().x}px`,
                    top: `${r().y}px`,
                    width: `${r().w}px`,
                    height: `${r().h}px`,
                  }}
                />
              )}
            </Show>

            {/* Step-entry cursor — where the next played note/chord lands */}
            <Show when={stepEntry()}>
              <div
                class="absolute top-0 bottom-0 pointer-events-none z-20 bg-(--color-accent)/60"
                style={{
                  left: `${stepCursorBeat() * props.pixelsPerBeat}px`,
                  width: `${Math.max(2, minLength() * props.pixelsPerBeat)}px`,
                  "box-shadow": "0 0 6px var(--color-accent)",
                }}
              />
            </Show>

            {/* Scrub cursor — the option-drag audition position */}
            <Show when={scrubBeat() != null}>
              <div
                class="absolute top-0 bottom-0 w-px bg-(--color-accent-bright) pointer-events-none z-20"
                style={{
                  left: `${scrubBeat()! * props.pixelsPerBeat}px`,
                  "box-shadow": "0 0 6px var(--color-accent-bright)",
                }}
              />
            </Show>

            {/* Transport playhead, shown while it's within this clip's span */}
            <Show
              when={
                props.playheadBeats >= -1e-6 &&
                props.playheadBeats <= totalBeats() + 1e-6
              }
            >
              <Playhead
                positionBeats={Math.max(0, Math.min(totalBeats(), props.playheadBeats))}
                pixelsPerBeat={props.pixelsPerBeat}
                smooth={props.isPlaying}
              />
            </Show>
          </div>

          {/* Velocity lane: shown by default; the toolbar toggle hides it. */}
          <Show when={showVelocityLane() || activeNoteGesture()}>
          <div
            class="sticky bottom-0 z-20 bg-(--color-surface) border-t border-(--color-border-strong)"
            data-velocity-strip
            style={{
              width: `${gridWidth()}px`,
              height: `${VELOCITY_STRIP_HEIGHT}px`,
              "min-width": `${gridWidth()}px`,
            }}
            onPointerDown={onVelStripPointerDown}
          >
            <Show when={!activeNoteGesture()}>
            {/* Lane selector — lives in the lane area itself (not the header),
                matching FL's "swap the bottom lane" idiom. */}
            <div
              class="absolute top-1 left-2 z-30 flex items-center gap-1 text-[10px] uppercase tracking-wider text-(--color-text-muted) font-mono"
              title="Shift-drag a lane to draw a ramp"
              onPointerDown={(e) => e.stopPropagation()}
            >
              <select
                class="bg-(--color-panel) border border-(--color-border) rounded px-1 py-0.5 text-(--color-text) uppercase tracking-wider cursor-pointer hover:border-(--color-accent)"
                title="which per-note expression this lane draws"
                value={laneKey(expressionLane())}
                onChange={(e) => {
                  const val = e.currentTarget.value;
                  if (val === "__new__") {
                    setNewAttrName("");
                    return;
                  }
                  setExpressionLane(laneFromKey(val));
                }}
              >
                <option value="velocity">velocity</option>
                <option value="pan">pan</option>
                <For each={laneSelectorAttrs()}>
                  {(lane) => <option value={laneKey(lane)}>{laneLabel(lane)}</option>}
                </For>
                <option value="__new__">+ new attr…</option>
              </select>
              <Show when={newAttrName() !== null}>
                <input
                  ref={(el) => queueMicrotask(() => el.focus())}
                  class="w-20 bg-(--color-panel) border border-(--color-accent) rounded px-1 py-0.5 text-(--color-text) lowercase"
                  placeholder="name (e.g. dirt)"
                  value={newAttrName() ?? ""}
                  onInput={(e) => setNewAttrName(e.currentTarget.value)}
                  onKeyDown={(e) => {
                    if (e.key === "Escape") {
                      setNewAttrName(null);
                    } else if (e.key === "Enter") {
                      const key = (newAttrName() ?? "").trim();
                      setNewAttrName(null);
                      if (key && key !== "velocity" && key !== "pan") {
                        setExpressionLane({ kind: "attr", name: key });
                      }
                    }
                  }}
                  onBlur={() => setNewAttrName(null)}
                />
              </Show>
            </div>
            {/* Pan lane: a centre reference line at mid-strip (0 = centre). */}
            <Show when={expressionLane().kind === "pan"}>
              <div class="absolute left-0 right-0 border-t border-dashed border-(--color-border-strong) pointer-events-none" style={{ top: `${VELOCITY_STRIP_HEIGHT / 2}px` }} />
            </Show>
            <For each={props.clip.notes}>
              {(note, idx) => {
                const x = () => note.start_beats * props.pixelsPerBeat;
                const disp = () => laneDisplay(note, expressionLane());
                const h = () => disp() * VELOCITY_STRIP_HEIGHT;
                const laneTitle = () => {
                  const lane = expressionLane();
                  if (lane.kind === "velocity") return `vel ${note.velocity.toFixed(2)}`;
                  if (lane.kind === "pan") return `pan ${(note.attributes?.pan ?? 0).toFixed(2)}`;
                  return `${lane.name} ${(note.attributes?.[lane.name] ?? 0).toFixed(2)}`;
                };
                return (
                  <div
                    class="absolute bottom-0 cursor-ns-resize hover:brightness-125 transition-[filter]"
                    classList={{
                      "ring-1 ring-(--color-accent-bright)": isSelected(idx()),
                      "opacity-30": !!note.muted,
                    }}
                    style={{
                      left: `${x()}px`,
                      width: `${VELOCITY_BAR_WIDTH}px`,
                      height: `${h()}px`,
                      "background-color": noteColor(note.pitch),
                      "box-shadow": "inset 0 1px 0 rgba(255,255,255,0.15)",
                    }}
                    title={
                      note.muted
                        ? `${midiToName(note.pitch)} · muted · ${laneTitle()}`
                        : `${midiToName(note.pitch)} · ${laneTitle()} — drag to adjust`
                    }
                    onPointerDown={(e) => onVelocityBarPointerDown(e, idx())}
                  />
                );
              }}
            </For>
            </Show>
            <Show when={activeNoteGesture()} keyed>
              {(active) => (
                <NoteGestureLane
                  note={active.note}
                  kind={active.kind}
                  pixelsPerBeat={props.pixelsPerBeat}
                  height={VELOCITY_STRIP_HEIGHT}
                  color={noteColor(active.note.pitch)}
                  onChange={(note) => {
                    commitNotes(props.clip.notes.map((current, idx) => idx === active.idx ? note : current));
                  }}
                  onClose={() => setNoteGestureLane(null)}
                />
              )}
            </Show>
          </div>
          </Show>
        </div>
      </div>
      </Show>

      <Show when={noteInspector()} keyed>
        {(inspected) => {
          const note = () => props.clip.notes[inspected.idx];
          return (
            <Show when={note()} keyed>
              {(current) => (
                <NoteExpressionInspector
                  note={current}
                  pitchName={midiToName(current.pitch)}
                  anchor={{ x: inspected.x, y: inspected.y }}
                  activeGesture={noteGestureLane()?.idx === inspected.idx ? noteGestureLane()!.kind : null}
                  onChange={updateInspectedNote}
                  onFocusGesture={(kind) => setNoteGestureLane(kind ? { idx: inspected.idx, kind } : null)}
                  onClose={() => setNoteInspector(null)}
                />
              )}
            </Show>
          );
        }}
      </Show>

      {/* Note effects sit in their own row below the grid, so they cover no
          note. A drum has no pitch or tone to bend, so a drum kit has none. */}
      <Show when={range().kind === "notes"}>
        <NoteGestureDock
          targetCount={gestureTargets().size}
          targetLabel={gestureTargetLabel()}
          isApplied={(gesture) => allHaveNoteGesture(props.clip.notes, gestureTargets(), gesture)}
          onApply={toggleGestureOnTargets}
          onOpenControls={() => {
            const scope = defaultNoteEditScope(selection());
            focusNote([...selection()][0] ?? 0, undefined, scope);
          }}
          onGestureHoverAt={hoverGestureAt}
          onGestureDropAt={dropGestureAt}
        />
      </Show>

      {/* One fixed-height row while the lane shows. Its height must not depend
          on the selection: a row that appears on select shrinks the grid
          mid-gesture and pushes the lane's floor out of view. */}
      <Show when={showVelocityLane()}>
      <footer data-note-footer class="h-8 px-5 bg-(--color-surface) border-t border-(--color-border) text-xs font-mono text-(--color-text-dim) shrink-0 flex gap-4 items-center overflow-hidden whitespace-nowrap">
      <Show when={soleSelectedNote()} fallback={
        <Show when={selection().size > 1} fallback={
          <span class="text-(--color-text-muted)">Drag a bar in the lane to set its value · Shift-drag draws a ramp</span>
        }>
          <span>{selection().size} notes selected — ←/→ nudge · ↑/↓ {scaleOn() ? "scale degree" : "semitone"} · ⇧↑/↓ ±octave · ⌥↑/↓ semitone · ⌥←/→ next note · backspace deletes</span>
        </Show>
      }>{(note) => (
        <>
          <span>
            pitch <span class="text-(--color-text)">{midiToName(note().pitch)}</span>
          </span>
          <span>
            start <span class="text-(--color-text)">beat {formatDecimal(note().start_beats)}</span>
          </span>
          <span>
            length <span class="text-(--color-text)">{formatBeats(note().length_beats)}</span>
          </span>
          <span>
            vel <span class="text-(--color-text)">{note().velocity.toFixed(2)}</span>
          </span>
          {/* Per-note pan (Tier 1.2) — the one extra attribute the runtime
              honours. Stored in note.attributes.pan; 0 / centre clears the key
              so a centred note stays attribute-free. */}
          <span class="flex items-center gap-1" title="per-note stereo pan (−1 L … +1 R) — runtime-honoured; centre clears it">
            pan
            <DecimalInput

              min="-1"
              max="1"
              step="0.05"
              value={note().attributes?.pan ?? 0}
              onChange={(e) => {
                const v = Number(e.currentTarget.value);
                if (!Number.isFinite(v)) return;
                const clamped = Math.max(-1, Math.min(1, v));
                setSoleNoteAttr("pan", Math.abs(clamped) < 1e-9 ? undefined : clamped);
              }}
              class="w-14 bg-(--color-panel) border border-(--color-border) rounded px-1 text-(--color-text) text-right tabular"
            />
          </span>
          {/* Advanced attributes — every numeric attribute except pan (which has
              its own control above). Open map: anything the author wrote (or a
              future runtime honours) round-trips. */}
          <For each={Object.entries(note().attributes ?? {}).filter(([k]) => k !== "pan").sort((a, b) => a[0].localeCompare(b[0]))}>
            {([k, v]) => (
              <span
                class="flex items-center gap-0.5 px-1 rounded bg-(--color-panel) border border-(--color-border)"
                title={`draw "${k}" in the bottom lane (select it there); × removes it from this note`}
              >
                <span class="text-(--color-text)">{k}:{v}</span>
                <button
                  class="text-(--color-text-muted) hover:text-(--color-danger) leading-none"
                  title={`remove attribute "${k}"`}
                  onClick={() => setSoleNoteAttr(k, undefined)}
                >
                  ×
                </button>
              </span>
            )}
          </For>
          <span class="text-(--color-text-muted)" title="add & edit custom attributes in the bottom expression lane's selector">
            edit values in the lane below ↓
          </span>
          <Show when={note().muted}>
            <span class="text-(--color-text-muted)">· muted</span>
          </Show>
        </>
      )}</Show>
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
  bpm: number;
  selected: boolean;
  /** True when the playhead is inside [start, start+length) and the note is
   *  not muted. Renders an extra bright ring so the user can read sounding
   *  notes on the grid at a glance (matches the keys-lane highlight). */
  playing?: boolean;
  /** Pre-formatted name for the note ("C4", "F♯3") — passed in so PianoNote
   *  doesn't need to know about midiToName. */
  pitchName: string;
  onPointerDown: (e: PointerEvent, mode: "move" | "resize") => void;
  onDoubleClick: (e: MouseEvent) => void;
  onContextMenu: (e: MouseEvent) => void;
  /** Wheel-event fan-out — PianoRoll uses Alt+wheel for per-note velocity
   *  fine-adjust. Skipped when undefined so plain-wheel scroll still works. */
  onWheel?: (e: WheelEvent) => void;
  onGestureDrop?: (gesture: NoteGesture, index: number) => void;
  gestureHovered?: boolean;
  motionTarget?: boolean;
  scopeTarget?: boolean;
  onMotionContextMenu?: (event: MouseEvent, kind: "vibrato" | "tremolo" | "bend") => void;
  onMotionDrag?: (event: PointerEvent, kind: "vibrato" | "tremolo" | "bend") => void;
  onGestureHover?: (hovered: boolean) => void;
  index?: number;
}

function PianoNote(props: PianoNoteProps): JSX.Element {
  const left = () => props.note.start_beats * props.pixelsPerBeat;
  const top = () => props.pitchToY(props.note.pitch);
  const width = () => Math.max(4, props.note.length_beats * props.pixelsPerBeat);
  /** The right-edge strip that resizes the note. It stays narrow enough on a
   *  short note to leave room to grab and move the note. */
  const resizeHandleWidth = () => Math.max(3, Math.min(8, width() * 0.35));
  // Shade the note by velocity: full track colour at 1.0, fading toward black
  // for quiet notes — dynamics are visible in the note lane, not just the strip.
  const fill = () => {
    const pct = Math.round(30 + 70 * Math.max(0, Math.min(1, props.note.velocity)));
    return `color-mix(in srgb, ${props.trackColor} ${pct}%, #000)`;
  };
  const noteMotion = createMemo(() => {
    const expressions = readNoteExpressions(props.note);
    if (!expressions.bend && !expressions.vibrato && !expressions.tremolo) return null;
    const samples = 48;
    const pitchPath = Array.from({ length: samples + 1 }).map((_, i) => {
      const t = i / samples;
      const bend = expressions.bend
        ? expressionValueAt(expressions.bend, t)
        : 0;
      const vibratoDepth = expressions.vibrato
        ? expressionValueAt(expressions.vibrato.depth, t)
        : 0;
      const cycles = expressions.vibrato?.rate.kind === "beats"
        ? Math.max(1, Math.min(16, props.note.length_beats / Math.max(1 / 64, expressions.vibrato.rate.value)))
        : Math.max(1, Math.min(16, (expressions.vibrato?.rate.value ?? 1) * props.note.length_beats / 2));
      // This is a compact gesture signature, not a semitone axis: magnify
      // cents of vibrato so subtle musical movement remains visible on a note.
      const bendOffset = Math.max(-12, Math.min(12, bend)) / 12 * 4;
      const vibratoOffset = Math.sin(t * cycles * Math.PI * 2)
        * Math.sqrt(Math.max(0, Math.min(1, vibratoDepth / 50))) * 3.5;
      const y = Math.max(1.5, Math.min(14.5, 8 - bendOffset - vibratoOffset));
      return `${i === 0 ? "M" : "L"} ${t * 100} ${y}`;
    }).join(" ");
    const tremoloBars = expressions.tremolo
      ? Array.from({ length: Math.max(8, Math.min(160, Math.floor(width() / 3))) }, (_, i) => i)
      : [];
    return { pitchPath: expressions.bend || expressions.vibrato ? pitchPath : "", tremoloBars: tremoloBars.map((_, i) => {
      const t = (i + 0.5) / tremoloBars.length;
      const motion = expressions.tremolo!;
      const cycles = motion.rate.kind === "beats"
        ? props.note.length_beats / Math.max(1 / 64, motion.rate.value)
        : props.note.length_beats * 60 / props.bpm * motion.rate.value;
      const depth = Math.max(0, Math.min(1, expressionValueAt(motion.depth, t)));
      const gain = 1 - depth * (0.5 - 0.5 * Math.sin(t * cycles * Math.PI * 2));
      return { x: t * 100, height: gain * 12, opacity: 0.15 + gain * 0.5 };
    }) };
  });

  return (
    <div
      class="group/note absolute rounded-sm flex shadow-[0_1px_2px_rgba(0,0,0,0.4)]"
      data-note-index={props.index}
      classList={{
        "ring-2 ring-(--color-accent-bright)": props.selected || !!props.motionTarget,
        "outline outline-1 outline-(--color-accent-bright)/70": !!props.scopeTarget,
        "z-20": props.selected,
        "hover:z-30": true,
        // Playing notes get an outer glow ring — `ring-offset` would clip
        // inside `overflow-hidden`, so we use a box-shadow on the wrapper
        // (set via inline style below) and a brighten filter for emphasis.
        "brightness-150": !!props.playing && !props.note.muted,
        "opacity-35": !!props.note.muted,
      }}
      style={{
        left: `${left()}px`,
        top: `${top() + 1}px`,
        width: `${width()}px`,
        height: `${props.rowHeight - 2}px`,
        "background-color": fill(),
        ...(props.note.muted
          ? { outline: "1px dashed rgba(255,255,255,0.6)", "outline-offset": "-2px" }
          : {}),
        ...(props.gestureHovered
          ? { outline: "2px solid var(--color-accent-bright)", "outline-offset": "-2px" }
          : {}),
      }}
      title={
        props.note.muted
          ? `${props.pitchName} · muted · vel ${props.note.velocity.toFixed(2)} · right-click to un-mute`
          : `${props.pitchName} · vel ${props.note.velocity.toFixed(2)} · ${formatBeats(props.note.length_beats)} · double-click to shape`
      }
      onPointerDown={(e) => props.onPointerDown(e, "move")}
      onDblClick={(e) => props.onDoubleClick(e)}
      onContextMenu={(e) => props.onContextMenu(e)}
      onWheel={(e) => props.onWheel?.(e)}
      onDragOver={(event) => {
        if (!event.dataTransfer?.types.includes(NOTE_GESTURE_MIME)) return;
        event.preventDefault();
        event.stopPropagation();
        event.dataTransfer.dropEffect = "copy";
        props.onGestureHover?.(true);
      }}
      onDragLeave={(event) => {
        const next = event.relatedTarget as Node | null;
        if (!next || !event.currentTarget.contains(next)) props.onGestureHover?.(false);
      }}
      onDrop={(event) => {
        props.onGestureHover?.(false);
        const gesture = event.dataTransfer?.getData(NOTE_GESTURE_MIME) as NoteGesture;
        if (!gesture || !props.onGestureDrop || props.index === undefined) return;
        if (!(["vibrato", "tremolo", "rise", "fall"] as const).includes(gesture)) return;
        event.preventDefault();
        event.stopPropagation();
        props.onGestureDrop(gesture, props.index);
      }}
    >
      <div class="flex-1 rounded-sm bg-gradient-to-b from-white/15 to-black/20 pointer-events-none" />
      <Show when={props.onMotionDrag && noteMotion()}>
        <div class="absolute bottom-full left-0 flex pb-0.5 pointer-events-none group-hover/note:pointer-events-auto focus-within:pointer-events-auto opacity-0 transition-opacity duration-150 motion-reduce:transition-none group-hover/note:opacity-100 focus-within:opacity-100" classList={{ "!opacity-100": props.selected, "!pointer-events-auto": props.selected }}>
          <For each={(["vibrato", "tremolo", "bend"] as const).filter((kind) => props.note.expression?.[kind])}>{(kind) =>
            <button aria-label={`Carry ${kind} from ${props.pitchName}`} title={`Drag and drop ${kind} onto a note or selection`} class="grid h-4 w-5 place-items-center rounded border border-(--color-border-strong) bg-(--color-surface) text-(--color-text) cursor-grab active:cursor-grabbing hover:text-(--color-accent-bright)"
              onContextMenu={(event) => { event.preventDefault(); event.stopPropagation(); props.onMotionContextMenu?.(event, kind); }}
              onPointerDown={(event) => props.onMotionDrag?.(event, kind)} onClick={(event) => event.stopPropagation()} onDblClick={(event) => event.stopPropagation()}>
              <UiIcon name={kind === "vibrato" ? "wave" : kind === "tremolo" ? "pulse" : "rise"} size={12} />
            </button>
          }</For>
        </div>
      </Show>
      <Show when={noteMotion()} keyed>
        {(motion) => (
          <svg
            class="absolute inset-0 h-full w-full pointer-events-none"
            viewBox="0 0 100 16"
            preserveAspectRatio="none"
            aria-hidden="true"
          >
            <For each={motion.tremoloBars}>{(bar) =>
              <path data-tremolo-pulse d={`M ${bar.x} ${8 - bar.height / 2} v ${bar.height}`} stroke="white" opacity={bar.opacity} stroke-width="1" vector-effect="non-scaling-stroke" />
            }</For>
            <Show when={motion.pitchPath}>
              <path data-pitch-motion d={motion.pitchPath} fill="none" stroke="rgba(255,255,255,0.84)" stroke-width="0.9" vector-effect="non-scaling-stroke" />
            </Show>
          </svg>
        )}
      </Show>
      <div
        data-note-resize
        class="shrink-0 cursor-ew-resize rounded-r-sm bg-white/0 group-hover/note:bg-white/25 hover:!bg-white/50"
        style={{ width: `${resizeHandleWidth()}px` }}
        title="Drag to change the length"
        onPointerDown={(e) => {
          e.stopPropagation();
          props.onPointerDown(e, "resize");
        }}
      />
    </div>
  );
}

/** An on-screen sign of a mode that changes what a click or key does. It only
 *  shows while the mode is on, so a click on it turns the mode off. */
function ModeChip(props: { label: string; description: string; onTurnOff: () => void }): JSX.Element {
  return (
    <button
      type="button"
      class="toggle flex h-6 max-w-48 shrink-0 items-center gap-1 rounded-md px-2 text-[11px] font-medium"
      aria-pressed="true"
      title={`${props.label} is on. ${props.description} Click to turn it off.`}
      onClick={() => props.onTurnOff()}
    >
      <span class="truncate">{props.label}</span>
      <span aria-hidden="true">×</span>
    </button>
  );
}
