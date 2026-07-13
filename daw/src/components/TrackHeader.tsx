import { Show, createSignal, type JSX } from "solid-js";
import type { MenuItem } from "../contextMenu";
import type { UserEffectChain } from "../effects";
import type { EffectSpec, Track } from "../types";
import InlineEdit from "./InlineEdit";
import { menuButtons, menuItem, menuSeparator, menuSwatches, openContextMenu } from "../contextMenu";
import {
  parseSampleWarp,
  parseSampleEdit,
  nudgeSampleTranspose,
  resetSampleTranspose,
  setSampleStretch,
  toggleSampleReverse,
  toggleSampleNormalize,
  nudgeSampleGain,
  resetSampleGain,
  setSampleFade,
} from "../warp";
import { showToast } from "../toasts";

/** Quick-pick emoji icons for the track-header icon menu. Curated for music
 *  production so the picker is a one-click affair for the common cases (a
 *  drum kit, a synth lead, a vocal take, …) without a prompt round-trip.
 *  A custom "Aa" entry still falls back to the prompt for off-list icons. */
const ICON_QUICK_PICKS = [
  "🎹", "🎸", "🪕", "🎻", "🎺", "🎷", "🥁", "🎵", "🎤", "🔊", "🎶", "🎛",
] as const;
import { CLIP_COLORS } from "./PianoRoll";
import { effectDef } from "../effects";
import { buildFxChipMenu } from "../fxChipMenu";
import { MeterBarV, linearToDb } from "./Meter";

interface Props {
  track: Track;
  index: number;
  isLast: boolean;
  trackColor: string;
  /** Whether this track is part of the current track selection. */
  selected: boolean;
  /** Size of the whole track selection (only meaningful when `selected`). */
  selectedCount: number;
  /** Clicking dead space on the header selects the track. `additive` is
   *  shift-click (range/extend), `toggle` is ⌘/Ctrl-click. */
  onSelect: (additive: boolean, toggle: boolean) => void;
  /** Remove the entire track selection (used when this track is part of a
   *  multi-selection). */
  onBulkRemove: () => void;
  /** Duplicate the entire track selection. */
  onBulkDuplicate: () => void;
  /** Outer height in px — set by the arrangement (a "mini-view" track is
   *  rendered shorter; the inner layout simplifies to match). */
  height: number;
  width: number;
  onRename: (next: string) => void;
  onChangeInstrument: (next: string) => void;
  onToggleMute: () => void;
  /** Toggle solo. `exclusive` = Alt-click — clear other solos, force this on. */
  onToggleSolo: (exclusive?: boolean) => void;
  /** Toggle the solo-defeat flag (track is exempt from the solo system). */
  onToggleSoloDefeat: () => void;
  /** Toggle the fx_bypass flag (whole FX chain off at emit). */
  onToggleFxBypass: () => void;
  onOpenLibrary: () => void;
  /** Open a file dialog and replace the track's instrument with a one-shot
   *  sample player (`file("path") -> adsr(...)`). */
  onLoadSample: () => void;
  /** Open a file dialog and add a TRUE audio clip (a `file("…")` linear clip)
   *  to this track at the playhead — distinct from `onLoadSample`, which makes
   *  the WAV the track's note-triggered instrument. */
  onAddAudioClip: () => void;
  /** Whether this track is armed for microphone recording (sprint 567). */
  recordArmed: boolean;
  /** Toggle the record-arm on this track. */
  onToggleRecordArm: () => void;
  onOpenEffectRack: () => void;
  onChangeVolume: (next: number) => void;
  onChangePan: (next: number) => void;
  onChangeTranspose: (semitones: number) => void;
  /** Pick a colour override (or undefined to fall back to the auto-colour). */
  onChangeColor: (color: string | undefined) => void;
  /** Toggle the mini-view (track.collapsed). */
  onToggleCollapse: () => void;
  /** Drag the bottom edge to a new px height (live during drag). */
  onResize: (newHeight: number) => void;
  /** Toggle the edit-lock (`track.locked`). */
  onToggleLock: () => void;
  /** Toggle the drum-view flag (`track.drum_view`). Cosmetic — relabels the
   *  piano-roll rows with GM kit names and auto-enables step mode when the
   *  user opens a clip on this track. */
  onToggleDrumView: () => void;
  onMoveUp: () => void;
  onMoveDown: () => void;
  onDuplicate: () => void;
  /** Insert a fresh, default track immediately above this one (same group). */
  onInsertAbove: () => void;
  /** Insert a fresh, default track immediately below this one (same group). */
  onInsertBelow: () => void;
  /** Mute every other (non-folder) track. A second call (when this is the
   *  only audible track) un-mutes everything. */
  onIsolate: () => void;
  /** Render this track in isolation to a user-chosen WAV. */
  onBounceTrack: () => void;
  onRemove: () => void;
  /** Wrap this track (or the whole selection) in a new group/folder track. */
  onGroup: () => void;
  /** Pull this track (or the whole selection) out of its group, if any. */
  onRemoveFromGroup: () => void;
  /** Visual indent depth (1 when this track is a member of a group). */
  depth: number;
  /** When true, the track won't be heard (muted / folder-muted / not-soloed) —
   *  the header content fades to match the lane. */
  dimmed?: boolean;
  /** Current playback peak (linear, 0..1+) for this track — read only while
   *  `playing`, when a thin meter shows at the header's right edge. */
  meterLevel?: () => number;
  playing?: boolean;
  /** Which automation curve (if any) is currently overlaid on this track's lane. */
  automationView?: string;
  /** Show / hide an automation overlay on this track's lane (`undefined` hides). */
  onSetAutomationView: (param: string | undefined) => void;
  /** Tempo in BPM — used to display `delay_beats` as ms in the menu. */
  bpm: number;
  /** Set the per-track timing offset (beats; -ve = earlier, +ve = later).
   *  Pass `0` to clear. Fans out to the whole selection at the App layer. */
  onChangeDelay: (delayBeats: number) => void;
  /** Set / clear the per-track swing override (0..1). `undefined` clears it so
   *  the track inherits the session-global swing (Tier 1.4). Fans out to the
   *  selection at the App layer. */
  onChangeSwing: (swing: number | undefined) => void;
  /** Session-global swing (0..1) — the inherited default shown when the track
   *  has no override of its own. */
  sessionSwing: number;
  /** Browser sidebar dropped an instrument expression on this header. */
  onDropInstrument: (expression: string) => void;
  /** Browser sidebar dropped an effect kind on this header (append to chain). */
  onDropEffect: (effectKind: string) => void;
  /** Browser sidebar dropped a whole effect chain on this header (append). */
  onDropEffectChain: (chainJson: string) => void;
  /** Save this track's current instrument expression as a User preset. */
  onSaveAsPreset: () => void;
  /** Save this track's full FX chain as a User effect-chain preset. */
  onSaveChainAsPreset: () => void;
  /** Available user FX-chain presets (the same library the browser sidebar
   *  shows). Surfaced in the fx-chip right-click so a saved chain can be
   *  appended to this track without leaving the arrangement view. */
  userEffectChains: ReadonlyArray<{ name: string; chain: EffectSpec[] }>;
  /** Append a user FX-chain preset to this track's chain. Same handler the
   *  browser sidebar's preset list calls. */
  onAppendEffectChain: (chain: EffectSpec[]) => void;
  /** Reset volume/pan/transpose/delay/effects/automation to defaults. Fans out
   *  to the selection at the App layer. */
  onResetTrack: () => void;
  /** Select every clip on this track (replaces any current clip selection).
   *  Cheap multi-select gesture for "operate on the whole track's content". */
  onSelectAllClipsOnTrack: () => void;
  /** Number of muted clips on this track (drives the "Unmute N clips" item). */
  mutedClipCount: number;
  /** Unmute every clip on this track (cheap recovery from "Isolate clip on
   *  track" without walking back the per-clip mutes by hand). */
  onUnmuteAllClipsOnTrack: () => void;
  /** Remove every clip on this track — keeps the track + instrument + FX in
   *  place. Useful for "reset the timeline without losing the channel-strip
   *  setup". Confirms via the menu's danger styling; one undo step. */
  onClearAllClipsOnTrack: () => void;
  /** Duplicate this track's channel-strip setup (instrument, FX, volume,
   *  pan, automation) without copying its clips. The new track lands with one
   *  empty starter clip. */
  onDuplicateAsTemplate: () => void;
  /** 1-based position among non-folder tracks (skipping folders / members of
   *  folders aren't given separate numbers — this matches Ableton's "Track 1"
   *  numbering). Folder tracks get `null` (rendered as ▣ instead of a number). */
  trackNumber: number | null;
  /** Set or clear the per-track free-form notes (empty string clears). */
  onChangeNotes: (notes: string | undefined) => void;
  /** Set or clear the per-track display icon (empty / undefined clears). */
  onChangeIcon: (icon: string | undefined) => void;
}

