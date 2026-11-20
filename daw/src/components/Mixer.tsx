import { Index, Show, createSignal, type JSX } from "solid-js";
import type { Bus, Duck, EffectSpec, MasterMixEntry, Send, Track } from "../types";
import Meter, { MeterBarV } from "./Meter";
import LoudnessReadout from "./LoudnessReadout";
import { formatGainDb, gainToDb } from "../units";
import { menuItem, menuSeparator, menuSwatches, openContextMenu } from "../contextMenu";
import type { UserEffectChain } from "../effects";
import { buildFxChipMenu } from "../fxChipMenu";
import { CLIP_COLORS } from "./PianoRoll";
import InlineEdit from "./InlineEdit";
import UiIcon from "./UiIcon";
import { showToast } from "../toasts";
import BusRouteChip from "./BusRouteChip";
import BusStrip from "./BusStrip";
import { busLevelDb, busesFedBy } from "../busRouting";
import { ducksOnTrack } from "../trackDucks";
import { duckWhenPlaysItem } from "../trackDuckMenu";
import TrackDuckChip from "./TrackDuckChip";
import TrackSends from "./TrackSends";

const VOL_MAX = 1.5; // matches the track-header / master sliders

interface Props {
  tracks: Track[];
  /** Automation-write armed AND playing (sprint 577): faders / pan sliders show
   *  a red accent to signal that dragging them is recording automation. */
  autoWriteActive?: boolean;
  /** Per-track colour, indexed the same way the arrangement does. */
  trackColor: (index: number) => string;
  masterVolume: number;
  /** True while the transport plays. The master loudness shows only then. */
  playing?: boolean;
  /** Master output peak (linear) for the L/R channels. */
  level: { l: number; r: number };
  /** Current playback peak (linear, 0..1+) for a track, by id. 0 when stopped
   *  or before analysis runs. (Group strips show the max over their members.) */
  trackLevel: (trackId: number) => number;
  /** Whether any track is soloed (for the dimmed-when-not-soloed look). */
  anySolo: boolean;
  /** Tracks marked as selected in the arrangement — the mixer matches the
   *  same selection so it's clear which strips are about to receive a bulk
   *  action (Cmd-Shift-B, M/S keys, etc.). */
  selectedTrackIds: ReadonlySet<number>;
  /** Click a strip's name area to select that track (Shift = additive,
   *  ⌘/Ctrl = toggle). Same shape as the arrangement-header gesture. */
  onSelectTrack: (trackId: number, additive: boolean, toggle: boolean) => void;
  onChangeVolume: (trackId: number, volume: number) => void;
  onChangePan: (trackId: number, pan: number) => void;
  onToggleMute: (trackId: number) => void;
  onToggleSolo: (trackId: number, exclusive?: boolean) => void;
  onChangeMasterVolume: (volume: number) => void;
  /** Current master pan (-1..1) and its setter. Surfaced on the master
   *  strip below the volume readout (mirrors per-track strips). */
  masterPan: number;
  onChangeMasterPan: (pan: number) => void;
  /** True when a master pan curve (`master_automation.pan`) has ≥2
   *  breakpoints — drives the auto-dim cue on the master pan slider. */
  masterPanAutomated: boolean;
  /** Seed a master-pan automation curve (if absent) and open the
   *  floating master-automation panel scoped to it. Mirrors
   *  `onAutomateMasterVolume`. */
  onAutomateMasterPan: () => void;
  /** True when a master volume curve (`master_automation.volume`) has ≥2
   *  breakpoints — drives the auto-dim cue on the master fader. */
  masterVolumeAutomated: boolean;
  /** Seed a master-volume automation curve (if absent) and open the
   *  floating master-automation panel scoped to it. Same shape as the
   *  per-track "automate this param" gesture. */
  onAutomateMasterVolume: () => void;
  /** Add a fresh top-level track. Mirrors the arrangement's "+ Add track"
   *  button so the user can grow their channel-strip count without leaving
   *  the mixer view. */
  onAddTrack: () => void;
  /** Inline-rename a track from its strip. Wires to the same handler the
   *  arrangement track header uses, so a rename in either view fans out. */
  onRenameTrack: (trackId: number, name: string) => void;
  /** Mute / unmute every (non-folder) track at once. */
  onBulkMuteAll: (muted: boolean) => void;
  /** Clear the solo flag on every track. */
  onClearAllSolos: () => void;
  /** Reset every (non-folder) track's volume to unity (1.0) — the "snap to
   *  zero dB on every fader" mixer reflex. Pans are left alone. */
  onResetAllVolumes: () => void;
  /** Reset every (non-folder) track's pan back to centre (0). Volumes left
   *  alone — paired with `onResetAllVolumes` so the two pieces of channel-
   *  strip state can be cleared independently. */
  onResetAllPans: () => void;
  /** Reset every (non-folder) track's transpose to 0. Useful when a "tune
   *  it up a step" experiment fans out across the mix and needs an undo. */
  onResetAllTransposes: () => void;
  /** True when **every** non-folder track currently has fx_bypass on — the
   *  button shows the active state and toggling clears it. */
  allFxBypassed: boolean;
  /** Set fx_bypass on every (non-folder) track to `bypass`. Lets the user
   *  A/B the whole mix dry-vs-processed in one click. */
  onBulkFxBypass: (bypass: boolean) => void;
  /** Walk every (non-folder) track and override its colour with a category
   *  hue picked from the matching instrument preset (Bass = rose, Lead =
   *  yellow, Pad = purple, …). Tracks whose instrument doesn't match a
   *  preset are left alone. */
  onAutoColorByCategory: () => void;
  /** Clear every track + clip colour override, falling everything back to
   *  the positional auto-colour. Counter-balance to Auto-color when
   *  overrides accumulate. */
  onClearAllColors: () => void;
  /** Delete every clip across the session whose `notes` array is empty —
   *  one-click cleanup of scratch / placeholder clips. Returns the count
   *  of removed clips (for the toast). */
  onRemoveEmptyClips: () => number;
  /** Reset every non-folder track's row height and collapse state — the
   *  arrangement falls back to the default uniform row layout. */
  onResetTrackHeights: () => void;
  /** True when **every** non-folder track is currently collapsed — used to
   *  flip the button's label from "Collapse all" to "Expand all". */
  allCollapsed: boolean;
  /** Set `collapsed` on every (non-folder) track at once. Lets the user
   *  fold the whole arrangement into the slim mini-view for an overview,
   *  then expand back. */
  onBulkCollapse: (collapse: boolean) => void;
  /** True when **every** non-folder track is currently locked — flips the
   *  button's label to "Unlock all" so a finalized mix is one click away
   *  from being re-editable. */
  allLocked: boolean;
  /** Set `locked` on every (non-folder) track at once. Useful for
   *  protecting a finished arrangement from accidental drag/resize. */
  onBulkLock: (lock: boolean) => void;
  /** Rename every non-folder track whose name still looks generic
   *  ("track 3", "Untitled", empty) to the matching instrument preset's name.
   *  Returns the count of renames so the caller can surface a toast. */
  onAutoNameTracks: () => number;
  /** Sort tracks alphabetically by name, keeping folders before their
   *  members (so groups remain contiguous and named in alphabetical order). */
  onSortTracksAlpha: () => void;
  onOpenEffectRack: (trackId: number) => void;
  /** Open the per-track macro-knob panel (sprint 571). Optional — strips
   *  without the handler simply don't render the macro button. */
  onOpenMacros?: (trackId: number) => void;
  /** Set / clear the visible automation curve on a track. Same handler the
   *  track header uses — wired through here so the mixer's `fx N` strip
   *  badge can also offer a right-click "jump to a curve" submenu. */
  onSetTrackAutomationView: (trackId: number, key: string | undefined) => void;
  /** Save a track's FX chain as a user preset. Same handler the track
   *  header uses. Surfaced on the mixer strip's fx badge for parity. */
  onSaveTrackChainAsPreset: (trackId: number) => void;
  /** Append a saved FX-chain preset to a track. Same handler the track
   *  header uses. */
  onAppendEffectChainToTrack: (trackId: number, chain: EffectSpec[]) => void;
  /** Toggle a track's `fx_bypass`. Same handler the track header uses. */
  onToggleTrackFxBypass: (trackId: number) => void;
  /** Open the *master* effect rack (the FX chain applied post-mix). */
  onOpenMasterEffectRack: () => void;
  /** Number of active master FX, used to render the strip's FX badge. */
  masterFxCount: number;
  /** When true, the master FX chain is bypassed — the strip's FX badge
   *  shows a line-through and the context-menu toggle flips it back. */
  masterFxBypass: boolean;
  /** Set / clear the master FX bypass flag. */
  onSetMasterFxBypass: (bypass: boolean) => void;
  /** When true, the master output is muted — the strip's M button lights
   *  up and the volume readout flips to a muted state. */
  masterMuted: boolean;
  /** Toggle the master output mute. */
  onToggleMasterMute: () => void;
  /** Count of automated parameters across the master FX chain — when >0 the
   *  master strip's FX badge appends an automation icon and N so the user spots automation
   *  density without opening the master rack. */
  masterFxAutomationCount: number;
  /** Full master FX chain. Used to build the right-click submenu on the
   *  FX button: one "Show / Hide {fx} · {param} automation" entry per
   *  automated master param. */
  masterEffects: EffectSpec[];
  /** Current master-automation-view key (`fx:i:j`), if a master curve is
   *  visible in the floating panel. The submenu uses this to flip
   *  the entry between "Show…" and "Hide…". */
  masterAutomationView: string | undefined;
  /** Set / clear the master-automation-view (mirrors `master_automation_view`
   *  on the session). Pass `undefined` to close the panel. */
  onSetMasterAutomationView: (key: string | undefined) => void;
  /** User-defined effect-chain presets (the same library per-track surfaces
   *  use). Surfaced from the master FX button's context menu so a saved
   *  limiter/EQ/compressor chain can be applied to master too. */
  userEffectChains: UserEffectChain[];
  /** Save the current master FX chain as a named preset. Prompted name +
   *  persistence are handled by the App's existing user-preset machinery. */
  onSaveMasterChainAsPreset: () => void;
  /** Append a user FX-chain preset to the *master* rack — the master
   *  counterpart of the existing per-track `onAppendEffectChain`. */
  onAppendMasterEffectChain: (chain: EffectSpec[]) => void;
  /** Open the per-track instrument library (modal). */
  onOpenLibrary: (trackId: number) => void;
  /** Pick a colour override (or undefined to fall back to the auto-colour). */
  onChangeColor: (trackId: number, color: string | undefined) => void;
  /** Dissolve a group/folder track (members become top-level). */
  onUngroup: (groupId: number) => void;
  /** Move a strip one slot left (-1) or right (+1) in the mixer / arrangement
   *  order. Same handler the arrangement's "Move up / down" uses, just
   *  oriented for the mixer's horizontal layout. */
  onMoveTrack: (trackId: number, delta: -1 | 1) => void;
  /** Drag-and-drop reorder: move a track to an absolute index in the list.
   *  `toIndex` uses drop-before semantics on the pre-removal array, matching
   *  the App-side `handleMoveTrackTo`. */
  onMoveTrackTo: (trackId: number, toIndex: number) => void;
  /** The song's buses. Each gets a strip between the tracks and the master. */
  buses?: readonly Bus[];
  /** The song's ducks, shown in words on the bus strips. */
  ducks?: readonly Duck[];
  /** Per-bus levels in the master mix. */
  masterMix?: readonly MasterMixEntry[];
  /** Open a bus's effect rack. */
  onOpenBusEffects?: (busId: number) => void;
  /** Set a bus's level in the master mix, in dB. */
  onChangeBusLevel?: (busName: string, gainDb: number) => void;
  /** Make track `targetId` quieter while track `triggerId` plays. */
  onAddDuck?: (targetId: number, triggerId: number) => void;
  /** Change the duck at `index` in the song's duck list. */
  onChangeDuck?: (index: number, patch: Partial<Pick<Duck, "amount_db" | "attack_ms" | "release_ms">>) => void;
  /** Remove the duck at `index` in the song's duck list. */
  onRemoveDuck?: (index: number) => void;
  /** Replace a track's sends. Without it the strips show no sends. */
  onChangeTrackSends?: (trackId: number, sends: Send[]) => void;
  /** Add a new bus and send the track to it, in one undo step. */
  onSendToNewBus?: (trackId: number) => void;
  onClose: () => void;
}

