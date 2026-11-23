import { Index, Show, createSignal, type JSX } from "solid-js";
import type { MenuItem } from "../contextMenu";
import type { UserEffectChain } from "../effects";
import type { Bus, Duck, EffectSpec, Track } from "../types";
import InlineEdit from "./InlineEdit";
import { TRACK_MIME, groupsToMoveTo } from "../trackGroups";
import { menuButtons, menuItem, menuSeparator, menuSubmenu, menuSwatches, openContextMenu } from "../contextMenu";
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
import { INSTRUMENT_PRESETS } from "../presets";
import { enterText } from "../choiceDialog";
import { clipAddBlockedReason } from "../sessionCreate";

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
import { MeterBarV } from "./Meter";
import UiIcon from "./UiIcon";
import TrackMixPad from "./TrackMixPad";
import { curveRangeText } from "../mixControlMenu";
import BusRouteChip from "./BusRouteChip";
import TrackDuckChip from "./TrackDuckChip";
import { busesFedBy } from "../busRouting";
import { ducksOnTrack, type PadsOf } from "../trackDucks";
import { duckWhenPlaysItem } from "../trackDuckMenu";
import { formatDb, formatMs, formatPercent, formatSemitones } from "../units";
import { AUDIO_FORMATS } from "../audioFiles";

interface Props {
  track: Track;
  /** Effects in the track's sound and on the track, as the Track panel
   *  lists them. Without it, only the track's own effects count. */
  effectCount?: number;
  /** Phrase-derived sound label for lanes whose shared sounds override the legacy track fallback. */
  soundLabel?: string;
  /** Opens the phrase-sound scope UI when this lane contains shared sounds. */
  onOpenPhraseSounds?: () => void;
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
  onBeginEdit?: () => void;
  onChangeVolume: (next: number) => void;
  onChangePan: (next: number) => void;
  onChangeTranspose: (semitones: number) => void;
  /** Pick a colour override (or undefined to fall back to the auto-colour). */
  onChangeColor: (color: string | undefined) => void;
  /** Toggle the mini-view (track.collapsed). */
  onToggleCollapse: () => void;
  /** Commit a new px height when a drag of the bottom edge ends. */
  onResize: (newHeight: number) => void;
  /** The height during a drag of the bottom edge, and `null` when it ends, so
   *  the lane can resize with the header. */
  onResizePreview?: (height: number | null) => void;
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
  /** Move this track (or the selection it is part of) into a group. */
  onMoveToGroup?: (groupId: number) => void;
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
  /** The song's buses. A bus that this track feeds shows as a chip on the header. */
  buses?: readonly Bus[];
  /** The song's ducks, for the duck mark on the bus chip and the chips of
   *  the ducks that lower this track. */
  ducks?: readonly Duck[];
  /** Open a bus's effect rack. Without it the header shows no bus chip. */
  onOpenBusEffects?: (busId: number) => void;
  /** The song's tracks, for the duck menu and the duck chips. */
  tracks?: readonly Track[];
  /** The pads of each track's kit, for the duck menu and the duck chips. */
  padsOf?: PadsOf;
  /** Make this track quieter while track `triggerId` plays, or while the pad
   *  `pad` of its kit plays. Without it the menu has no duck row and the
   *  header shows no duck chip. */
  onAddDuck?: (triggerId: number, pad?: number) => void;
  /** Change the duck at `index` in the song's duck list. */
  onChangeDuck?: (index: number, patch: Partial<Pick<Duck, "amount_db" | "attack_ms" | "release_ms">>) => void;
  /** Remove the duck at `index` in the song's duck list. */
  onRemoveDuck?: (index: number) => void;
}