export default function TrackHeader(props: Props): JSX.Element {
  const volume = () => props.track.volume ?? 1.0;
  const pan = () => props.track.pan ?? 0.0;
  const transpose = () => props.track.transpose ?? 0;
  const fxCount = () => props.track.effects?.length ?? 0;
  // Count of effect-param automation curves across the track's whole FX chain.
  // Used to flag the `fx·N` chip with an extra `⌇M` so the user spots
  // automation-density without opening the rack (mirrors sprint 340's header
  // badge inside the rack).
  const fxAutomationCount = () =>
    (props.track.effects ?? []).reduce(
      (m, fx) =>
        m + Object.values(fx.param_automation ?? {}).filter((pts) => pts.length >= 2).length,
      0,
    );

  const collapsed = () => !!props.track.collapsed;
  /** A track is "sample-based" when its instrument expression starts with
   *  `file(` — the shape produced by 'Load sample…'. The header swaps the
   *  generic '♪' chip for a 🎵 badge and the menu offers 'Replace sample…'
   *  instead of 'Load sample…'. */
  // The warp state (path + transpose + stretch) parsed from the instrument
  // expression, or null when this isn't a sample track. Routed through the
  // shared `parseSampleWarp` so it still recognises warped instruments —
  // `pitch(stretch(file("…"), F), S)` — not just a bare leading `file(`.
  const sampleWarp = () => parseSampleWarp(props.track.instrument);
  const sampleFilename = () => {
    const w = sampleWarp();
    if (!w) return null;
    const path = w.path.replace(/\\(.)/g, "$1");
    const slash = Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\"));
    return slash >= 0 ? path.slice(slash + 1) : path;
  };
  const isSampleInstrument = () => sampleWarp() !== null;
  // Full edit chain (trim/reverse/fade/normalize/gain on top of the warp), for
  // the clip-editing menu rows and their on/off + value hints.
  const sampleEdit = () => parseSampleEdit(props.track.instrument);
  // A param is "automated" once its curve has ≥2 points — the emitter then uses
  // the curve instead of the static slider value, so the slider is shown dim.
  const volAutomated = () => (props.track.automation?.volume?.length ?? 0) >= 2;
  const panAutomated = () => (props.track.automation?.pan?.length ?? 0) >= 2;

  function onHeaderClick(e: MouseEvent) {
    // Dead-space click selects; sliders / buttons / inputs / inline-edits
    // handle (and stop) their own clicks.
    if ((e.target as HTMLElement).closest("input, button, select, [contenteditable]")) return;
    props.onSelect(e.shiftKey, e.metaKey || e.ctrlKey);
  }

  // --- bottom-edge resize (vertical) -------------------------------------
  // The drag updates a local delta signal — *not* `props.track.height` — so
  // that Solid's <For> doesn't re-mount the track row mid-drag (which would
  // drop the pointer capture). Commit happens once on pointer-up.
  const [resizeDelta, setResizeDelta] = createSignal<number | null>(null);
  let resizeStartY = 0;
  let resizeStartH = 0;
  function onResizePointerDown(e: PointerEvent) {
    if (e.button !== 0) return;
    e.preventDefault();
    e.stopPropagation();
    resizeStartY = e.clientY;
    resizeStartH = props.height;
    setResizeDelta(0);
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
  }
  function onResizePointerMove(e: PointerEvent) {
    if (resizeDelta() === null) return;
    setResizeDelta(e.clientY - resizeStartY);
  }
  function onResizePointerUp(e: PointerEvent) {
    const el = e.currentTarget as HTMLElement;
    if (el.hasPointerCapture(e.pointerId)) el.releasePointerCapture(e.pointerId);
    const d = resizeDelta();
    setResizeDelta(null);
    if (d !== null && Math.abs(d) > 0.5) props.onResize(resizeStartH + d);
  }

  /** Live height: drag overrides `props.height` until commit. */
  const liveHeight = () => {
    const d = resizeDelta();
    return d === null ? props.height : Math.max(60, Math.min(400, resizeStartH + d));
  };

  // --- drop targets for the browser sidebar ----------------------------
  const INSTR_MIME = "application/x-lovelace-instrument";
  const FX_MIME = "application/x-lovelace-effect";
  const FX_CHAIN_MIME = "application/x-lovelace-effect-chain";
  const [dragOverKind, setDragOverKind] = createSignal<"instrument" | "effect" | "chain" | null>(null);
  function dragHasOurMime(e: DragEvent): "instrument" | "effect" | "chain" | null {
    const types = e.dataTransfer?.types;
    if (!types) return null;
    const arr = Array.from(types);
    if (arr.includes(INSTR_MIME)) return "instrument";
    if (arr.includes(FX_CHAIN_MIME)) return "chain";
    if (arr.includes(FX_MIME)) return "effect";
    return null;
  }
  function onDragOver(e: DragEvent) {
    const k = dragHasOurMime(e);
    if (!k) return;
    e.preventDefault();
    if (e.dataTransfer) e.dataTransfer.dropEffect = "copy";
    if (dragOverKind() !== k) setDragOverKind(k);
  }
  function onDragLeave() {
    setDragOverKind(null);
  }
  function onDrop(e: DragEvent) {
    const k = dragHasOurMime(e);
    if (!k) return;
    e.preventDefault();
    setDragOverKind(null);
    if (k === "instrument") {
      const expr = e.dataTransfer?.getData(INSTR_MIME);
      if (expr) props.onDropInstrument(expr);
    } else if (k === "chain") {
      const json = e.dataTransfer?.getData(FX_CHAIN_MIME);
      if (json) props.onDropEffectChain(json);
    } else {
      const kind = e.dataTransfer?.getData(FX_MIME);
      if (kind) props.onDropEffect(kind);
    }
  }

  function onContextMenu(e: MouseEvent) {
    // Leave the text fields' native copy/paste menu alone.
    if ((e.target as HTMLElement).closest('input:not([type="range"]), textarea')) return;
    // Right-clicking an unselected track makes it the (sole) selection — so
    // the menu acts on a clean target, same as clip right-click.
    if (!props.selected) props.onSelect(false, false);
    const n = props.selected ? props.selectedCount : 1; // effective target count
    const multi = n > 1;
    const clipCount = props.track.clips.length;
    openContextMenu(e, [
      menuItem("Browse instruments…", () => props.onOpenLibrary()),
      !multi && menuItem(
        isSampleInstrument() ? "Replace sample…" : "Load sample…",
        () => props.onLoadSample(),
        { hint: isSampleInstrument() ? (sampleFilename() ?? "WAV") : "WAV" },
      ),
      !multi && menuItem(
        "Add audio clip…",
        () => props.onAddAudioClip(),
        { hint: "WAV → timeline" },
      ),
      !multi && menuItem(
        props.recordArmed ? "Disarm recording" : "Arm for recording",
        () => props.onToggleRecordArm(),
        { hint: props.recordArmed ? "● armed" : "mic → clip" },
      ),
      // Warp controls — only for a single sample track. `pitch` transposes the
      // clip without changing its length; `stretch` fits it to tempo without
      // changing pitch (WSOLA in the runtime). Both rewrite the instrument
      // expression via the shared warp helper, which round-trips cleanly.
      !multi && isSampleInstrument() && menuButtons(
        "Transpose",
        [
          { label: "−12", title: "octave down", onSelect: () => props.onChangeInstrument(nudgeSampleTranspose(props.track.instrument, -12)) },
          { label: "−7", title: "down a fifth", onSelect: () => props.onChangeInstrument(nudgeSampleTranspose(props.track.instrument, -7)) },
          { label: "−5", title: "down a fourth", onSelect: () => props.onChangeInstrument(nudgeSampleTranspose(props.track.instrument, -5)) },
          { label: "−2", title: "down a tone", onSelect: () => props.onChangeInstrument(nudgeSampleTranspose(props.track.instrument, -2)) },
          { label: "−1", title: "down a semitone", onSelect: () => props.onChangeInstrument(nudgeSampleTranspose(props.track.instrument, -1)) },
          { label: "0", title: "reset to recorded pitch", onSelect: () => props.onChangeInstrument(resetSampleTranspose(props.track.instrument)) },
          { label: "+1", title: "up a semitone", onSelect: () => props.onChangeInstrument(nudgeSampleTranspose(props.track.instrument, 1)) },
          { label: "+2", title: "up a tone", onSelect: () => props.onChangeInstrument(nudgeSampleTranspose(props.track.instrument, 2)) },
          { label: "+5", title: "up a fourth", onSelect: () => props.onChangeInstrument(nudgeSampleTranspose(props.track.instrument, 5)) },
          { label: "+7", title: "up a fifth", onSelect: () => props.onChangeInstrument(nudgeSampleTranspose(props.track.instrument, 7)) },
          { label: "+12", title: "octave up", onSelect: () => props.onChangeInstrument(nudgeSampleTranspose(props.track.instrument, 12)) },
        ],
        { hint: (() => { const s = sampleWarp()?.semitones ?? 0; return s === 0 ? "recorded pitch" : `${s > 0 ? "+" : ""}${s} st`; })() },
      ),
      !multi && isSampleInstrument() && menuButtons(
        "Stretch",
        [
          { label: "0.5×", title: "half length (faster), pitch held", onSelect: () => props.onChangeInstrument(setSampleStretch(props.track.instrument, 0.5)) },
          { label: "0.75×", title: "shorter, pitch held", onSelect: () => props.onChangeInstrument(setSampleStretch(props.track.instrument, 0.75)) },
          { label: "1×", title: "original length", onSelect: () => props.onChangeInstrument(setSampleStretch(props.track.instrument, 1)) },
          { label: "1.5×", title: "longer, pitch held", onSelect: () => props.onChangeInstrument(setSampleStretch(props.track.instrument, 1.5)) },
          { label: "2×", title: "double length (slower), pitch held", onSelect: () => props.onChangeInstrument(setSampleStretch(props.track.instrument, 2)) },
        ],
        { hint: (() => { const f = sampleWarp()?.factor ?? 1; return f === 1 ? "original length" : `${f}×`; })() },
      ),
      // Clip-editing toolkit (audio::edit in the runtime): level, edge fades,
      // normalize, reverse. The "raw take → usable clip" steps a producer runs
      // on a vocal bounced out of GarageBand. All rewrite the instrument
      // expression via the shared, round-tripping edit helpers.
      !multi && isSampleInstrument() && menuButtons(
        "Gain",
        [
          { label: "−6", title: "−6 dB", onSelect: () => props.onChangeInstrument(nudgeSampleGain(props.track.instrument, -6)) },
          { label: "−3", title: "−3 dB", onSelect: () => props.onChangeInstrument(nudgeSampleGain(props.track.instrument, -3)) },
          { label: "0", title: "reset to recorded level", onSelect: () => props.onChangeInstrument(resetSampleGain(props.track.instrument)) },
          { label: "+3", title: "+3 dB", onSelect: () => props.onChangeInstrument(nudgeSampleGain(props.track.instrument, 3)) },
          { label: "+6", title: "+6 dB", onSelect: () => props.onChangeInstrument(nudgeSampleGain(props.track.instrument, 6)) },
        ],
        { hint: (() => { const g = sampleEdit()?.gainDb ?? 0; return g === 0 ? "recorded level" : `${g > 0 ? "+" : ""}${g} dB`; })() },
      ),
      !multi && isSampleInstrument() && menuButtons(
        "Fade",
        [
          { label: "off", title: "no edge fades", onSelect: () => props.onChangeInstrument(setSampleFade(props.track.instrument, 0, 0)) },
          { label: "5ms", title: "5 ms in/out — declick", onSelect: () => props.onChangeInstrument(setSampleFade(props.track.instrument, 0.005, 0.005)) },
          { label: "20ms", title: "20 ms in/out", onSelect: () => props.onChangeInstrument(setSampleFade(props.track.instrument, 0.02, 0.02)) },
          { label: "50ms", title: "50 ms in/out", onSelect: () => props.onChangeInstrument(setSampleFade(props.track.instrument, 0.05, 0.05)) },
          { label: "0.1s", title: "100 ms in/out", onSelect: () => props.onChangeInstrument(setSampleFade(props.track.instrument, 0.1, 0.1)) },
        ],
        { hint: (() => { const e = sampleEdit(); const f = Math.max(e?.fadeIn ?? 0, e?.fadeOut ?? 0); return f === 0 ? "no fade" : `${Math.round(f * 1000)} ms`; })() },
      ),
      !multi && isSampleInstrument() && menuItem(
        sampleEdit()?.normalize ? "Normalize ✓" : "Normalize",
        () => props.onChangeInstrument(toggleSampleNormalize(props.track.instrument)),
        { hint: sampleEdit()?.normalize ? "peak → 0 dBFS" : "off" },
      ),
      !multi && isSampleInstrument() && menuItem(
        sampleEdit()?.reverse ? "Reverse ✓" : "Reverse",
        () => props.onChangeInstrument(toggleSampleReverse(props.track.instrument)),
        { hint: sampleEdit()?.reverse ? "backwards" : "off" },
      ),
      !multi && menuItem("Save instrument as preset…", () => props.onSaveAsPreset()),
      !multi && clipCount > 0 && menuItem(
        clipCount === 1 ? "Select 1 clip on this track" : `Select ${clipCount} clips on this track`,
        () => props.onSelectAllClipsOnTrack(),
      ),
      !multi && props.mutedClipCount > 0 && menuItem(
        props.mutedClipCount === 1
          ? "Unmute 1 muted clip"
          : `Unmute ${props.mutedClipCount} muted clips`,
        () => props.onUnmuteAllClipsOnTrack(),
      ),
      !multi && clipCount > 0 && menuItem(
        clipCount === 1 ? "Clear 1 clip" : `Clear ${clipCount} clips`,
        () => {
          if (confirm(`Remove all ${clipCount} clip${clipCount === 1 ? "" : "s"} from "${props.track.name}"? The track itself stays.`)) {
            props.onClearAllClipsOnTrack();
          }
        },
        { danger: true },
      ),
      menuItem(
        fxCount() > 0 ? `Effect rack (${fxCount()})…` : "Effect rack…",
        () => props.onOpenEffectRack(),
      ),
      fxCount() > 0 && menuItem(
        multi
          ? (props.track.fx_bypass ? `Re-enable FX (${n})` : `Bypass FX (${n})`)
          : (props.track.fx_bypass ? "Re-enable FX chain" : "Bypass FX chain"),
        () => props.onToggleFxBypass(),
      ),
      !multi && fxCount() > 0 && menuItem("Save FX chain as preset…", () => props.onSaveChainAsPreset()),
      menuSeparator,
      menuItem(
        multi ? (props.track.muted ? `Unmute ${n} tracks` : `Mute ${n} tracks`)
              : (props.track.muted ? "Unmute" : "Mute"),
        () => props.onToggleMute(),
      ),
      menuItem(
        multi ? (props.track.solo ? `Unsolo ${n} tracks` : `Solo ${n} tracks`)
              : (props.track.solo ? "Unsolo" : "Solo"),
        () => props.onToggleSolo(),
      ),
      !multi && menuItem(
        "Isolate (mute others)",
        () => props.onIsolate(),
        { hint: "second click un-mutes all" },
      ),
      menuItem(
        multi ? (collapsed() ? `Expand ${n} tracks` : `Collapse ${n} tracks`)
              : (collapsed() ? "Expand track" : "Collapse track"),
        () => props.onToggleCollapse(),
      ),
      menuItem(
        multi ? (props.track.locked ? `Unlock ${n} tracks` : `Lock ${n} tracks`)
              : (props.track.locked ? "Unlock track" : "Lock track (no move / resize)"),
        () => props.onToggleLock(),
      ),
      menuItem(
        multi
          ? (props.track.drum_view ? `Plain piano roll for ${n} tracks` : `Drum view for ${n} tracks`)
          : (props.track.drum_view ? "Use plain piano roll" : "Use drum view (GM kit labels)"),
        () => props.onToggleDrumView(),
      ),
      menuItem(
        multi ? (props.track.solo_defeat ? `Stop solo-defeating ${n} tracks` : `Solo-defeat ${n} tracks`)
              : (props.track.solo_defeat ? "Stop solo-defeating" : "Solo defeat (always audible)"),
        () => props.onToggleSoloDefeat(),
      ),
      !multi && Math.abs(props.track.pan ?? 0) > 1e-6 && menuItem(
        "Flip pan (left ↔ right)",
        () => props.onChangePan(-(props.track.pan ?? 0)),
        { hint: `${(props.track.pan ?? 0) >= 0 ? "R" : "L"}${Math.round(Math.abs(props.track.pan ?? 0) * 100)} → ${(props.track.pan ?? 0) >= 0 ? "L" : "R"}${Math.round(Math.abs(props.track.pan ?? 0) * 100)}` },
      ),
      menuSeparator,
      menuSwatches(multi ? `Colour (${n} tracks)` : "Colour", CLIP_COLORS, props.track.color, props.onChangeColor, {
        clearLabel: "Auto colour",
      }),
      menuItem("🎲 Random colour", () => props.onChangeColor(CLIP_COLORS[Math.floor(Math.random() * CLIP_COLORS.length)]!)),
      menuItem("Custom colour…", () => {
        const next = window.prompt(`Custom hex colour (e.g. #2a6fdc)`, props.track.color ?? "");
        if (next == null) return;
        const trimmed = next.trim();
        if (!trimmed) {
          props.onChangeColor(undefined);
          return;
        }
        if (!/^#[0-9a-fA-F]{3,8}$/.test(trimmed)) {
          showToast(`Not a valid hex colour: "${trimmed}". Expected #rrggbb`, "error");
          return;
        }
        props.onChangeColor(trimmed);
      }),
      ...(multi
        ? []
        : [
            menuSeparator,
            menuItem(
              props.automationView === "volume" ? "Hide volume automation" : "Show volume automation",
              () => props.onSetAutomationView(props.automationView === "volume" ? undefined : "volume"),
            ),
            menuItem(
              props.automationView === "pan" ? "Hide pan automation" : "Show pan automation",
              () => props.onSetAutomationView(props.automationView === "pan" ? undefined : "pan"),
            ),
            // Re-show / hide any effect-param automation curves already on this
            // track (creating new ones is done from the effect rack).
            ...(props.track.effects ?? []).flatMap<MenuItem>((fx, ei) =>
              Object.keys(fx.param_automation ?? {})
                .map(Number)
                .filter((pj) => (fx.param_automation?.[pj]?.length ?? 0) >= 2)
                .sort((a, b) => a - b)
                .map((pj) => {
                  const key = `fx:${ei}:${pj}`;
                  const def = effectDef(fx.kind);
                  const name = `${def?.label ?? fx.kind} · ${def?.params[pj]?.name ?? `arg ${pj + 1}`}`;
                  return menuItem(
                    props.automationView === key ? `Hide ${name} automation` : `Show ${name} automation`,
                    () => props.onSetAutomationView(props.automationView === key ? undefined : key),
                  );
                }),
            ),
          ]),
      menuSeparator,
      // Per-track timing offset (groove micro-timing). Prompt for ms; convert
      // to beats with the current BPM. The label shows the current value.
      ((): MenuItem => {
        const beats = props.track.delay_beats ?? 0;
        const ms = (beats / props.bpm) * 60_000;
        const label = Math.abs(beats) < 1e-6
          ? "Set track delay…"
          : `Set track delay… (${ms >= 0 ? "+" : ""}${ms.toFixed(0)} ms)`;
        return menuItem(multi ? `${label.replace("…", "")} (${n})…` : label, () => {
          const cur = (beats / props.bpm) * 60_000;
          const next = window.prompt(
            "Track delay (ms; negative = earlier, positive = later, 0 = none)",
            cur.toFixed(1),
          );
          if (next == null) return;
          const trimmed = next.trim();
          if (trimmed === "") {
            props.onChangeDelay(0);
            return;
          }
          const val = Number(trimmed);
          if (!Number.isFinite(val)) return;
          // Cap the entry at ±1 second — anything bigger is almost certainly a typo.
          const clamped = Math.max(-1000, Math.min(1000, val));
          props.onChangeDelay((clamped / 60_000) * props.bpm);
        });
      })(),
      ...(Math.abs(props.track.delay_beats ?? 0) > 1e-6
        ? [menuItem(multi ? `Reset delay (${n})` : "Reset delay", () => props.onChangeDelay(0))]
        : []),
      // Per-track swing (groove). Tri-state: a 0–100% override, or empty to
      // inherit the session-global swing. Entered as a percentage for ease.
      ((): MenuItem => {
        const cur = props.track.swing;
        const label = cur == null
          ? "Set track swing…"
          : `Set track swing… (${Math.round(cur * 100)}%)`;
        return menuItem(multi ? `${label.replace("…", "")} (${n})…` : label, () => {
          const next = window.prompt(
            `Track swing 0–100% (empty = inherit global ${Math.round(props.sessionSwing * 100)}%)`,
            cur == null ? "" : Math.round(cur * 100).toString(),
          );
          if (next == null) return;
          const trimmed = next.trim();
          if (trimmed === "") {
            props.onChangeSwing(undefined);
            return;
          }
          const val = Number(trimmed);
          if (!Number.isFinite(val)) return;
          props.onChangeSwing(Math.max(0, Math.min(1, val / 100)));
        });
      })(),
      ...(props.track.swing != null
        ? [menuItem(
            multi ? `Clear swing override (${n})` : "Clear swing override (inherit global)",
            () => props.onChangeSwing(undefined),
          )]
        : []),
      menuSeparator,
      menuItem(multi ? `Group ${n} tracks` : "Group track", () => props.onGroup()),
      ...(props.track.group_id != null
        ? [menuItem(multi ? `Remove ${n} tracks from group` : "Remove from group", () => props.onRemoveFromGroup())]
        : []),
      menuSeparator,
      !multi && menuItem(
        props.track.notes && props.track.notes.length > 0 ? "Notes… (edit)" : "Notes…",
        () => {
          const next = window.prompt(`Notes for "${props.track.name}"`, props.track.notes ?? "");
          if (next == null) return;
          const trimmed = next.trim();
          props.onChangeNotes(trimmed.length === 0 ? undefined : trimmed);
        },
        { hint: props.track.notes && props.track.notes.length > 0 ? `📝 ${props.track.notes.slice(0, 24)}${props.track.notes.length > 24 ? "…" : ""}` : undefined },
      ),
      // Icon picker: a quick-pick row of common production icons + a custom
      // prompt fallback. Clicking the current icon clears it (toggle).
      !multi && menuButtons(
        "Icon",
        [
          ...ICON_QUICK_PICKS.map((emoji) => ({
            label: emoji,
            title: props.track.icon === emoji ? "current — click to clear" : `set ${emoji}`,
            onSelect: () => props.onChangeIcon(props.track.icon === emoji ? undefined : emoji),
          })),
          {
            label: "Aa",
            title: "custom 1–2 character icon (emoji or letters)",
            onSelect: () => {
              const next = window.prompt(
                `Track icon for "${props.track.name}" (emoji or 1–2 chars; empty to clear)`,
                props.track.icon ?? "",
              );
              if (next == null) return;
              props.onChangeIcon(next.trim() || undefined);
            },
          },
        ],
        { hint: props.track.icon && props.track.icon.length > 0 ? props.track.icon : undefined },
      ),
      menuItem(multi ? `Reset ${n} tracks` : "Reset track", () => props.onResetTrack()),
      menuSeparator,
      menuItem("Move up", () => props.onMoveUp(), { disabled: props.index === 0 || multi }),
      menuItem("Move down", () => props.onMoveDown(), { disabled: props.isLast || multi }),
      !multi && menuItem("Insert track above", () => props.onInsertAbove()),
      !multi && menuItem("Insert track below", () => props.onInsertBelow()),
      !multi && menuItem("Bounce this track…", () => props.onBounceTrack(), { hint: "→ WAV" }),
      !multi && menuItem(
        "Copy instrument expression",
        async () => {
          try {
            await navigator.clipboard.writeText(props.track.instrument);
          } catch {
            // Fallback for non-secure contexts: hand the user a prompt.
            window.prompt(
              `Copy this Lovelace expression`,
              props.track.instrument,
            );
          }
        },
        { hint: "→ system clipboard" },
      ),
      multi
        ? menuItem(`Duplicate ${n} tracks`, () => props.onBulkDuplicate())
        : menuItem("Duplicate track", () => props.onDuplicate()),
      !multi && menuItem("Duplicate as template (no clips)", () => props.onDuplicateAsTemplate()),
      menuSeparator,
      multi
        ? menuItem(`Remove ${n} tracks`, () => props.onBulkRemove(), { danger: true, hint: "⌫" })
        : menuItem(
            "Remove track",
            () => {
              if (confirm(`Remove track "${props.track.name}"?`)) props.onRemove();
            },
            { danger: true },
          ),
    ]);
  }

  return (
    <div
      class="relative flex items-stretch gap-2 border-b border-(--color-border) shrink-0 sticky left-0 z-10 group"
      // `data-track-id` lets the App-level OS file-drop handler (sprint 334)
      // walk up from `document.elementFromPoint` and figure out which track
      // a .wav was dropped on. Sprint 337 uses this to replace a sample
      // track's source file rather than always appending a new track.
      data-track-id={props.track.id}
      classList={{
        "bg-(--color-panel-hi)": props.selected,
        "bg-(--color-surface)": !props.selected && dragOverKind() == null,
        "bg-(--color-accent)/20 outline outline-2 outline-(--color-accent) -outline-offset-2": dragOverKind() != null,
      }}
      style={{
        width: `${props.width}px`,
        height: `${liveHeight()}px`,
        "padding-left": props.depth > 0 ? `${props.depth * 14}px` : undefined,
      }}
      onContextMenu={onContextMenu}
      onClick={onHeaderClick}
      onDragOver={onDragOver}
      onDragLeave={onDragLeave}
      onDrop={onDrop}
      title={dragOverKind() === "instrument"
        ? "Drop to apply this instrument to the track"
        : dragOverKind() === "effect"
          ? "Drop to append this effect to the track"
          : dragOverKind() === "chain"
            ? "Drop to append this effect chain to the track"
            : undefined}
    >
      <span
        class="inline-block w-1.5 my-1.5 rounded-sm shrink-0 cursor-pointer hover:brightness-125 hover:w-2 transition-all"
        classList={{ "ring-1 ring-(--color-text)": props.selected }}
        style={{ "background-color": props.trackColor }}
        title="click to select this track"
      />
      <div
        class="flex-1 min-w-0 flex flex-col justify-center pr-2 py-1 gap-1 transition-opacity"
        classList={{ "opacity-40": props.dimmed }}
      >
        <div class="text-xs font-semibold leading-tight flex items-center gap-1">
          <button
            class="shrink-0 w-3.5 h-3.5 rounded text-[8px] leading-none text-(--color-text-muted) hover:text-(--color-text) hover:bg-(--color-panel-hi)"
            onClick={(e) => {
              e.stopPropagation();
              props.onToggleCollapse();
            }}
            title={collapsed() ? "expand track" : "collapse track (mini-view)"}
          >
            {collapsed() ? "▶" : "▼"}
          </button>
          <Show when={props.trackNumber != null}>
            <span
              class="shrink-0 text-[9px] font-mono text-(--color-text-muted) tabular"
              title="track index (excludes folder tracks)"
            >
              {props.trackNumber}
            </span>
          </Show>
          <Show when={props.track.icon && props.track.icon.length > 0}>
            <button
              class="shrink-0 text-[13px] leading-none hover:opacity-70"
              onClick={(e) => {
                e.stopPropagation();
                const next = window.prompt(
                  "Track icon (an emoji or 1–2 characters; empty to clear)",
                  props.track.icon ?? "",
                );
                if (next == null) return;
                props.onChangeIcon(next.trim() || undefined);
              }}
              title={`track icon — click to change\n${props.track.icon}`}
            >
              {props.track.icon}
            </button>
          </Show>
          <Show when={props.track.drum_view && !(props.track.icon && props.track.icon.length > 0)}>
            <button
              class="shrink-0 text-[12px] leading-none hover:opacity-70"
              onClick={(e) => {
                e.stopPropagation();
                props.onToggleDrumView();
              }}
              title="drum view on — click to switch back to the plain piano roll"
            >
              🥁
            </button>
          </Show>
          <span class="flex-1 min-w-0">
            <InlineEdit
              value={props.track.name}
              onCommit={props.onRename}
              placeholder="track name"
              fullWidth
            />
          </span>
          <Show when={(props.track.transpose ?? 0) !== 0}>
            <span
              class="shrink-0 text-[9px] font-mono text-(--color-text-muted) tabular"
              title={`track transpose: ${(props.track.transpose ?? 0) > 0 ? "+" : ""}${props.track.transpose} st`}
            >
              {(props.track.transpose ?? 0) > 0 ? "+" : ""}{props.track.transpose}st
            </span>
          </Show>
          <Show when={Math.abs(props.track.delay_beats ?? 0) > 1e-6}>
            <span
              class="shrink-0 text-[10px] text-(--color-text-muted)"
              title={`track delay: ${(((props.track.delay_beats ?? 0) / props.bpm) * 60_000).toFixed(0)} ms`}
            >
              ⏰
            </span>
          </Show>
          <Show when={props.track.swing != null}>
            <span
              class="shrink-0 text-[9px] font-mono text-(--color-text-muted) tabular"
              title={`per-track swing: ${Math.round((props.track.swing ?? 0) * 100)}% (overrides global ${Math.round(props.sessionSwing * 100)}%)`}
            >
              ⇄{Math.round((props.track.swing ?? 0) * 100)}
            </span>
          </Show>
          <Show when={isSampleInstrument()}>
            <span
              class="shrink-0 text-[10px] text-(--color-text-muted)"
              title={`sample: ${sampleFilename()}`}
            >
              🎵
            </span>
          </Show>
          <Show when={props.track.locked}>
            <span
              class="shrink-0 text-[10px] text-(--color-text-muted)"
              title="track is locked — clips can't be moved / resized"
            >
              🔒
            </span>
          </Show>
          <Show when={props.track.notes && props.track.notes.length > 0}>
            <span
              class="shrink-0 text-[10px] text-(--color-text-muted)"
              title={`Track notes:\n${props.track.notes}`}
            >
              📝
            </span>
          </Show>
        </div>
        <Show when={!collapsed()}>
        <div class="text-[10px] text-(--color-text-muted) leading-tight flex items-center gap-1">
          <span class="flex-1 min-w-0">
            <InlineEdit
              value={props.track.instrument}
              onCommit={props.onChangeInstrument}
              placeholder="instrument expr"
              monospace
              fullWidth
              displayLabel={isSampleInstrument() ? `🎵 ${sampleFilename()}` : undefined}
            />
          </span>
          <button
            class="shrink-0 w-4 h-4 rounded text-[10px] text-(--color-text-muted) hover:text-(--color-accent) hover:bg-(--color-panel-hi)"
            onClick={(e) => {
              e.stopPropagation();
              props.onOpenLibrary();
            }}
            title="browse instrument library"
          >
            ♪
          </button>
          <button
            class="shrink-0 h-4 px-1 rounded text-[9px] font-semibold leading-none hover:bg-(--color-panel-hi)"
            classList={{
              "text-(--color-accent)": fxCount() > 0 && !props.track.fx_bypass,
              "text-(--color-text-muted) hover:text-(--color-accent)": fxCount() === 0,
              "text-(--color-text-muted) line-through": fxCount() > 0 && !!props.track.fx_bypass,
            }}
            onClick={(e) => {
              e.stopPropagation();
              props.onOpenEffectRack();
            }}
            onContextMenu={(e) => {
              // Right-click: same four-section submenu the mixer strip + the
              // master strip use. Stops propagation so the broader track-
              // header context menu doesn't also fire.
              e.stopPropagation();
              openContextMenu(
                e,
                buildFxChipMenu({
                  effects: props.track.effects ?? [],
                  automationView: props.automationView,
                  onSetAutomationView: props.onSetAutomationView,
                  userEffectChains: props.userEffectChains as UserEffectChain[],
                  onSaveChainAsPreset: props.onSaveChainAsPreset,
                  onAppendEffectChain: props.onAppendEffectChain,
                  bypass: !!props.track.fx_bypass,
                  onToggleBypass: props.onToggleFxBypass,
                  onOpenRack: props.onOpenEffectRack,
                }),
              );
            }}
            title={
              fxCount() === 0
                ? "effect rack"
                : props.track.fx_bypass
                  ? `effect rack (${fxCount()}) — BYPASSED${fxAutomationCount() > 0 ? `, ${fxAutomationCount()} param${fxAutomationCount() === 1 ? "" : "s"} automated (right-click to jump to a curve)` : ""}`
                  : `effect rack (${fxCount()})${fxAutomationCount() > 0 ? ` — ${fxAutomationCount()} param${fxAutomationCount() === 1 ? "" : "s"} automated (right-click to jump to a curve)` : ""}`
            }
          >
            fx{fxCount() > 0 ? `·${fxCount()}` : ""}
            <Show when={fxAutomationCount() > 0}>
              <span class="ml-0.5 text-(--color-accent-bright)">⌇{fxAutomationCount()}</span>
            </Show>
          </button>
        </div>
        <div class="flex items-center gap-1.5 text-[9px] font-mono text-(--color-text-muted) tabular">
          <span class="w-3 shrink-0" classList={{ "text-(--color-accent)": volAutomated() }} title={volAutomated() ? "volume is automated (the curve overrides this slider)" : undefined}>{volAutomated() ? "Vᵃ" : "V"}</span>
          <input
            type="range"
            min="0"
            max="1.5"
            step="0.01"
            value={volume()}
            onInput={(e) =>
              props.onChangeVolume(Number(e.currentTarget.value))
            }
            onDblClick={() => props.onChangeVolume(1.0)}
            onContextMenu={(e) => {
              // Standard DAW gesture: right-click a fader to reset to unity.
              e.preventDefault();
              props.onChangeVolume(1.0);
            }}
            class="flex-1 h-1 accent-(--color-accent)"
            classList={{ "opacity-40": volAutomated() }}
            title={volAutomated()
              ? "automated — edit the curve on the lane"
              : `volume ${volume().toFixed(2)} = ${linearToDb(volume())} dB (double-click or right-click to reset)`}
          />
          <span
            class="w-9 text-right shrink-0 tabular"
            title={`linear ${volume().toFixed(2)}`}
          >
            {linearToDb(volume())}
          </span>
        </div>
        <div class="flex items-center gap-1.5 text-[9px] font-mono text-(--color-text-muted) tabular">
          <span class="w-3 shrink-0" classList={{ "text-(--color-accent)": panAutomated() }} title={panAutomated() ? "pan is automated (the curve overrides this slider)" : undefined}>{panAutomated() ? "Pᵃ" : "P"}</span>
          <input
            type="range"
            min="-1"
            max="1"
            step="0.01"
            value={pan()}
            onInput={(e) => props.onChangePan(Number(e.currentTarget.value))}
            onDblClick={() => props.onChangePan(0)}
            onContextMenu={(e) => {
              // Right-click on the pan slider centres it — matches the volume
              // slider's right-click-resets gesture so the channel-strip
              // controls feel consistent.
              e.preventDefault();
              props.onChangePan(0);
            }}
            class="flex-1 h-1 accent-(--color-accent)"
            classList={{ "opacity-40": panAutomated() }}
            title={panAutomated() ? "automated — edit the curve on the lane" : `pan ${pan().toFixed(2)} (double-click or right-click to centre)`}
          />
          <span class="w-7 text-right shrink-0">
            {pan() === 0 ? "C" : (pan() < 0 ? "L" : "R") + Math.abs(pan() * 100).toFixed(0)}
          </span>
        </div>
        <div class="flex items-center gap-1.5 text-[9px] font-mono text-(--color-text-muted) tabular">
          <span class="w-3 shrink-0">T</span>
          <button
            class="w-4 h-3 leading-none rounded bg-(--color-panel) hover:bg-(--color-panel-hi) hover:text-(--color-text)"
            onClick={(e) => {
              e.stopPropagation();
              props.onChangeTranspose(transpose() - 1);
            }}
            title="transpose down a semitone"
            aria-label="transpose down one semitone"
          >
            −
          </button>
          <span
            class="flex-1 text-center cursor-pointer hover:text-(--color-text)"
            onDblClick={() => props.onChangeTranspose(0)}
            title="semitones (double-click to reset)"
          >
            {transpose() > 0 ? `+${transpose()}` : transpose()} st
          </span>
          <button
            class="w-4 h-3 leading-none rounded bg-(--color-panel) hover:bg-(--color-panel-hi) hover:text-(--color-text)"
            onClick={(e) => {
              e.stopPropagation();
              props.onChangeTranspose(transpose() + 1);
            }}
            title="transpose up a semitone"
            aria-label="transpose up one semitone"
          >
            +
          </button>
        </div>
        </Show>
      </div>
      <div
        class="flex gap-0.5 shrink-0 px-2"
        classList={{
          "flex-col py-2": !collapsed(),
          "items-center": collapsed(),
        }}
      >
        <button
          class="text-[10px] w-5 h-5 rounded font-semibold border transition-colors"
          classList={{
            "bg-(--color-panel) hover:bg-(--color-panel-hi) text-(--color-text-dim) border-(--color-border)":
              !props.track.muted,
            "bg-red-700 hover:bg-red-600 text-red-50 border-red-500":
              !!props.track.muted,
          }}
          onClick={(e) => {
            e.stopPropagation();
            props.onToggleMute();
          }}
          title={props.track.muted ? "unmute" : "mute"}
          aria-label={props.track.muted ? `unmute track ${props.track.name}` : `mute track ${props.track.name}`}
          aria-pressed={props.track.muted}
        >
          M
        </button>
        <button
          class="text-[10px] w-5 h-5 rounded font-semibold border transition-colors"
          classList={{
            "bg-(--color-panel) hover:bg-(--color-panel-hi) text-(--color-text-dim) border-(--color-border)":
              !props.track.solo && !props.track.solo_defeat,
            "bg-(--color-accent) hover:bg-(--color-accent-bright) text-[#18130a] border-(--color-accent-bright)":
              !!props.track.solo,
            // Solo-defeat: track is exempt from the solo system. Show a hint
            // by tinting the border without engaging the active look (solo
            // is moot for this track).
            "bg-(--color-panel) text-(--color-text-muted) border-dashed border-(--color-text-muted)":
              !!props.track.solo_defeat && !props.track.solo,
          }}
          onClick={(e) => {
            e.stopPropagation();
            props.onToggleSolo(e.altKey);
          }}
          title={
            props.track.solo_defeat
              ? "solo defeat — track is exempt from the solo system (always audible)"
              : props.track.solo
                ? "unsolo (Alt-click = solo only this)"
                : "solo (Alt-click = solo only this)"
          }
          aria-label={
            props.track.solo_defeat
              ? `track ${props.track.name} solo defeat`
              : props.track.solo
                ? `unsolo track ${props.track.name}`
                : `solo track ${props.track.name}`
          }
          aria-pressed={props.track.solo}
        >
          {props.track.solo_defeat ? "S✕" : "S"}
        </button>
      </div>
      <div class="absolute top-0.5 right-0.5 flex gap-0.5 opacity-0 pointer-events-none group-hover:opacity-100 group-hover:pointer-events-auto transition-opacity bg-(--color-surface)/80 rounded">
        <button
          class="w-4 h-4 rounded text-[10px] leading-none text-(--color-text-muted) hover:bg-(--color-panel-hi) hover:text-(--color-text) disabled:opacity-25"
          disabled={props.index === 0}
          onClick={(e) => {
            e.stopPropagation();
            props.onMoveUp();
          }}
          title="move track up"
          aria-label={`move track ${props.track.name} up`}
        >
          ↑
        </button>
        <button
          class="w-4 h-4 rounded text-[10px] leading-none text-(--color-text-muted) hover:bg-(--color-panel-hi) hover:text-(--color-text) disabled:opacity-25"
          disabled={props.isLast}
          onClick={(e) => {
            e.stopPropagation();
            props.onMoveDown();
          }}
          title="move track down"
          aria-label={`move track ${props.track.name} down`}
        >
          ↓
        </button>
        <button
          class="w-4 h-4 rounded text-[10px] leading-none text-(--color-text-muted) hover:bg-(--color-panel-hi) hover:text-(--color-text)"
          onClick={(e) => {
            e.stopPropagation();
            props.onDuplicate();
          }}
          title="duplicate track"
          aria-label={`duplicate track ${props.track.name}`}
        >
          ⧉
        </button>
        <button
          class="w-4 h-4 rounded text-[10px] leading-none text-(--color-text-muted) hover:bg-red-900/50 hover:text-red-200"
          onClick={(e) => {
            e.stopPropagation();
            if (confirm(`Remove track "${props.track.name}"?`)) props.onRemove();
          }}
          title="remove track"
          aria-label={`remove track ${props.track.name}`}
        >
          ×
        </button>
      </div>
      {/* Bottom-edge resize handle (hidden when collapsed — the caret is the
       *  way to grow it back). Spans the header width; cursor flips to a
       *  vertical resize while hovering. */}
      <Show when={!collapsed()}>
        <div
          class="absolute left-0 right-0 bottom-0 h-1 cursor-row-resize hover:bg-(--color-accent)/40"
          onPointerDown={onResizePointerDown}
          onPointerMove={onResizePointerMove}
          onPointerUp={onResizePointerUp}
          onPointerCancel={onResizePointerUp}
          title="drag to resize this track"
        />
      </Show>
      {/* Playback meter — a thin sliver at the header's right edge while playing.
          A tiny dB readout sits below it (hidden on collapsed mini-view rows). */}
      <Show when={props.playing}>
        <div class="absolute right-0 top-1 bottom-5 w-1.5 pointer-events-none">
          <MeterBarV level={props.meterLevel?.() ?? 0} />
        </div>
        <Show when={!collapsed()}>
          <span
            class="absolute right-0 bottom-1 text-[8px] font-mono text-(--color-text-muted) tabular pointer-events-none whitespace-nowrap"
            style={{ "writing-mode": "horizontal-tb" }}
            title="peak dBFS"
          >
            {linearToDb(props.meterLevel?.() ?? 0)}
          </span>
        </Show>
      </Show>
    </div>
  );
}