/** Fader keyboard steps in dB. One decibel is about the smallest level change
 *  a listener notices in a mix. Shift gives a fine step for matching two levels.
 *  Page Up and Page Down move 6 dB, which halves or doubles the amplitude. */
const FADER_STEP_DB = 1;
const FADER_FINE_STEP_DB = 0.1;
const FADER_PAGE_STEP_DB = 6;
/** The quietest level the step keys reach. One more step down is silence. */
const FADER_FLOOR_DB = -60;

/** `gain` moved by `steps` steps of `stepDb`, snapped to that step's grid so
 *  repeated presses land on round values such as 0 dB. */
function stepGain(gain: number, steps: number, stepDb: number, max: number): number {
  const db = gainToDb(gain);
  if (db < FADER_FLOOR_DB) return steps > 0 ? 10 ** (FADER_FLOOR_DB / 20) : 0;
  const grid = db / stepDb;
  const index = steps > 0 ? Math.floor(grid + 1e-6) + steps : Math.ceil(grid - 1e-6) + steps;
  const next = index * stepDb;
  if (next < FADER_FLOOR_DB) return 0;
  return Math.min(max, 10 ** (next / 20));
}

/** A vertical fader: a thin track with a draggable thumb and a unity tick.
 *  Custom-drawn (rather than `<input type=range>`) so it renders identically
 *  in WebView and the dev browser, and so the unity mark is easy. */