export default function TrackHeader(props: Props): JSX.Element {
  const volume = () => props.track.volume ?? 1.0;
  const pan = () => props.track.pan ?? 0.0;
  const transpose = () => props.track.transpose ?? 0;
  const ownFxCount = () => props.track.effects?.length ?? 0;
  const fxCount = () => props.effectCount ?? ownFxCount();
  // Count of effect-param automation curves across the track's whole FX chain.
  // Used to flag the `fx·N` chip with an automation mark so the user spots
  // automation-density without opening the rack (mirrors sprint 340's header
  // badge inside the rack).
  const fxAutomationCount = () =>
    (props.track.effects ?? []).reduce(
      (m, fx) =>
        m + Object.values(fx.param_automation ?? {}).filter((pts) => pts.length >= 2).length,
      0,
    );

  const collapsed = () => !!props.track.collapsed;
  const routedBuses = () => (props.onOpenBusEffects ? busesFedBy(props.track, props.buses ?? []) : []);
  const ducksOnThis = () => (props.onChangeDuck ? ducksOnTrack(props.track, props.ducks ?? []) : []);
  /** A track is "sample-based" when its instrument expression starts with
   *  `file(` — the shape produced by 'Load sample…'. The header swaps the
   *  generic chip for a sample mark and the menu offers 'Replace sample…'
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
  // The drag updates a local delta signal and reports the live height through
  // `onResizePreview`, not `props.track.height`, so the session changes once,
  // on pointer-up.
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
    props.onResizePreview?.(resizeStartH + e.clientY - resizeStartY);
  }
  function onResizePointerUp(e: PointerEvent) {
    const el = e.currentTarget as HTMLElement;
    if (el.hasPointerCapture(e.pointerId)) el.releasePointerCapture(e.pointerId);
    const d = resizeDelta();
    setResizeDelta(null);
    if (d !== null && Math.abs(d) > 0.5) props.onResize(resizeStartH + d);
    props.onResizePreview?.(null);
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
    const addClipBlocked = clipAddBlockedReason(props.track);
    openContextMenu(e, [
      !multi && menuItem("Rename…", async () => {
        const next = await enterText({ title: `Rename ${props.track.name}`, label: "Track name", value: props.track.name, submitLabel: "Rename", validate: (value) => value.trim() ? null : "Enter a name" });
        if (next == null || !next.trim()) return;
        props.onRename(next.trim());
      }),
      multi
        ? menuItem(`Duplicate ${n} tracks`, () => props.onBulkDuplicate())
        : menuItem("Duplicate track", () => props.onDuplicate()),
      menuItem(multi ? `Group ${n} tracks` : "Group track", () => props.onGroup()),
      props.onMoveToGroup && menuSubmenu(
        "Move to group",
        groupsToMoveTo(props.tracks ?? [], props.track).map((group) => menuItem(group.name, () => props.onMoveToGroup!(group.id))),
      ),
      ...(props.track.group_id != null
        ? [menuItem(multi ? `Remove ${n} tracks from group` : "Remove from group", () => props.onRemoveFromGroup())]
        : []),
      menuItem("Move up", () => props.onMoveUp(), { disabled: props.index === 0 || multi }),
      menuItem("Move down", () => props.onMoveDown(), { disabled: props.isLast || multi }),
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
      menuSeparator,
      menuSwatches(multi ? `Colour (${n} tracks)` : "Colour", CLIP_COLORS, props.track.color, props.onChangeColor, {
        clearLabel: "Auto colour",
      }),
      menuSubmenu("More colours", [
        menuItem("🎲 Random colour", () => props.onChangeColor(CLIP_COLORS[Math.floor(Math.random() * CLIP_COLORS.length)]!)),
        menuItem("Custom colour…", async () => {
          const next = await enterText({ title: "Custom track colour", label: "Hex colour (empty uses automatic colour)", value: props.track.color ?? "", placeholder: "#2a6fdc", submitLabel: "Set colour", validate: (value) => !value.trim() || /^#[0-9a-fA-F]{3,8}$/.test(value.trim()) ? null : "Use a hex colour such as #2a6fdc" });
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
      ]),
      menuSeparator,
      menuSubmenu("Sound", [
        menuItem("Edit sound…", () => props.onOpenLibrary()),
        !multi && menuItem(
          isSampleInstrument() ? "Replace sample…" : "Load sample…",
          () => props.onLoadSample(),
          { hint: isSampleInstrument() ? (sampleFilename() ?? AUDIO_FORMATS) : AUDIO_FORMATS },
        ),
        !multi && menuItem(
          "Add audio clip…",
          () => props.onAddAudioClip(),
          addClipBlocked ? { disabled: true, hint: addClipBlocked } : { hint: `${AUDIO_FORMATS} → timeline` },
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
          { hint: (() => { const g = sampleEdit()?.gainDb ?? 0; return g === 0 ? "recorded level" : formatDb(g); })() },
        ),
        !multi && isSampleInstrument() && menuButtons(
          "Fade",
          [
            { label: "off", title: "no edge fades", onSelect: () => props.onChangeInstrument(setSampleFade(props.track.instrument, 0, 0)) },
            { label: "5 ms", title: "5 ms in and out, removes clicks", onSelect: () => props.onChangeInstrument(setSampleFade(props.track.instrument, 0.005, 0.005)) },
            { label: "20 ms", title: "20 ms in and out", onSelect: () => props.onChangeInstrument(setSampleFade(props.track.instrument, 0.02, 0.02)) },
            { label: "50 ms", title: "50 ms in and out", onSelect: () => props.onChangeInstrument(setSampleFade(props.track.instrument, 0.05, 0.05)) },
            { label: "100 ms", title: "100 ms in and out", onSelect: () => props.onChangeInstrument(setSampleFade(props.track.instrument, 0.1, 0.1)) },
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
        !multi && menuItem("Save sound as preset…", () => props.onSaveAsPreset()),
        !multi && menuItem(
          "Copy sound as code",
          async () => {
            try {
              await navigator.clipboard.writeText(props.track.instrument);
            } catch {
              await enterText({ title: "Instrument expression", label: "Copy this Lovelace expression", value: props.track.instrument, multiline: true, readOnly: true, submitLabel: "Close" });
            }
          },
          { hint: "→ system clipboard" },
        ),
      ]),
      menuSubmenu("Effects", [
        menuItem(
          fxCount() > 0 ? `Effects (${fxCount()})…` : "Effects…",
          () => props.onOpenEffectRack(),
        ),
        ownFxCount() > 0 && menuItem(
          multi
            ? (props.track.fx_bypass ? `Play all effects again (${n})` : `Bypass all effects (${n})`)
            : (props.track.fx_bypass ? "Play all effects again" : "Bypass all effects"),
          () => props.onToggleFxBypass(),
        ),
        !multi && ownFxCount() > 0 && menuItem("Save effects as chain…", () => props.onSaveChainAsPreset()),
      ]),
      menuSubmenu("Clips", [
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
          () => props.onClearAllClipsOnTrack(),
          { danger: true },
        ),
      ]),
      !multi && menuSubmenu("Automation", [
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
      menuSubmenu("Timing and pitch", [
        menuButtons(
          multi ? `Track transpose (${n})` : "Track transpose",
          [
            { label: "−12", title: "octave down", onSelect: () => props.onChangeTranspose(transpose() - 12) },
            { label: "−1", title: "semitone down", onSelect: () => props.onChangeTranspose(transpose() - 1) },
            { label: "0", title: "reset", onSelect: () => props.onChangeTranspose(0) },
            { label: "+1", title: "semitone up", onSelect: () => props.onChangeTranspose(transpose() + 1) },
            { label: "+12", title: "octave up", onSelect: () => props.onChangeTranspose(transpose() + 12) },
          ],
          { hint: `${transpose() > 0 ? "+" : ""}${transpose()} st` },
        ),
        // Per-track timing offset (groove micro-timing). Prompt for ms; convert
        // to beats with the current BPM. The label shows the current value.
        ((): MenuItem => {
          const beats = props.track.delay_beats ?? 0;
          const ms = (beats / props.bpm) * 60_000;
          const label = Math.abs(beats) < 1e-6
            ? "Set track delay…"
            : `Set track delay… (${ms >= 0 ? "+" : ""}${ms.toFixed(0)} ms)`;
          return menuItem(multi ? `${label.replace("…", "")} (${n})…` : label, async () => {
            const cur = (beats / props.bpm) * 60_000;
            const next = await enterText({ title: "Set track delay", label: "Milliseconds (negative earlier, positive later, empty resets)", value: cur.toFixed(1), submitLabel: "Set delay", validate: (value) => !value.trim() || Number.isFinite(Number(value)) ? null : "Enter a number of milliseconds" });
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
          return menuItem(multi ? `${label.replace("…", "")} (${n})…` : label, async () => {
            const next = await enterText({ title: "Set track swing", label: `Percent 0–100 (empty inherits global ${Math.round(props.sessionSwing * 100)}%)`, value: cur == null ? "" : Math.round(cur * 100).toString(), submitLabel: "Set swing", validate: (value) => !value.trim() || (Number.isFinite(Number(value)) && Number(value) >= 0 && Number(value) <= 100) ? null : "Enter a percentage from 0 to 100" });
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
        !multi && Math.abs(props.track.pan ?? 0) > 1e-6 && menuItem(
          "Flip pan (left ↔ right)",
          () => props.onChangePan(-(props.track.pan ?? 0)),
          { hint: `${(props.track.pan ?? 0) >= 0 ? "R" : "L"}${Math.round(Math.abs(props.track.pan ?? 0) * 100)} → ${(props.track.pan ?? 0) >= 0 ? "L" : "R"}${Math.round(Math.abs(props.track.pan ?? 0) * 100)}` },
        ),
      ]),
      menuSubmenu("More track options", [
        !multi && props.onAddDuck && duckWhenPlaysItem(props.track, props.tracks ?? [], props.ducks ?? [],
          { x: e.clientX, y: e.clientY }, props.onAddDuck, props.padsOf),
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
          multi ? (props.track.solo_defeat ? `Stop solo-defeating ${n} tracks` : `Solo-defeat ${n} tracks`)
                : (props.track.solo_defeat ? "Stop solo-defeating" : "Solo defeat (always audible)"),
          () => props.onToggleSoloDefeat(),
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
        !multi && menuItem(
          props.track.notes && props.track.notes.length > 0 ? "Notes… (edit)" : "Notes…",
          async () => {
            const next = await enterText({ title: `Notes for ${props.track.name}`, label: "Track notes", value: props.track.notes ?? "", multiline: true, submitLabel: "Save notes" });
            if (next == null) return;
            const trimmed = next.trim();
            props.onChangeNotes(trimmed.length === 0 ? undefined : trimmed);
          },
          { hint: props.track.notes && props.track.notes.length > 0 ? `${props.track.notes.slice(0, 24)}${props.track.notes.length > 24 ? "…" : ""}` : undefined },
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
              label: "Other…",
              title: "Type an emoji or up to two letters",
              onSelect: async () => {
                const next = await enterText({ title: `Track icon for ${props.track.name}`, label: "Emoji or 1–2 characters (empty clears)", value: props.track.icon ?? "", submitLabel: "Set icon", validate: (value) => [...value.trim()].length <= 2 ? null : "Use one emoji or up to two characters" });
                if (next == null) return;
                props.onChangeIcon(next.trim() || undefined);
              },
            },
          ],
          { hint: props.track.icon && props.track.icon.length > 0 ? props.track.icon : undefined },
        ),
        menuItem(multi ? `Reset ${n} tracks` : "Reset track", () => props.onResetTrack()),
        !multi && menuItem("Insert track above", () => props.onInsertAbove()),
        !multi && menuItem("Insert track below", () => props.onInsertBelow()),
        !multi && menuItem("Bounce this track…", () => props.onBounceTrack(), { hint: "→ WAV" }),
        !multi && menuItem("Duplicate as template (no clips)", () => props.onDuplicateAsTemplate()),
      ]),
      menuSeparator,
      multi
        ? menuItem(`Remove ${n} tracks`, () => props.onBulkRemove(), { danger: true, hint: "⌫" })
        : menuItem(
            "Remove track",
            () => props.onRemove(),
            { danger: true },
          ),
    ]);
  }

  const instrumentName = () => props.soundLabel ?? (isSampleInstrument()
    ? sampleFilename() ?? "Sample"
    : INSTRUMENT_PRESETS.find((preset) => preset.expression === props.track.instrument)?.name
      ?? (props.track.instrument.match(/^([a-zA-Z_]+)\(/)?.[1]?.replace(/_/g, " ") ?? "Sound"));
  const quietButton = "grid h-6 w-6 shrink-0 place-items-center rounded-md text-(--color-text-muted) transition-colors hover:bg-(--color-hover) hover:text-(--color-text) focus-visible:outline focus-visible:outline-1 focus-visible:outline-(--color-accent)";
  const toggleButton = "toggle grid h-6 w-6 shrink-0 place-items-center rounded-md";
  const armButton = () => (
    <button class={toggleButton} data-tone="record"
      aria-label={`${props.recordArmed ? "Disarm" : "Arm"} track ${props.track.name} for recording`} aria-pressed={props.recordArmed}
      title={props.recordArmed ? "Disarm recording" : "Arm recording"}
      onClick={(event) => { event.stopPropagation(); props.onToggleRecordArm(); }}>
      <UiIcon name="record" size={11} />
    </button>
  );
  const muteButton = () => (
    <button class={toggleButton}
      aria-label={props.track.muted ? `unmute track ${props.track.name}` : `mute track ${props.track.name}`} aria-pressed={!!props.track.muted}
      title={props.track.muted ? "Unmute" : "Mute"}
      onClick={(event) => { event.stopPropagation(); props.onToggleMute(); }}>
      <UiIcon name={props.track.muted ? "mute" : "volume"} size={12} />
    </button>
  );
  const soloButton = () => (
    <button class={`${toggleButton} font-mono text-[10px] font-semibold`} classList={{
      "border border-dashed border-(--color-text-muted)": !!props.track.solo_defeat && !props.track.solo,
    }} aria-label={props.track.solo_defeat ? `track ${props.track.name} solo defeat` : props.track.solo ? `unsolo track ${props.track.name}` : `solo track ${props.track.name}`}
      aria-pressed={!!props.track.solo} title={props.track.solo_defeat ? "Solo defeat" : props.track.solo ? "Unsolo · Alt-click for solo only" : "Solo · Alt-click for solo only"}
      onClick={(event) => { event.stopPropagation(); props.onToggleSolo(event.altKey); }}>
      {props.track.solo_defeat ? "S×" : "S"}
    </button>
  );

  return (
    <div
      class="group relative flex shrink-0 sticky left-0 z-10 overflow-hidden border-b border-(--color-border)"
      // `data-track-id` lets the App-level OS file-drop handler (sprint 334)
      // walk up from `document.elementFromPoint` and figure out which track
      // a .wav was dropped on. Sprint 337 uses this to replace a sample
      // track's source file rather than always appending a new track.
      data-track-id={props.track.id}
      data-track-header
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
        ? "Drop to give the track this sound"
        : dragOverKind() === "effect"
          ? "Drop to append this effect to the track"
          : dragOverKind() === "chain"
            ? "Drop to append this effect chain to the track"
            : undefined}
    >
      <button
        class="w-1 shrink-0 cursor-pointer transition-[width,filter] hover:w-1.5 hover:brightness-125"
        data-track-select
        classList={{ "ring-1 ring-(--color-text)": props.selected }}
        style={{ "background-color": props.trackColor }}
        title={`Select ${props.track.name}`}
        aria-label={`Select track ${props.track.name}`}
        onClick={(event) => { event.stopPropagation(); props.onSelect(event.shiftKey, event.metaKey || event.ctrlKey); }}
      />
      <div
        class="flex min-w-0 flex-1 flex-col px-1.5 py-1 transition-opacity"
        classList={{ "opacity-40": props.dimmed }}
      >
        <div
          class="flex h-6 min-w-0 items-center gap-0.5 cursor-grab active:cursor-grabbing"
          draggable="true"
          title="Drag to move the track, or into or out of a group"
          onDragStart={(e) => {
            if ((e.target as HTMLElement).closest("input, textarea")) {
              e.preventDefault();
              return;
            }
            e.dataTransfer?.setData(TRACK_MIME, String(props.track.id));
            if (e.dataTransfer) e.dataTransfer.effectAllowed = "move";
          }}
        >
          <button
            class={`${quietButton} h-5 w-5`}
            onClick={(e) => {
              e.stopPropagation();
              props.onToggleCollapse();
            }}
            title={collapsed() ? "expand track" : "collapse track (mini-view)"}
            aria-label={collapsed() ? `Expand track ${props.track.name}` : `Collapse track ${props.track.name}`}
          >
            <UiIcon name="chevronRight" size={11} class={collapsed() ? "" : "rotate-90"} />
          </button>
          <Show when={props.trackNumber != null}>
            <span
              class="w-3 shrink-0 text-center font-mono text-[10px] tabular text-(--color-text-muted)"
              title="track index (excludes folder tracks)"
            >
              {props.trackNumber}
            </span>
          </Show>
          <Show when={props.track.icon && props.track.icon.length > 0}>
            <button
              class="grid h-5 w-5 shrink-0 place-items-center rounded text-[12px] leading-none hover:bg-(--color-hover)"
              onClick={async (e) => {
                e.stopPropagation();
                const next = await enterText({ title: `Track icon for ${props.track.name}`, label: "Emoji or 1–2 characters (empty clears)", value: props.track.icon ?? "", submitLabel: "Set icon", validate: (value) => [...value.trim()].length <= 2 ? null : "Use one emoji or up to two characters" });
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
              class="toggle grid h-5 w-5 shrink-0 place-items-center rounded text-[11px] leading-none"
              aria-label={`Drum view for ${props.track.name}`}
              aria-pressed={!!props.track.drum_view}
              onClick={(e) => {
                e.stopPropagation();
                props.onToggleDrumView();
              }}
              title="Drum view on. Click to switch back to the plain piano roll."
            >
              <UiIcon name="drums" size={13} />
            </button>
          </Show>
          <span class={`${routedBuses().length > 0 ? "min-w-[2rem]" : "min-w-0"} flex-1 text-[11px] font-semibold leading-none`}>
            <InlineEdit
              value={props.track.name}
              onCommit={props.onRename}
              placeholder="track name"
              fullWidth
            />
          </span>
          {/* The bus this track plays through. The bus name truncates before
              the track name does. */}
          <Show when={routedBuses()[0]}>
            {(bus) => (
              <BusRouteChip bus={bus()} ducks={props.ducks ?? []} tracks={props.tracks} compact class="max-w-[70%]"
                viaSend={!(bus().inputs ?? []).includes(props.track.id)}
                onOpen={() => props.onOpenBusEffects?.(bus().id)} />
            )}
          </Show>
          <Show when={routedBuses().length > 1}>
            <button
              type="button"
              class="h-5 shrink-0 rounded px-1 font-mono text-[10px] leading-none text-(--color-bus) bg-(--color-bus-tint) hover:bg-(--color-hover)"
              aria-label={`Open the effects of another bus that ${props.track.name} feeds`}
              title={`Also feeds ${routedBuses().slice(1).map((bus) => bus.name).join(", ")}`}
              onClick={(event) => {
                event.stopPropagation();
                openContextMenu(event, routedBuses().slice(1).map((bus) =>
                  menuItem(`${bus.name} effects…`, () => props.onOpenBusEffects?.(bus.id))));
              }}
            >
              +{routedBuses().length - 1}
            </button>
          </Show>
          <Show when={(props.track.transpose ?? 0) !== 0}>
            <span
              class="shrink-0 font-mono text-[10px] tabular text-(--color-text-muted)"
              title={`Track transpose ${formatSemitones(props.track.transpose ?? 0)}`}
            >
              {formatSemitones(props.track.transpose ?? 0)}
            </span>
          </Show>
          <Show when={Math.abs(props.track.delay_beats ?? 0) > 1e-6}>
            <span
              class="shrink-0 text-(--color-text-muted)"
              role="img"
              aria-label={`Track delay ${formatMs(Math.round(((props.track.delay_beats ?? 0) / props.bpm) * 60_000))}`}
              title={`Track delay ${formatMs(Math.round(((props.track.delay_beats ?? 0) / props.bpm) * 60_000))}`}
            >
              <UiIcon name="delay" size={11} />
            </span>
          </Show>
          <Show when={props.track.swing != null}>
            <span
              class="shrink-0 font-mono text-[10px] tabular text-(--color-text-muted)"
              title={`Track swing ${formatPercent(props.track.swing ?? 0)}. The song swing is ${formatPercent(props.sessionSwing)}.`}
            >
              Swing {formatPercent(props.track.swing ?? 0)}
            </span>
          </Show>
          <Show when={isSampleInstrument()}>
            <span
              class="shrink-0 text-(--color-text-muted)"
              role="img"
              aria-label={`Sample ${sampleFilename()}`}
              title={`Sample ${sampleFilename()}`}
            >
              <UiIcon name="audio" size={11} />
            </span>
          </Show>
          <Show when={props.track.locked}>
            <span
              class="shrink-0 text-(--color-text-muted)"
              role="img"
              aria-label="Track locked"
              title="Track locked. Clips can't be moved or resized."
            >
              <UiIcon name="lock" size={11} />
            </span>
          </Show>
          <Show when={props.track.notes && props.track.notes.length > 0}>
            <span
              class="shrink-0 text-(--color-text-muted)"
              role="img"
              aria-label="Track notes"
              title={`Track notes:\n${props.track.notes}`}
            >
              <UiIcon name="comment" size={11} />
            </span>
          </Show>
          <button
            class={`${quietButton} h-5 w-5`}
            onClick={onContextMenu}
            title="track actions"
            aria-label={`track actions for ${props.track.name}`}
            aria-haspopup="menu"
          >
            <UiIcon name="more" size={12} />
          </button>
          {/* A collapsed track has one row, so its mute and solo move up here. */}
          <Show when={collapsed()}>
            <Show when={props.recordArmed}>{armButton()}</Show>
            {muteButton()}
            {soloButton()}
          </Show>
        </div>
        <Show when={!collapsed()}>
        <div class="flex h-6 min-w-0 items-center gap-0.5">
          <button class="flex h-6 min-w-0 flex-1 items-center gap-1 rounded-md px-1.5 text-[10px] text-(--color-text-muted) transition-colors hover:bg-(--color-hover) hover:text-(--color-text)"
            aria-label={props.soundLabel ? `Edit sound for ${props.track.name}: ${instrumentName()}` : `Edit fallback sound for ${props.track.name}: ${instrumentName()}`}
            title={props.soundLabel ? `Edit sound · ${instrumentName()}` : `Fallback sound · ${instrumentName()}`}
            onClick={(event) => { event.stopPropagation(); props.soundLabel && props.onOpenPhraseSounds ? props.onOpenPhraseSounds() : props.onOpenLibrary(); }}>
            <UiIcon name="sound" size={12} />
            <span class="truncate">{instrumentName()}</span>
            <Show when={props.soundLabel}><span class="shrink-0 text-(--color-accent)" title="Shared by phrases"><UiIcon name="link" size={10} /></span></Show>
          </button>
          {/* The ducks that lower this track. */}
          <Index each={ducksOnThis()}>
            {(entry) => (
              <TrackDuckChip duck={entry().duck} tracks={props.tracks ?? []} padsOf={props.padsOf} compact class="max-w-[75%]"
                onChange={(patch) => props.onChangeDuck?.(entry().index, patch)}
                onRemove={() => props.onRemoveDuck?.(entry().index)} />
            )}
          </Index>
          <button
            class={`${quietButton} relative`}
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
                ? "Effects · this track in this song"
                : props.track.fx_bypass
                  ? `Effects (${fxCount()}), bypassed${fxAutomationCount() > 0 ? `. ${fxAutomationCount()} automated. Right-click to open a curve.` : ""}`
                  : `Effects (${fxCount()})${fxAutomationCount() > 0 ? `. ${fxAutomationCount()} automated. Right-click to open a curve.` : ""}`
            }
            aria-label={`Open effects for ${props.track.name}${fxCount() ? `, ${fxCount() === 1 ? "1 effect" : `${fxCount()} effects`}` : ""}`}
          >
            <UiIcon name="effects" size={13} />
            <Show when={fxCount() > 0}><span class="absolute -right-0.5 -top-0.5 min-w-3 rounded-full bg-(--color-panel) px-0.5 text-center font-mono text-[10px] leading-3 text-(--color-accent-bright)">{fxCount()}</span></Show>
            <Show when={fxAutomationCount() > 0}><span class="absolute bottom-0 right-0 h-1 w-1 rounded-full bg-(--color-accent-bright)" /></Show>
          </button>
          {armButton()}
          {muteButton()}
          {soloButton()}
        </div>
        </Show>
        <Show when={!collapsed() && liveHeight() >= 64}>
          <TrackMixPad trackName={props.track.name} volume={volume()} pan={pan()}
            volumeAutomated={volAutomated()} panAutomated={panAutomated()}
            volumeCurveText={curveRangeText("volume", props.track.automation?.volume)}
            panCurveText={curveRangeText("pan", props.track.automation?.pan)}
            onBeginEdit={props.onBeginEdit} onChangeVolume={props.onChangeVolume} onChangePan={props.onChangePan}
            automationView={props.automationView}
            onAutomate={(parameter) => props.onSetAutomationView(props.automationView === parameter ? undefined : parameter)} />
        </Show>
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
        <div class="pointer-events-none absolute bottom-0.5 right-0 top-0.5 w-1">
          <MeterBarV level={props.meterLevel?.() ?? 0} />
        </div>
      </Show>
    </div>
  );
}