function VFader(props: {
  value: number;
  max: number;
  unity: number;
  color: string;
  /** Accessible name, such as "Bass volume". */
  label: string;
  onChange: (v: number) => void;
}): JSX.Element {
  let ref: HTMLDivElement | undefined;
  let dragging = false;
  const frac = () => Math.max(0, Math.min(1, props.value / props.max));
  /** The new gain for a key, or null when the fader does not use that key. */
  const gainForKey = (e: KeyboardEvent): number | null => {
    if (e.metaKey || e.ctrlKey || e.altKey) return null;
    const step = e.shiftKey ? FADER_FINE_STEP_DB : FADER_STEP_DB;
    switch (e.key) {
      case "ArrowUp":
      case "ArrowRight":
        return stepGain(props.value, 1, step, props.max);
      case "ArrowDown":
      case "ArrowLeft":
        return stepGain(props.value, -1, step, props.max);
      case "PageUp":
        return stepGain(props.value, 1, FADER_PAGE_STEP_DB, props.max);
      case "PageDown":
        return stepGain(props.value, -1, FADER_PAGE_STEP_DB, props.max);
      case "Home":
        return 0;
      case "End":
        return props.max;
      default:
        return null;
    }
  };
  const setFromY = (clientY: number) => {
    if (!ref) return;
    const r = ref.getBoundingClientRect();
    const f = Math.max(0, Math.min(1, 1 - (clientY - r.top) / r.height));
    props.onChange(f * props.max);
  };
  return (
    <div
      ref={ref}
      class="relative w-1.5 h-full rounded-full bg-(--color-bg) border border-(--color-border) cursor-pointer mx-auto focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-(--color-accent)"
      role="slider"
      tabIndex={0}
      aria-label={props.label}
      aria-orientation="vertical"
      aria-valuemin={0}
      aria-valuemax={props.max}
      aria-valuenow={props.value}
      aria-valuetext={formatGainDb(props.value)}
      onKeyDown={(e) => {
        const next = gainForKey(e);
        if (next == null) return;
        e.preventDefault();
        e.stopPropagation();
        props.onChange(next);
      }}
      onPointerDown={(e) => {
        e.preventDefault();
        (e.currentTarget as HTMLElement).focus();
        dragging = true;
        (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
        setFromY(e.clientY);
      }}
      onPointerMove={(e) => {
        if (dragging) setFromY(e.clientY);
      }}
      onPointerUp={() => {
        dragging = false;
      }}
      onPointerCancel={() => {
        dragging = false;
      }}
      onDblClick={() => props.onChange(props.unity)}
      onContextMenu={(e) => {
        // Right-click a fader to snap it back to unity — matches the track-
        // header sliders and the standard DAW gesture (Ableton, Logic).
        e.preventDefault();
        props.onChange(props.unity);
      }}
      title={`${formatGainDb(props.value)} (double-click or right-click for unity)`}
    >
      <div
        class="absolute left-0 right-0 bottom-0 rounded-full pointer-events-none"
        style={{ height: `${frac() * 100}%`, "background-color": props.color }}
      />
      <div
        class="absolute left-1/2 w-3.5 h-px bg-(--color-text-muted)/60 -translate-x-1/2 pointer-events-none"
        style={{ bottom: `${(props.unity / props.max) * 100}%` }}
      />
      <div
        class="absolute left-1/2 w-5 h-3 rounded-sm bg-(--color-text) shadow-[0_1px_2px_rgba(0,0,0,0.5)] -translate-x-1/2 pointer-events-none"
        style={{ bottom: `calc(${frac() * 100}% - 6px)` }}
      />
    </div>
  );
}

function StripButton(props: {
  label: string;
  /** The track the button acts on, for the accessible name: "Mute Bass". */
  trackName: string;
  active: boolean;
  tone: "mute" | "solo";
  title: string;
  onClick: (e: MouseEvent) => void;
}): JSX.Element {
  return (
    <button
      class="toggle flex-1 h-5 rounded border border-(--color-border) text-[10px] font-bold leading-none"
      aria-label={`${props.tone === "mute" ? "Mute" : "Solo"} ${props.trackName}`}
      aria-pressed={props.active}
      onClick={(e) => props.onClick(e)}
      title={props.title}
    >
      {props.label}
    </button>
  );
}

export default function Mixer(props: Props): JSX.Element {
  // Drag-and-drop reorder state. `dragSourceId` is the track id of the strip
  // being dragged; `dropIndex` is the slot it'd drop into (using pre-removal
  // drop-before semantics — matches `handleMoveTrackTo`). Both cleared on
  // dragend / dragleave / successful drop.
  const [dragSourceId, setDragSourceId] = createSignal<number | null>(null);
  const [dropIndex, setDropIndex] = createSignal<number | null>(null);

  /** The folder track for a given member track's `group_id`, if it resolves. */
  const groupFor = (t: Track): Track | undefined =>
    t.group_id == null ? undefined : props.tracks.find((g) => g.is_group && g.id === t.group_id);

  /** Playback peak for a strip. A group has no stem of its own, so it shows the
   *  loudest of its members. */
  const meterLevel = (t: Track): number => {
    if (!t.is_group) return props.trackLevel(t.id);
    let mx = 0;
    for (const m of props.tracks) if (m.group_id === t.id) mx = Math.max(mx, props.trackLevel(m.id));
    return mx;
  };

  return (
    <div
      class="absolute inset-0 z-40 flex flex-col bg-(--color-bg)"
      role="dialog"
      aria-label="Mixer"
    >
      <header class="flex items-center gap-3 px-5 h-9 bg-(--color-surface) border-b border-(--color-border-strong) shrink-0">
        <h2 class="text-sm font-semibold">Mixer</h2>
        <span class="text-xs text-(--color-text-muted) font-mono">
          {props.tracks.length} track{props.tracks.length === 1 ? "" : "s"}
        </span>
        {/* Quick mix-state badges — muted / soloed / bypassed counts give a
            one-glance picture of the current state without scanning strips.
            Hidden when zero so the header stays clean for a fresh session. */}
        {(() => {
          const muted = props.tracks.filter((t) => !t.is_group && t.muted).length;
          const soloed = props.tracks.filter((t) => !t.is_group && t.solo).length;
          const bypassed = props.tracks.filter((t) => !t.is_group && t.fx_bypass).length;
          return (
            <>
              <Show when={muted > 0}>
                <span class="text-[11px] font-mono text-(--color-text-muted)" title={`${muted} muted track${muted === 1 ? "" : "s"}`}>
                  · {muted}M
                </span>
              </Show>
              <Show when={soloed > 0}>
                <span class="text-[11px] font-mono text-(--color-accent-bright)" title={`${soloed} soloed track${soloed === 1 ? "" : "s"}`}>
                  · {soloed}S
                </span>
              </Show>
              <Show when={bypassed > 0}>
                <span class="text-[11px] font-mono text-(--color-text-muted)" title={`${bypassed} track${bypassed === 1 ? "" : "s"} with FX bypassed`}>
                  · {bypassed} fx⊘
                </span>
              </Show>
            </>
          );
        })()}
        <button class="chip-button hover:chip-button-hover ml-auto" onClick={props.onClose}>
          Close
        </button>
      </header>

      <div class="flex-1 min-h-0 flex overflow-x-auto overflow-y-hidden">
        <div
          class="flex gap-px p-3 relative"
          onDragOver={(e) => {
            // Bubbled-up dragover from a strip that hasn't set its own
            // dropIndex yet — fall through. Required to make the drop event
            // fire at all (without preventDefault, the browser rejects the
            // drop target). The per-strip handler still narrows the index.
            if (dragSourceId() != null) e.preventDefault();
          }}
          onDragLeave={(e) => {
            // Leaving the entire strip row clears the indicator. Browser
            // fires dragleave for every internal element transition too;
            // the relatedTarget check filters those out.
            if (!e.relatedTarget || !(e.currentTarget as HTMLElement).contains(e.relatedTarget as Node)) {
              setDropIndex(null);
            }
          }}
          onDrop={(e) => {
            const srcId = dragSourceId();
            const di = dropIndex();
            setDragSourceId(null);
            setDropIndex(null);
            if (srcId == null || di == null) return;
            e.preventDefault();
            props.onMoveTrackTo(srcId, di);
          }}
        >
          {/* `Index` (keyed by position, not reference) so a strip's DOM
              survives a session update mid-drag — the custom fader's pointer
              capture would break if the element were re-created. */}
          {/* Every strip shares the rows of this grid: name, effects, macros,
              routing chips, pan, fader, level, peak, mute and solo. A strip
              with chips makes the chip row taller for all strips, so the pan
              knobs and the faders stay in line. */}
          <div
            class="grid gap-x-px"
            style={{ "grid-auto-flow": "column", "grid-auto-columns": "88px", "grid-template-rows": "repeat(5, auto) minmax(0, 1fr) repeat(3, auto)" }}
          >
          <Index each={props.tracks}>
            {(track, i) => {
              const vol = () => track().volume ?? 1.0;
              const pan = () => track().pan ?? 0;
              const fxCount = () => (track().effects ?? []).filter((e) => e.enabled !== false).length;
              const fxAutomationCount = () =>
                (track().effects ?? []).reduce(
                  (m, fx) =>
                    m + Object.values(fx.param_automation ?? {}).filter((pts) => pts.length >= 2).length,
                  0,
                );
              const panAutomated = () => (track().automation?.pan?.length ?? 0) >= 2;
              const macroCount = () => (track().macros ?? []).length;
              const isGroup = () => !!track().is_group;
              const parent = () => groupFor(track());
              // Dim when this strip won't be heard: its own mute/solo plus, for a
              // member, its folder's mute/solo. (Mirrors the emit logic.)
              const muted = () => {
                const own = props.anySolo ? !track().solo : !!track().muted;
                const g = parent();
                if (!g) return own;
                return props.anySolo ? !(track().solo || g.solo) : (!!track().muted || !!g.muted);
              };
              const stripColor = () => (isGroup() ? (track().color ?? props.trackColor(i)) : props.trackColor(i));
              const isSelected = () => props.selectedTrackIds.has(track().id);
              // 1-based index among non-folder tracks — matches the
              // arrangement header's numbering so a "track 3" reference is
              // unambiguous across views.
              const trackNumber = (): number | null => {
                if (isGroup()) return null;
                let n = 0;
                for (const t of props.tracks) {
                  if (t.is_group) continue;
                  n++;
                  if (t.id === track().id) return n;
                }
                return null;
              };
              const isBeingDragged = () => dragSourceId() === track().id;
              return (
                <div
                  class="grid gap-y-2 px-2 py-2 rounded transition-shadow relative"
                  data-mixer-strip={track().id}
                  classList={{
                    "opacity-50": muted() && !isBeingDragged(),
                    "opacity-30": isBeingDragged(),
                    "bg-(--color-panel-hi)": isGroup(),
                    "bg-(--color-surface)": !isGroup(),
                    "ring-1 ring-(--color-accent)": isSelected() && !isBeingDragged(),
                  }}
                  style={{
                    "grid-row": "1 / -1",
                    "grid-template-rows": "subgrid",
                    ...(isGroup()
                      ? { "box-shadow": `inset 0 3px 0 ${stripColor()}` }
                      : parent()
                        ? { "box-shadow": `inset 3px 0 0 ${parent()!.color ?? "var(--color-text-muted)"}` }
                        : {}),
                  }}
                  onDragOver={(e) => {
                    if (dragSourceId() == null) return;
                    e.preventDefault();
                    const rect = (e.currentTarget as HTMLElement).getBoundingClientRect();
                    // Left half → drop *before* this strip; right half → after.
                    const leftHalf = e.clientX - rect.left < rect.width / 2;
                    setDropIndex(leftHalf ? i : i + 1);
                  }}
                  onContextMenu={(e) =>
                    openContextMenu(
                      e,
                      isGroup()
                        ? [
                            menuItem(track().muted ? "Unmute group" : "Mute group", () => props.onToggleMute(track().id)),
                            menuItem(track().solo ? "Unsolo group" : "Solo group", () => props.onToggleSolo(track().id)),
                            menuSeparator,
                            menuSwatches("Colour", CLIP_COLORS, track().color, (c) => props.onChangeColor(track().id, c), { clearLabel: "Auto colour" }),
                            menuSeparator,
                            menuItem("Move left", () => props.onMoveTrack(track().id, -1), { disabled: i === 0 }),
                            menuItem("Move right", () => props.onMoveTrack(track().id, 1), { disabled: i === props.tracks.length - 1 }),
                            menuSeparator,
                            menuItem("Ungroup", () => props.onUngroup(track().id)),
                          ]
                        : [
                            menuItem("Browse instruments…", () => props.onOpenLibrary(track().id)),
                            menuItem(
                              (track().effects?.length ?? 0) > 0
                                ? `Effect rack (${track().effects!.length})…`
                                : "Effect rack…",
                              () => props.onOpenEffectRack(track().id),
                            ),
                            menuSeparator,
                            menuItem(track().muted ? "Unmute" : "Mute", () => props.onToggleMute(track().id)),
                            menuItem(track().solo ? "Unsolo" : "Solo", () => props.onToggleSolo(track().id)),
                            props.onAddDuck && duckWhenPlaysItem(track(), props.tracks, props.ducks ?? [],
                              { x: e.clientX, y: e.clientY }, (triggerId) => props.onAddDuck!(track().id, triggerId)),
                            menuSeparator,
                            menuSwatches("Colour", CLIP_COLORS, track().color, (c) => props.onChangeColor(track().id, c), { clearLabel: "Auto colour" }),
                            menuSeparator,
                            menuItem("Move left", () => props.onMoveTrack(track().id, -1), { disabled: i === 0 }),
                            menuItem("Move right", () => props.onMoveTrack(track().id, 1), { disabled: i === props.tracks.length - 1 }),
                          ],
                    )
                  }
                >
                  <div
                    class="flex items-center gap-1 cursor-pointer"
                    // The name row doubles as the drag handle for reorder.
                    // `draggable` on the wrapper would let the fader / mute
                    // / solo buttons start drags, which feels wrong. Limiting
                    // to the name row matches the Ableton / Bitwig convention.
                    draggable
                    onDragStart={(e) => {
                      // Don't start a drag from the inline rename field.
                      if ((e.target as HTMLElement).closest("input")) {
                        e.preventDefault();
                        return;
                      }
                      e.dataTransfer?.setData("text/plain", String(track().id));
                      if (e.dataTransfer) e.dataTransfer.effectAllowed = "move";
                      setDragSourceId(track().id);
                    }}
                    onDragEnd={() => {
                      setDragSourceId(null);
                      setDropIndex(null);
                    }}
                    onClick={(e) => {
                      // Don't hijack double-click-to-rename: only handle a
                      // bare click. InlineEdit owns clicks on the name span
                      // itself, but we still get the gap / swatch clicks.
                      if ((e.target as HTMLElement).closest("input")) return;
                      props.onSelectTrack(track().id, e.shiftKey, e.ctrlKey || e.metaKey);
                    }}
                    title="click to select · drag to reorder (Shift = additive, ⌘/Ctrl = toggle)"
                  >
                    <Show
                      when={isGroup()}
                      fallback={<span class="inline-block w-2 h-2 rounded-full shrink-0" style={{ "background-color": stripColor() }} />}
                    >
                      <span class="shrink-0" role="img" aria-label="Track group" style={{ color: stripColor() }} title="Track group"><UiIcon name="folder" size={11} /></span>
                    </Show>
                    <Show when={trackNumber() != null}>
                      <span
                        class="shrink-0 text-[10px] font-mono text-(--color-text-muted) tabular"
                        title="track index (excludes folder tracks)"
                      >
                        {trackNumber()}
                      </span>
                    </Show>
                    <Show when={track().icon && track().icon!.length > 0}>
                      <span class="text-[11px] shrink-0 leading-none" title={`icon: ${track().icon}`}>
                        {track().icon}
                      </span>
                    </Show>
                    <InlineEdit
                      value={track().name}
                      onCommit={(next) => props.onRenameTrack(track().id, next)}
                      class={`text-[10px] font-medium ${isGroup() ? "font-semibold" : ""}`}
                      fullWidth
                    />
                  </div>

                  {/* One element per row, also when a row is empty, so every
                      strip fills the same rows. */}
                  <Show
                    when={!isGroup()}
                    fallback={<div class="text-[10px] uppercase tracking-wider text-(--color-text-muted) text-center">group</div>}
                  >
                    <button
                      class="text-[10px] font-mono text-center rounded px-1 py-0.5 transition-colors"
                      classList={{
                        "bg-(--color-panel) text-(--color-text-muted) hover:bg-(--color-panel-hi) hover:text-(--color-text)": fxCount() === 0,
                        "bg-(--color-accent)/20 text-(--color-accent-bright) hover:bg-(--color-accent)/30": fxCount() > 0 && !track().fx_bypass,
                        "bg-(--color-panel) text-(--color-text-muted) line-through hover:bg-(--color-panel-hi)": fxCount() > 0 && !!track().fx_bypass,
                      }}
                      onClick={() => props.onOpenEffectRack(track().id)}
                      onContextMenu={(e) => {
                        // Right-click: shared four-section submenu. Stops
                        // propagation so the strip's own track-level
                        // context menu doesn't also fire.
                        e.stopPropagation();
                        const tid = track().id;
                        openContextMenu(
                          e,
                          buildFxChipMenu({
                            effects: track().effects ?? [],
                            automationView: track().automation_view,
                            onSetAutomationView: (key) =>
                              props.onSetTrackAutomationView(tid, key),
                            userEffectChains: props.userEffectChains,
                            onSaveChainAsPreset: () => props.onSaveTrackChainAsPreset(tid),
                            onAppendEffectChain: (chain) =>
                              props.onAppendEffectChainToTrack(tid, chain),
                            bypass: !!track().fx_bypass,
                            onToggleBypass: () => props.onToggleTrackFxBypass(tid),
                            onOpenRack: () => props.onOpenEffectRack(tid),
                          }),
                        );
                      }}
                      title={
                        track().fx_bypass
                          ? `fx chain bypassed (${fxCount()} effects)${fxAutomationCount() > 0 ? `, ${fxAutomationCount()} param${fxAutomationCount() === 1 ? "" : "s"} automated (right-click to jump to a curve)` : ""}`
                          : fxAutomationCount() > 0
                            ? `effect rack (${fxCount()}) — ${fxAutomationCount()} param${fxAutomationCount() === 1 ? "" : "s"} automated (right-click to jump to a curve)`
                            : "open the effect rack"
                      }
                    >
                      fx {fxCount()}
                      <Show when={fxAutomationCount() > 0}>
                        <span class="ml-0.5 inline-flex items-center gap-px text-(--color-accent-bright)" title="Automated settings"><UiIcon name="automation" size={10} />{fxAutomationCount()}</span>
                      </Show>
                    </button>

                  </Show>
                  <div class="flex flex-col">
                    <Show when={!isGroup()}>
                    {/* Macro knobs (sprint 571) — one knob sweeps a set of
                        effect / synth params. Opens the per-track macro panel. */}
                    <Show when={props.onOpenMacros}>
                      <button
                        class="mt-0.5 text-[10px] font-mono text-center rounded px-1 py-0.5 transition-colors"
                        classList={{
                          "bg-(--color-panel) text-(--color-text-muted) hover:bg-(--color-panel-hi) hover:text-(--color-text)": macroCount() === 0,
                          "bg-(--color-accent)/20 text-(--color-accent-bright) hover:bg-(--color-accent)/30": macroCount() > 0,
                        }}
                        onClick={() => props.onOpenMacros!(track().id)}
                        title={macroCount() > 0 ? `${macroCount()} macro${macroCount() === 1 ? "" : "s"} — sweep several params from one knob` : "add macro knobs — sweep several params from one knob"}
                      >
                        macro {macroCount() > 0 ? macroCount() : ""}
                      </button>
                    </Show>

                    </Show>
                  </div>
                  <div class="flex flex-col gap-1 min-w-0">
                    <Show when={!isGroup()}>
                    {/* The buses this track plays through. A bus it only sends to
                        shows with its send below, when the strip shows sends. */}
                    <Show when={props.onOpenBusEffects}>
                      <Index each={busesFedBy(track(), props.buses ?? []).filter((bus) =>
                        !(props.onChangeTrackSends && props.onSendToNewBus) || (bus.inputs ?? []).includes(track().id))}>
                        {(bus) => (
                          <BusRouteChip bus={bus()} ducks={props.ducks ?? []} tracks={props.tracks} wrap class="w-full"
                            onOpen={() => props.onOpenBusEffects!(bus().id)} />
                        )}
                      </Index>
                    </Show>

                    {/* The ducks that lower this track, in words. */}
                    <Show when={props.onChangeDuck}>
                      <Index each={ducksOnTrack(track(), props.ducks ?? [])}>
                        {(entry) => (
                          <TrackDuckChip duck={entry().duck} tracks={props.tracks} wrap class="w-full"
                            onChange={(patch) => props.onChangeDuck!(entry().index, patch)}
                            onRemove={() => props.onRemoveDuck?.(entry().index)} />
                        )}
                      </Index>
                    </Show>

                    <Show when={props.onChangeTrackSends && props.onSendToNewBus}>
                      <TrackSends track={track()} buses={props.buses ?? []}
                        onChangeSends={(sends) => props.onChangeTrackSends!(track().id, sends)}
                        onSendToNewBus={() => props.onSendToNewBus!(track().id)}
                        onOpenBus={props.onOpenBusEffects} />
                    </Show>

                    </Show>
                  </div>
                  <div>
                    <Show when={!isGroup()}>
                    {/* pan — dims when an automation curve overrides the
                        slider (mirrors the volume fader's auto-dim) */}
                    <div class="flex flex-col items-center gap-0.5">
                      <input
                        type="range"
                        min="-1"
                        max="1"
                        step="0.01"
                        value={pan()}
                        aria-label={`${track().name} pan`}
                        onInput={(e) => props.onChangePan(track().id, Number(e.currentTarget.value))}
                        onDblClick={() => props.onChangePan(track().id, 0)}
                        onContextMenu={(e) => {
                          e.preventDefault();
                          props.onChangePan(track().id, 0);
                        }}
                        class="w-full h-1"
                        classList={{
                          "opacity-40": panAutomated(),
                          "accent-(--color-record)": props.autoWriteActive,
                          "accent-(--color-accent)": !props.autoWriteActive,
                        }}
                        title={
                          panAutomated()
                            ? "automated — edit the curve on the lane"
                            : `pan ${pan().toFixed(2)} (double-click or right-click to centre)`
                        }
                      />
                      <span
                        class="text-[10px] font-mono text-(--color-text-muted) tabular"
                        classList={{ "text-(--color-accent-bright)": panAutomated() }}
                      >
                        {panAutomated()
                          ? "auto"
                          : pan() === 0
                            ? "C"
                            : (pan() < 0 ? "L" : "R") + Math.abs(pan() * 100).toFixed(0)}
                      </span>
                    </div>
                    </Show>
                  </div>

                  {/* volume fader + playback meter (the fader dims when an
                      automation curve overrides it; the meter stays lit) */}
                  <div class="min-h-0 py-1 flex items-stretch justify-center gap-2">
                    <div class="h-full flex" classList={{ "opacity-40": (track().automation?.volume?.length ?? 0) >= 2 }}>
                      <VFader
                        value={vol()}
                        max={VOL_MAX}
                        unity={1.0}
                        color={props.autoWriteActive ? "var(--color-record)" : stripColor()}
                        label={`${track().name} volume`}
                        onChange={(v) => props.onChangeVolume(track().id, v)}
                      />
                    </div>
                    <MeterBarV level={meterLevel(track())} />
                  </div>
                  <span
                    class="text-[10px] font-mono text-center text-(--color-text-dim) tabular leading-tight"
                    title="Fader volume"
                  >
                    {(track().automation?.volume?.length ?? 0) >= 2 ? "auto" : formatGainDb(vol())}
                  </span>
                  <span
                    class="text-[10px] font-mono text-center text-(--color-text-muted) tabular leading-tight"
                    title="Peak level"
                  >
                    {formatGainDb(meterLevel(track()))}
                  </span>

                  <div class="flex gap-1">
                    <StripButton
                      label="M"
                      trackName={track().name}
                      active={!!track().muted}
                      tone="mute"
                      title={track().muted ? "unmute" : "mute"}
                      onClick={() => props.onToggleMute(track().id)}
                    />
                    <StripButton
                      label={track().solo_defeat ? "S✕" : "S"}
                      trackName={track().name}
                      active={!!track().solo}
                      tone="solo"
                      title={
                        track().solo_defeat
                          ? "solo defeat — track is exempt from the solo system (always audible)"
                          : track().solo
                            ? "unsolo (Alt-click = solo only this)"
                            : "solo (Alt-click = solo only this)"
                      }
                      onClick={(e) => props.onToggleSolo(track().id, e.altKey)}
                    />
                  </div>
                </div>
              );
            }}
          </Index>
          </div>

          {/* Drop indicator — an accent vertical bar between strips at
              dropIndex. Strip width = 88px + gap-px (1px). Container has
              p-3 (12px) padding, so the first strip's left edge is at 12px.
              Indicator slot N sits at 12 + N*89 - 0.5 (centred on the gap). */}
          <Show when={dragSourceId() != null && dropIndex() != null}>
            <div
              class="absolute top-1 bottom-1 w-0.5 bg-(--color-accent-bright) rounded-full pointer-events-none"
              style={{ left: `${12 + dropIndex()! * 89 - 1}px` }}
            />
          </Show>

          {/* + add-track column: a thin "+" button between the last strip and
              the master strip, so growing the session doesn't need a trip
              back to the arrangement. */}
          <button
            class="w-9 shrink-0 self-stretch ml-1 rounded border border-dashed border-(--color-border) bg-(--color-panel)/40 text-(--color-text-muted) hover:bg-(--color-panel-hi) hover:text-(--color-text) text-lg font-light"
            onClick={() => props.onAddTrack()}
            title="add a new track"
          >
            +
          </button>

          {/* Bus strips sit after the tracks they sum and before the master. */}
          <Show when={(props.buses?.length ?? 0) > 0 && props.onOpenBusEffects}>
            <div class="flex gap-px ml-2 pl-2 border-l border-(--color-border)" role="group" aria-label="Buses">
              <Index each={props.buses}>
                {(bus) => (
                  <BusStrip
                    bus={bus()}
                    tracks={props.tracks}
                    ducks={props.ducks ?? []}
                    levelDb={busLevelDb(bus(), props.masterMix)}
                    onOpenEffects={() => props.onOpenBusEffects!(bus().id)}
                    onChangeLevel={props.onChangeBusLevel ? (gainDb) => props.onChangeBusLevel!(bus().name, gainDb) : undefined}
                  />
                )}
              </Index>
            </div>
          </Show>

          {/* master strip */}
          <div class="w-[96px] shrink-0 flex flex-col items-stretch gap-2 px-2 py-2 bg-(--color-panel) rounded ml-2 border border-(--color-border)">
            <div class="flex items-center justify-between gap-1">
              <span class="text-[10px] font-semibold uppercase tracking-wider text-(--color-text)">
                Master
              </span>
              {/* Master mute — one-click silence the output without losing
                  the fader position. Mirrors a track strip's M button at
                  the bus stage; the volume readout below switches to
                  "muted" when active so the silence cause is obvious. */}
              <button
                class="toggle text-[10px] font-mono leading-none rounded px-1 h-4 border border-(--color-border)"
                aria-label="Mute master"
                aria-pressed={props.masterMuted}
                onClick={() => props.onToggleMasterMute()}
                title={props.masterMuted ? "un-mute master output" : "mute master output"}
              >
                M
              </button>
            </div>
            <div class="flex justify-center">
              <Meter l={props.level.l} r={props.level.r} showPeak={false} />
            </div>
            <LoudnessReadout playing={props.playing ?? false} />
            <div class="flex-1 min-h-0 py-1 relative" classList={{ "opacity-40": props.masterMuted || props.masterVolumeAutomated }}>
              <VFader
                value={props.masterVolume}
                max={VOL_MAX}
                unity={1.0}
                color={props.autoWriteActive ? "var(--color-record)" : "var(--color-accent)"}
                label="Master volume"
                onChange={props.onChangeMasterVolume}
              />
            </div>
            <div class="flex items-center justify-center gap-1">
              <span
                class="text-[10px] font-mono tabular"
                classList={{
                  "text-(--color-danger)": props.masterMuted,
                  "text-(--color-accent-bright)": !props.masterMuted && props.masterVolumeAutomated,
                  "text-(--color-text-dim)": !props.masterMuted && !props.masterVolumeAutomated,
                }}
                title={
                  props.masterMuted
                    ? "master output muted"
                    : props.masterVolumeAutomated
                      ? "master volume automated — see the master automation panel"
                      : "Master volume"
                }
              >
                {props.masterMuted ? "MUTED" : props.masterVolumeAutomated ? "auto" : formatGainDb(props.masterVolume)}
              </span>
              {/* Opens the master-volume automation curve in the
                  floating master-automation panel (or seeds a flat curve
                  if none exists). Same gesture per-track sliders use. */}
              <button
                class="grid h-5 w-5 shrink-0 place-items-center rounded transition-colors"
                classList={{
                  "bg-(--color-accent) text-(--color-on-accent)": props.masterVolumeAutomated,
                  "bg-(--color-panel-hi) text-(--color-text-muted) hover:bg-(--color-panel-hi) hover:text-(--color-text)": !props.masterVolumeAutomated,
                }}
                onClick={() => props.onAutomateMasterVolume()}
                aria-label={props.masterVolumeAutomated ? "Show master volume curve" : "Automate master volume"}
                title={props.masterVolumeAutomated ? "Show the master volume curve" : "Automate the master volume"}
              >
                <UiIcon name="automation" size={12} />
              </button>
            </div>
            <span
              class="text-[10px] font-mono text-center text-(--color-text-muted) tabular leading-tight"
              title="Master peak level"
            >
              {formatGainDb(Math.max(props.level.l, props.level.r))}
            </span>
            {/* Master stereo balance — folds into every track's pan
                transform at emit. -1 fully left, 0 centre, +1 fully right.
                Dims when an automation curve overrides the static value. */}
            <div class="flex flex-col items-center gap-0.5">
              <input
                type="range"
                min="-1"
                max="1"
                step="0.01"
                value={props.masterPan}
                aria-label="Master pan"
                onInput={(e) => props.onChangeMasterPan(Number(e.currentTarget.value))}
                onDblClick={() => props.onChangeMasterPan(0)}
                onContextMenu={(e) => {
                  e.preventDefault();
                  props.onChangeMasterPan(0);
                }}
                class="w-full h-1"
                classList={{
                  "opacity-40": props.masterPanAutomated,
                  "accent-(--color-record)": props.autoWriteActive,
                  "accent-(--color-accent)": !props.autoWriteActive,
                }}
                title={
                  props.masterPanAutomated
                    ? "master pan is automated — edit the curve in the master automation panel"
                    : `master pan ${props.masterPan.toFixed(2)} (double-click or right-click to centre)`
                }
              />
              <div class="flex items-center justify-center gap-1">
                <span
                  class="text-[10px] font-mono tabular"
                  classList={{
                    "text-(--color-accent-bright)": props.masterPanAutomated,
                    "text-(--color-text-muted)": !props.masterPanAutomated,
                  }}
                >
                  {props.masterPanAutomated
                    ? "auto"
                    : props.masterPan === 0
                      ? "C"
                      : (props.masterPan < 0 ? "L" : "R") + Math.abs(props.masterPan * 100).toFixed(0)}
                </span>
                <button
                  class="grid h-5 w-5 shrink-0 place-items-center rounded transition-colors"
                  classList={{
                    "bg-(--color-accent) text-(--color-on-accent)": props.masterPanAutomated,
                    "bg-(--color-panel-hi) text-(--color-text-muted) hover:bg-(--color-panel-hi) hover:text-(--color-text)": !props.masterPanAutomated,
                  }}
                  onClick={() => props.onAutomateMasterPan()}
                  aria-label={props.masterPanAutomated ? "Show master pan curve" : "Automate master pan"}
                  title={props.masterPanAutomated ? "Show the master pan curve" : "Automate the master pan"}
                >
                  <UiIcon name="automation" size={12} />
                </button>
              </div>
            </div>
            <div class="flex flex-col gap-0.5 mt-1 pt-1 border-t border-(--color-border)">
              <button
                class="text-[10px] font-mono px-1 py-0.5 rounded"
                classList={{
                  "bg-(--color-accent)/30 text-(--color-accent-bright)": props.masterFxCount > 0 && !props.masterFxBypass,
                  "bg-(--color-panel-hi) text-(--color-text-muted) hover:text-(--color-text)": props.masterFxCount === 0,
                  "bg-(--color-panel-hi) text-(--color-text-muted) line-through": props.masterFxCount > 0 && props.masterFxBypass,
                }}
                onClick={() => props.onOpenMasterEffectRack()}
                onContextMenu={(e) => {
                  // Right-click: shared four-section submenu (automation
                  // jump → preset save/append → bypass → open rack).
                  openContextMenu(
                    e,
                    buildFxChipMenu({
                      effects: props.masterEffects,
                      automationView: props.masterAutomationView,
                      onSetAutomationView: props.onSetMasterAutomationView,
                      isMaster: true,
                      userEffectChains: props.userEffectChains,
                      onSaveChainAsPreset: props.onSaveMasterChainAsPreset,
                      onAppendEffectChain: props.onAppendMasterEffectChain,
                      bypass: props.masterFxBypass,
                      onToggleBypass: () => props.onSetMasterFxBypass(!props.masterFxBypass),
                      onOpenRack: props.onOpenMasterEffectRack,
                    }),
                  );
                }}
                title={
                  props.masterFxCount > 0
                    ? props.masterFxBypass
                      ? `master FX chain (${props.masterFxCount}) — BYPASSED (right-click to re-enable)`
                      : `master FX chain (${props.masterFxCount}) — applied post-mix${props.masterFxAutomationCount > 0 ? `, ${props.masterFxAutomationCount} param${props.masterFxAutomationCount === 1 ? "" : "s"} automated (right-click to jump to a curve)` : ""}`
                    : "open the master FX chain (limiter, EQ, compressor, …)"
                }
              >
                {props.masterFxCount > 0 ? `FX · ${props.masterFxCount}` : "FX"}
                <Show when={props.masterFxAutomationCount > 0}>
                  <span class="ml-0.5 inline-flex items-center gap-px text-(--color-accent-bright)" title="Automated settings"><UiIcon name="automation" size={10} />{props.masterFxAutomationCount}</span>
                </Show>
              </button>
              {/* Bulk actions — collapsed into a single "Actions ▾" menu so
                  the master strip stays scannable. Organized in four sections
                  (mute / reset / colour / layout) with section dividers and
                  destructive hints for the colour cleanup. */}
              <button
                class="text-[10px] font-mono px-1 py-0.5 rounded bg-(--color-panel-hi) text-(--color-text-muted) hover:bg-(--color-panel-hi) hover:text-(--color-text) flex items-center justify-center gap-1"
                aria-label="open the master strip bulk-actions menu"
                onClick={(e) => {
                  // Convert the button position into a synthetic click event
                  // so the context menu anchors to the button (so the user
                  // doesn't have to right-click). Positioned below the
                  // button so it doesn't clip the strip's top edge.
                  const r = e.currentTarget.getBoundingClientRect();
                  const synth = new MouseEvent("contextmenu", {
                    clientX: r.left,
                    clientY: r.bottom + 2,
                    bubbles: true,
                  });
                  openContextMenu(synth, [
                    menuItem("Mute all tracks", () => props.onBulkMuteAll(true), {
                      hint: "M ×N",
                    }),
                    menuItem("Unmute all tracks", () => props.onBulkMuteAll(false)),
                    menuItem("Clear every solo", () => props.onClearAllSolos()),
                    menuSeparator,
                    menuItem("Reset all volumes (0 dB)", () => {
                      props.onResetAllVolumes();
                      showToast("All track volumes reset to 0 dB", "info");
                    }),
                    menuItem("Reset all pans (centre)", () => {
                      props.onResetAllPans();
                      showToast("All track pans centred", "info");
                    }),
                    menuItem("Reset all transposes (0 st)", () => {
                      props.onResetAllTransposes();
                      showToast("All track transposes cleared", "info");
                    }),
                    menuItem(props.allFxBypassed ? "Re-enable every FX chain" : "Bypass every FX chain", () => props.onBulkFxBypass(!props.allFxBypassed), {
                      hint: props.allFxBypassed ? "all bypassed" : undefined,
                    }),
                    menuSeparator,
                    menuItem("Auto-colour by instrument category", () => {
                      props.onAutoColorByCategory();
                      showToast("Tracks coloured by category", "info");
                    }),
                    menuItem("Clear every colour override", () => props.onClearAllColors(), {
                      danger: true,
                    }),
                    menuItem("Auto-name generic tracks", () => {
                      const n = props.onAutoNameTracks();
                      showToast(
                        n === 0
                          ? "No generic track names left to update"
                          : `Renamed ${n} track${n === 1 ? "" : "s"}`,
                        n === 0 ? "warn" : "success",
                      );
                    }),
                    menuItem("Sort tracks A → Z", () => props.onSortTracksAlpha()),
                    menuSeparator,
                    menuItem(props.allCollapsed ? "Expand every track" : "Collapse every track", () => props.onBulkCollapse(!props.allCollapsed)),
                    menuItem(props.allLocked ? "Unlock every track" : "Lock every track", () => props.onBulkLock(!props.allLocked)),
                    menuItem("Reset every track row height", () => props.onResetTrackHeights()),
                    menuSeparator,
                    menuItem("Delete every empty clip…", () => {
                      const n = props.onRemoveEmptyClips();
                      showToast(
                        n === 0
                          ? "No empty clips to remove"
                          : `Removed ${n} empty clip${n === 1 ? "" : "s"}`,
                        n === 0 ? "warn" : "success",
                      );
                    }, { danger: true }),
                  ]);
                }}
                title="bulk actions for every track (mute, reset, recolour, …)"
              >
                Actions <UiIcon name="chevronRight" size={10} class="rotate-90" />
              </button>
            </div>
          </div>
        </div>
      </div>
    </div>
  );
}
