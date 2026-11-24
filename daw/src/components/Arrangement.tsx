import { trackEffectCount } from "../effectCount";
import { installArrangementErase } from "../arrangementErase";
import { For, Show, createEffect, createMemo, createSignal, on, onMount, onCleanup, untrack, type JSX } from "solid-js";
import { createPlayheadFollow } from "../playheadFollow";
import { padsOfSession } from "../duckPads";
import type { AutoPoint, Duck, EffectSpec, Marker, Section, Session, TempoChange, Track, AudioPeaks } from "../types";
import { sessionLengthBeats } from "../types";
import { trackSounds } from "../patchGraph";
import { SNAP_OPTIONS } from "../snap";
import type { LaneMove } from "../clipDrag";
import Ruler from "./Ruler";
import UiIcon from "./UiIcon";
import TrackHeader from "./TrackHeader";
import GroupHeader from "./GroupHeader";
import TrackLane from "./TrackLane";
import Playhead from "./Playhead";
import { menuItem, openContextMenu } from "../contextMenu";
import { TRACK_MIME, groupOfDrop, type TrackDrop } from "../trackGroups";
import { AUDIO_FORMATS } from "../audioFiles";
import { single } from "../lists";

const TRACK_COLORS = [
  "var(--color-track-1)",
  "var(--color-track-2)",
  "var(--color-track-3)",
  "var(--color-track-4)",
  "var(--color-track-5)",
  "var(--color-track-6)",
] as const;

const TRACK_HEIGHT = 88;
const COLLAPSED_TRACK_HEIGHT = 28; // mini-view: just name + M/S
const MIN_TRACK_HEIGHT = 60; // drag-resize floor (above which the controls still fit)
const MAX_TRACK_HEIGHT = 400;
export const TRACK_HEADER_WIDTH = 208;
const RULER_HEIGHT = 32;
const MIN_BARS = 8;

function trackRowHeight(track: { collapsed?: boolean; height?: number }): number {
  if (track.collapsed) return COLLAPSED_TRACK_HEIGHT;
  const h = track.height;
  if (typeof h === "number") {
    return Math.max(MIN_TRACK_HEIGHT, Math.min(MAX_TRACK_HEIGHT, h));
  }
  return TRACK_HEIGHT;
}

export { MIN_TRACK_HEIGHT, MAX_TRACK_HEIGHT };

interface Props {
  session: Session;
  pixelsPerBeat: number;
  /** Mouse-wheel + Cmd/Ctrl zooms the timeline (App owns the min/max clamp). */
  onZoomBy: (factor: number) => void;
  /** Continue a zoom-out gesture past the timeline minimum into the canvas. */
  onZoomOut?: (factor: number) => void;
  positionBeats: number;
  isPlaying: boolean;
  /** Current playback peak (linear, 0..1+) for a track id — 0 when stopped or
   *  before the per-track stem analysis runs. */
  trackLevel: (trackId: number) => number;
  selectedClipIds: ReadonlySet<number>;
  /** Phrase focused on the musical canvas; linked clips receive a quiet ring. */
  selectedPhraseId?: number | null;
  onMakeClipUnique?: (clipId: number) => void;
  phraseUseCount?: (phraseId: number) => number;
  onOpenPhraseSounds?: (trackId: number) => void;
  focusedClipId?: number | null;
  onBeginMixEdit?: () => void;
  selectedTrackIds: ReadonlySet<number>;
  loopRegion: [number, number] | null;
  loopEnabled: boolean;
  onSelectClip: (clipId: number, additive: boolean) => void;
  onOpenClip: (clipId: number) => void;
  onToggleClipMute: (clipId: number) => void;
  onToggleClipLoop: (clipId: number) => void;
  onClipContextMenu: (clipId: number, e: MouseEvent) => void;
  onLaneContextMenu: (trackId: number, barsRaw: number, e: MouseEvent) => void;
  onSeekBeat: (beat: number) => void;
  onSetLoop: (startBeat: number, endBeat: number) => void;
  onClearLoop?: () => void;
  /** Ripple edits over the current loop region (no-ops if none is set). */
  onInsertTime: () => void;
  onDuplicateTime: () => void;
  onDeleteTime: () => void;
  onSelectClipsInRegion: () => void;
  markers: Marker[];
  onAddMarker: (bar: number) => void;
  onRenameMarker: (id: number, name: string) => void;
  onDeleteMarker: (id: number) => void;
  onMoveMarker: (id: number, bar: number) => void;
  onChangeMarkerColor: (id: number, color: string | undefined) => void;
  /** Tier 2.1 tempo map (drawn on the ruler). */
  tempoChanges: TempoChange[];
  baseBpm: number;
  onAddTempoChange: (bar: number, bpm: number, timeSig: [number, number] | undefined) => void;
  onEditTempoChange: (bar: number, bpm: number, timeSig: [number, number] | undefined) => void;
  onDeleteTempoChange: (bar: number) => void;
  onMoveTempoChange: (oldBar: number, newBar: number) => void;
  /** Authored sections (Tier 2.2) — drawn as ruler bands. */
  sections: Section[];
  onOpenSections: () => void;
  onAddTrack: () => void;
  /** Append a new track preloaded with a sample (file picker). */
  onAddSampleTrack: () => void;
  onRenameTrack: (trackId: number, name: string) => void;
  onChangeInstrument: (trackId: number, instrument: string) => void;
  onToggleMute: (trackId: number) => void;
  onToggleSolo: (trackId: number, exclusive?: boolean) => void;
  onOpenLibrary: (trackId: number) => void;
  onLoadSample: (trackId: number) => void;
  onAddAudioClip: (trackId: number) => void;
  /** Which track (if any) is armed for microphone recording (sprint 567). */
  armedTrackId: number | null;
  onToggleRecordArm: (trackId: number) => void;
  onOpenEffectRack: (trackId: number) => void;
  /** Open a bus's effect rack from the bus chip on a track header. */
  onOpenBusEffects?: (busId: number) => void;
  /** Make track `targetId` quieter while track `triggerId` plays. */
  /** `pad` is the pitch of the pad of the trigger track's kit, for a duck
   *  that listens to that pad only. */
  onAddDuck?: (targetId: number, triggerId: number, pad?: number) => void;
  /** Change the duck at `index` in the song's duck list. */
  onChangeDuck?: (index: number, patch: Partial<Pick<Duck, "amount_db" | "attack_ms" | "release_ms">>) => void;
  /** Remove the duck at `index` in the song's duck list. */
  onRemoveDuck?: (index: number) => void;
  onChangeVolume: (trackId: number, volume: number) => void;
  onChangePan: (trackId: number, pan: number) => void;
  onChangeTranspose: (trackId: number, semitones: number) => void;
  onChangeTrackColor: (trackId: number, color: string | undefined) => void;
  onSelectTrack: (trackId: number, additive: boolean, toggle: boolean) => void;
  onRemoveSelectedTracks: () => void;
  onDuplicateSelectedTracks: () => void;
  onToggleTrackCollapse: (trackId: number) => void;
  onResizeTrack: (trackId: number, newHeight: number) => void;
  onToggleTrackLock: (trackId: number) => void;
  onMoveTrack: (trackId: number, delta: -1 | 1) => void;
  onDuplicateTrack: (trackId: number) => void;
  onInsertTrack: (trackId: number, position: "above" | "below") => void;
  /** Mute every other (non-folder) track; a second call un-mutes all. */
  onIsolateTrack: (trackId: number) => void;
  /** Render this track alone to a WAV (user picks the destination). */
  onBounceTrack: (trackId: number) => void;
  onRemoveTrack: (trackId: number) => void;
  /** Wrap a track (or the current track selection) in a new group/folder. */
  onGroupTrack: (trackId: number) => void;
  /** Pull a track (or the current selection) out of its group. */
  onRemoveFromGroup: (trackId: number) => void;
  /** Move a track (or the selection it is part of) into a group. */
  onMoveTracksToGroup?: (trackId: number, groupId: number) => void;
  /** Drop a dragged track (or the selection it is part of) in the track list. */
  onDropTracks?: (trackId: number, drop: TrackDrop) => void;
  /** Dissolve a group/folder track (members become top-level). */
  onUngroup: (groupId: number) => void;
  /** Add a fresh track as a member of the given group/folder. */
  onAddTrackToGroup: (groupId: number) => void;
  /** Collapse (mini-view) or expand every track at once. */
  onSetAllCollapsed: (collapsed: boolean) => void;
  /** When true, every muted (non-folder) track is hidden from the arrangement
   *  view — focus mode for large mixes. Mixer + emit are unaffected. */
  hideMutedTracks: boolean;
  /** Navigation can temporarily expose a destination without changing musical state. */
  revealedTrackId?: number | null;
  onToggleHideMutedTracks: () => void;
  /** Replace a track's automation curve for `param` (empty array clears it). */
  onChangeAutomation: (trackId: number, param: string, points: AutoPoint[]) => void;
  /** Show / hide an automation overlay on a track's lane (`undefined` hides). */
  onSetAutomationView: (trackId: number, param: string | undefined) => void;
  /** Set per-track timing offset (beats; -ve = earlier, +ve = later). */
  onChangeTrackDelay: (trackId: number, delayBeats: number) => void;
  /** Set / clear a track's swing override (0..1; `undefined` inherits global). */
  onChangeTrackSwing: (trackId: number, swing: number | undefined) => void;
  /** Session-global swing (0..1) — the inherited default shown per track. */
  sessionSwing: number;
  /** When true, page-flip horizontal scroll to keep the playhead in view
   *  during playback. When false, the user owns the scroll position. */
  followPlayhead: boolean;
  /** Browser sidebar dropped an instrument expression on a track header. */
  onDropInstrument: (trackId: number, expression: string) => void;
  /** Sound dropped on empty arrangement space: create and place a phrase. */
  onDropInstrumentAt?: (instrument: { expression: string; name?: string }, trackId: number, startBars: number) => void;
  /** Sound dropped on a clip: assign it to that clip's phrase. */
  onDropInstrumentOnClip?: (instrument: { expression: string; name?: string }, clipId: number) => void;
  /** Browser sidebar dropped an effect kind on a track header (append). */
  onDropEffect: (trackId: number, effectKind: string) => void;
  /** Browser sidebar dropped a whole effect-chain JSON on a track header. */
  onDropEffectChain: (trackId: number, chainJson: string) => void;
  /** Save a track's current instrument expression as a User preset. */
  onSaveTrackInstrumentAsPreset: (trackId: number) => void;
  /** Save a track's full FX chain as a user effect-chain preset. */
  onSaveTrackChainAsPreset: (trackId: number) => void;
  /** User FX-chain preset library (the same one BrowserSidebar lists).
   *  Surfaced in the per-track fx-chip right-click submenu so a saved
   *  chain can be appended without opening the sidebar. */
  userEffectChains: ReadonlyArray<{ name: string; chain: EffectSpec[] }>;
  /** Append a user FX-chain preset to a track. Same handler the browser
   *  sidebar's "apply preset" gesture calls. */
  onAppendEffectChain: (trackId: number, chain: EffectSpec[]) => void;
  /** Reset volume/pan/transpose/delay/effects/automation to defaults. */
  onResetTrack: (trackId: number) => void;
  /** Toggle a track's solo_defeat flag. */
  onToggleSoloDefeat: (trackId: number) => void;
  /** Toggle a track's fx_bypass flag. */
  onToggleFxBypass: (trackId: number) => void;
  /** Toggle a track's drum_view flag (per-track piano-roll cosmetic). */
  onToggleDrumView: (trackId: number) => void;
  /** Replace the clip selection with every clip on `trackId`. */
  onSelectAllClipsOnTrack: (trackId: number) => void;
  /** Unmute every clip on `trackId` in one undo step. */
  onUnmuteAllClipsOnTrack: (trackId: number) => void;
  /** Remove every clip on `trackId` in one undo step. */
  onClearAllClipsOnTrack: (trackId: number) => void;
  /** Duplicate `trackId` as a template (channel-strip + starter clip, no notes). */
  onDuplicateTrackAsTemplate: (trackId: number) => void;
  /** Set/clear the per-track free-form notes. */
  onChangeTrackNotes: (trackId: number, notes: string | undefined) => void;
  /** Set/clear the per-track display icon (empty / undefined clears). */
  onChangeTrackIcon: (trackId: number, icon: string | undefined) => void;
  /** Browser-sidebar dropped a pattern JSON on a clip in the arrangement. */
  onDropPattern: (clipId: number, patternJson: string) => void;
  /** Optional accessor returning a peak envelope for the given track's
   *  sample (for `file("…")` instruments). Returns `undefined` for
   *  non-sample tracks. */
  samplePeaks?: (trackId: number) => AudioPeaks | undefined;
  clipPeaks?: (clipId: number) => AudioPeaks | undefined;
  /** Per-clip retained-source window (fraction) for trimmed audio clips. */
  clipWindow?: (clipId: number) => { start: number; end: number } | undefined;
  /** Per-clip longest right-edge resize (bars), forwarded to each lane. */
  clipMaxLengthBars?: (clipId: number) => number | undefined;
  /** Per-clip earliest left-edge trim (bars), forwarded to each lane. */
  clipMinStartBars?: (clipId: number) => number | undefined;
  /** One undo step per clip resize gesture. */
  onOpenUndoStep?: () => void;
  onCloseUndoStep?: () => void;
  /** Tempo in BPM — passed through so the track context menu can render the
   *  per-track delay value as ms. */
  bpm: number;
  onCreateClipAt: (trackId: number, startBars: number) => void;
  /** Snap granularity in bars (0 = off) for clip create / move / resize. */
  clipSnapBars: number;
  onChangeSnap: (snapBars: number) => void;
  /** Live arrangement move-drag offset (bars), or null when idle. */
  clipDragDeltaBars: number | null;
  /** Live vertical move-drag delta in tracks (signed). */
  /** Where each track holding a dragged clip lands, or null when idle. */
  clipDragLaneMoves: ReadonlyMap<number, LaneMove> | null;
  onClipMoveStart: (anchorClipId: number, copy?: boolean) => void;
  onEraseClips?: (ids: ReadonlySet<number>) => void;
  onClipMoveMove: (anchorClipId: number, dxBars: number, freeMove: boolean, clientY: number) => void;
  onClipMoveEnd: () => void;
  onResizeClip: (clipId: number, newLengthBars: number) => void;
  onResizeClipLeft: (clipId: number, newStartBars: number) => void;
  /** App-side hook to grab the arrangement's outer scroll element so it can
   *  imperatively scroll the timeline (e.g. "zoom to selection"). Fires once
   *  on mount with the element, and once with `null` on unmount. */
  registerScrollEl?: (el: HTMLDivElement | null) => void;
}

/** The text of the one sound `track` plays, or undefined when it plays
 *  several or an audio file. */
function onlySoundOfIn(session: Session, track: Track): string | undefined {
  const sounds = trackSounds(session, track);
  return single(sounds)?.expression;
}

export default function Arrangement(props: Props): JSX.Element {
  const onlySoundOf = (track: Track) => onlySoundOfIn(props.session, track);
  const beatsPerBar = () => props.session.time_signature[0];
  /** The pads of each track's kit, for the duck menu and the duck chips. */
  const duckPads = createMemo(() => padsOfSession(props.session));

  // A track muted while muted tracks are hidden stays on screen, so it can be
  // unmuted, until the user presses anywhere outside its row.
  const [dismissals, setDismissals] = createSignal(0);
  // What the memo below compares against, taken once as it starts.
  let mutedBefore = untrack(() => new Set(props.session.tracks.filter((t) => t.muted).map((t) => t.id)));
  let hidingBefore = untrack(() => props.hideMutedTracks);
  let dismissalsBefore = 0;
  const justMutedIds = createMemo<ReadonlySet<number>>((kept) => {
    const muted = new Set(props.session.tracks.filter((t) => t.muted).map((t) => t.id));
    const hiding = props.hideMutedTracks;
    const dismissed = dismissals();
    const fresh = [...muted].filter((id) => !mutedBefore.has(id));
    const reset = hiding !== hidingBefore || dismissed !== dismissalsBefore;
    mutedBefore = muted;
    hidingBefore = hiding;
    dismissalsBefore = dismissed;
    const next = new Set(reset ? [] : [...kept].filter((id) => muted.has(id)));
    if (hiding) for (const id of fresh) next.add(id);
    return next;
  }, new Set<number>());
  function forgetJustMuted(event: PointerEvent) {
    const kept = justMutedIds();
    if (kept.size === 0) return;
    const row = (event.target as Element).closest<HTMLElement>("[data-track-id], [data-track-lane]");
    const rowId = Number(row?.dataset.trackId ?? row?.dataset.trackLane);
    if (row && kept.has(rowId)) return;
    setDismissals((n) => n + 1);
  }
  const hiddenAsMuted = (track: Track) =>
    props.hideMutedTracks && !!track.muted && track.id !== props.revealedTrackId && !justMutedIds().has(track.id);

  // Row height while a track's bottom edge is dragged, so its header and lane
  // resize together. Null when no resize is live.
  const [rowResize, setRowResize] = createSignal<{ trackId: number; height: number } | null>(null);
  const rowHeight = (track: Track) => {
    const live = rowResize();
    return live && live.trackId === track.id
      ? Math.max(MIN_TRACK_HEIGHT, Math.min(MAX_TRACK_HEIGHT, live.height))
      : trackRowHeight(track);
  };

  // Length change of a live right-edge resize of a selected clip, previewed
  // on every other selected note clip. Null when no resize is live.
  const [groupResize, setGroupResize] = createSignal<{ clipId: number; deltaBars: number } | null>(null);
  const contentBars = () =>
    Math.max(1, Math.ceil(sessionLengthBeats(props.session) / beatsPerBar()));
  const totalBars = () => Math.max(contentBars(), MIN_BARS);

  function trackColor(trackIndex: number) {
    return (
      props.session.tracks[trackIndex]?.color ??
      TRACK_COLORS[trackIndex % TRACK_COLORS.length] ??
      TRACK_COLORS[0]
    );
  }

  /** Playback peak shown in a track's header meter. A folder has no stem of its
   *  own, so it reads the loudest of its members. */
  function meterLevel(track: Track): number {
    if (!track.is_group) return props.trackLevel(track.id);
    let mx = 0;
    for (const m of props.session.tracks) if (m.group_id === track.id) mx = Math.max(mx, props.trackLevel(m.id));
    return mx;
  }

  /** The tracks in display order: each group/folder track followed immediately
   *  by its member tracks (members are hidden when the group is collapsed).
   *  `childIds` is the set of tracks that appear as group members — they render
   *  one indent level in. Tracks whose `group_id` doesn't resolve to a real
   *  folder fall back to top-level. */
  const displayOrder = createMemo<{ tracks: Track[]; childIds: Set<number> }>(() => {
    const tracks = props.session.tracks;
    const groupIds = new Set(tracks.filter((t) => t.is_group).map((t) => t.id));
    const childIds = new Set(
      tracks.filter((t) => t.group_id != null && groupIds.has(t.group_id)).map((t) => t.id),
    );
    const ordered: Track[] = [];
    for (const t of tracks) {
      if (childIds.has(t.id)) continue; // emitted under its folder below
      if (!t.is_group && hiddenAsMuted(t)) continue;
      ordered.push(t);
      if (t.is_group && (!t.collapsed || tracks.some((child) => child.id === props.revealedTrackId && child.group_id === t.id))) {
        for (const c of tracks) {
          if (!childIds.has(c.id) || c.group_id !== t.id) continue;
          if (hiddenAsMuted(c)) continue;
          ordered.push(c);
        }
      }
    }
    return { tracks: ordered, childIds };
  });
  /** Where a track dragged in the track list would land now. */
  const [trackDrop, setTrackDrop] = createSignal<TrackDrop | null>(null);
  const draggingTrack = (e: DragEvent) => !!e.dataTransfer?.types.includes(TRACK_MIME);
  /** Follow a dragged track over the row of `overId`, or below every row
   *  when `overId` is null. */
  function onTrackDragOver(e: DragEvent, overId: number | null) {
    if (!draggingTrack(e)) return;
    e.preventDefault();
    if (e.dataTransfer) e.dataTransfer.dropEffect = "move";
    if (overId == null) {
      setTrackDrop({ end: true });
      return;
    }
    const rect = (e.currentTarget as HTMLElement).getBoundingClientRect();
    setTrackDrop({ overId, half: e.clientY < rect.top + rect.height / 2 ? "upper" : "lower" });
  }
  function onTrackDrop(e: DragEvent) {
    if (!draggingTrack(e)) return;
    e.preventDefault();
    const trackId = Number(e.dataTransfer?.getData(TRACK_MIME));
    const drop = trackDrop();
    setTrackDrop(null);
    if (drop && Number.isFinite(trackId)) props.onDropTracks?.(trackId, drop);
  }
  /** The edge of this row where a dragged track would land, if any. */
  function trackDropEdge(trackId: number): "top" | "bottom" | null {
    const drop = trackDrop();
    if (!drop || "end" in drop || drop.overId !== trackId) return null;
    return drop.half === "upper" ? "top" : "bottom";
  }

  const childCountOf = (groupId: number) =>
    props.session.tracks.filter((t) => t.group_id === groupId).length;

  /** True when `track` won't be heard given the current mute / solo state
   *  (its own, plus its folder's). Used to fade the lane / header. Mirrors the
   *  emit folding so the visuals match playback. */
  function trackDimmed(track: Track): boolean {
    const anySolo = props.session.tracks.some((t) => t.solo);
    const g =
      track.group_id != null
        ? props.session.tracks.find((x) => x.is_group && x.id === track.group_id)
        : undefined;
    if (anySolo) return !(track.solo || (g?.solo ?? false));
    return !!track.muted || !!g?.muted;
  }

  // While playing, the view follows the playhead until the person scrolls
  // away. The sticky track-header column covers the leftmost
  // TRACK_HEADER_WIDTH px of the scrolled content.
  let scrollEl: HTMLDivElement | undefined;
  const follow = createPlayheadFollow();
  createEffect(on(() => props.isPlaying, (playing) => { if (playing) follow.restart(); }));
  createEffect(() => {
    const x = TRACK_HEADER_WIDTH + props.positionBeats * props.pixelsPerBeat;
    if (!props.isPlaying || !scrollEl || !props.followPlayhead) return;
    const to = follow.step({ scrollLeft: scrollEl.scrollLeft, width: scrollEl.clientWidth, covered: TRACK_HEADER_WIDTH }, x);
    if (to == null) return;
    scrollEl.scrollLeft = to;
    follow.landed(scrollEl.scrollLeft);
  });

  createEffect(() => {
    const id = props.focusedClipId;
    if (id == null) return;
    requestAnimationFrame(() => {
      if (!scrollEl) return;
      const clip = scrollEl.querySelector<HTMLElement>(`[data-clip-id="${id}"]`);
      if (!clip) return;
      const bounds = scrollEl.getBoundingClientRect();
      const note = clip.getBoundingClientRect();
      const delta = note.bottom > bounds.bottom - 12 ? note.bottom - bounds.bottom + 12
        : note.top < bounds.top + RULER_HEIGHT ? note.top - bounds.top - RULER_HEIGHT : 0;
      if (delta) scrollEl.scrollTop += delta;
    });
  });

  let zoomFrame = 0;
  let zoomAnchor: { beat: number; x: number } | null = null;
  onCleanup(() => cancelAnimationFrame(zoomFrame));
  function zoomAt(factor: number, clientX: number) {
    if (!scrollEl) return;
    const x = Math.max(0, clientX - scrollEl.getBoundingClientRect().left - TRACK_HEADER_WIDTH);
    const beat = zoomAnchor
      ? zoomAnchor.beat + (x - zoomAnchor.x) / props.pixelsPerBeat
      : (scrollEl.scrollLeft + x) / props.pixelsPerBeat;
    zoomAnchor = { beat, x };
    props.onZoomBy(factor);
    cancelAnimationFrame(zoomFrame);
    zoomFrame = requestAnimationFrame(() => {
      if (scrollEl) scrollEl.scrollLeft = Math.max(0, beat * props.pixelsPerBeat - x);
      zoomAnchor = null;
    });
  }

  function onWheel(e: WheelEvent) {
    if (!(e.ctrlKey || e.metaKey)) return;
    e.preventDefault();
    const factor = Math.exp(-Math.max(-100, Math.min(100, e.deltaY)) * 0.008);
    if (factor < 1 && props.pixelsPerBeat <= 16 && props.onZoomOut) { props.onZoomOut(factor); return; }
    zoomAt(factor, e.clientX);
  }

  onMount(() => {
    const el = scrollEl;
    if (!el) return;
    let lastScale = 1;
    const start = (event: Event) => {
      event.preventDefault(); lastScale = 1;
    };
    const change = (event: Event) => {
      event.preventDefault();
      const gesture = event as Event & { scale?: number; clientX?: number };
      if (!gesture.scale || gesture.scale <= 0) return;
      const factor = gesture.scale / lastScale;
      if (factor < 1 && props.pixelsPerBeat <= 16 && props.onZoomOut) props.onZoomOut(factor);
      else zoomAt(factor, gesture.clientX ?? el.getBoundingClientRect().left + el.clientWidth / 2);
      lastScale = gesture.scale;
    };
    el.addEventListener("gesturestart", start);
    el.addEventListener("gesturechange", change);
    onCleanup(() => { el.removeEventListener("gesturestart", start); el.removeEventListener("gesturechange", change); });
  });

  onMount(() => {
    const doc = scrollEl?.ownerDocument;
    if (!doc) return;
    doc.addEventListener("pointerdown", forgetJustMuted, true);
    onCleanup(() => doc.removeEventListener("pointerdown", forgetJustMuted, true));
  });

  onMount(() => {
    const el = scrollEl;
    if (!el || !props.onEraseClips) return;
    onCleanup(installArrangementErase(el, {
      viewport: () => {
        const bounds = el.getBoundingClientRect();
        return new DOMRect(
          bounds.left + TRACK_HEADER_WIDTH,
          bounds.top + RULER_HEIGHT,
          Math.max(0, el.clientWidth - TRACK_HEADER_WIDTH),
          Math.max(0, el.clientHeight - RULER_HEIGHT),
        );
      },
      canErase: (id) => props.session.tracks.some((track) => !track.locked && track.clips.some((clip) => clip.id === id && !clip.locked)),
      remove: (ids) => props.onEraseClips?.(ids),
      menu: (target, event) => {
        const clip = target.closest<HTMLElement>("[data-clip-id]");
        if (clip) { props.onClipContextMenu(Number(clip.dataset.clipId), event); return; }
        const lane = target.closest<HTMLElement>("[data-track-lane]");
        if (lane) props.onLaneContextMenu(Number(lane.dataset.trackLane), Math.max(0, (event.clientX - lane.getBoundingClientRect().left) / (beatsPerBar() * props.pixelsPerBeat)), event);
      },
    }));
  });

  // Middle-click drag panning — the "hand tool" gesture FL Studio / Bitwig /
  // Reaper all share. The pointer locks to the down-position and drag motion
  // counter-scrolls the viewport so the content tracks the cursor.
  let panStart: { x: number; y: number; sx: number; sy: number } | null = null;
  function onPanPointerDown(e: PointerEvent) {
    if (e.button !== 1 || !scrollEl) return;
    e.preventDefault();
    panStart = {
      x: e.clientX,
      y: e.clientY,
      sx: scrollEl.scrollLeft,
      sy: scrollEl.scrollTop,
    };
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
  }
  function onPanPointerMove(e: PointerEvent) {
    if (!panStart || !scrollEl) return;
    scrollEl.scrollLeft = panStart.sx - (e.clientX - panStart.x);
    scrollEl.scrollTop = panStart.sy - (e.clientY - panStart.y);
  }
  function onPanPointerUp() {
    panStart = null;
  }

  return (
    <section class="flex-1 min-h-0 flex flex-col overflow-hidden bg-(--color-bg)">
      {/* Outer scroll container — horizontal + vertical scroll for the whole arrangement */}
      <div
        ref={(el) => {
          scrollEl = el;
          props.registerScrollEl?.(el);
        }}
        class="flex-1 overflow-auto relative"
        onWheel={onWheel}
        onScroll={(event) => follow.scrolled(event.currentTarget.scrollLeft)}
        onPointerDown={onPanPointerDown}
        onPointerMove={onPanPointerMove}
        onPointerUp={onPanPointerUp}
        onPointerCancel={onPanPointerUp}
      >
        {/* The content box, as tall as all tracks. The playhead, loop band and
            marker lines are positioned in it, so they reach the last track
            however far the view scrolls. */}
        <div class="relative min-h-full" data-arrangement-content>
        <div class="flex sticky top-0 z-30 bg-(--color-surface) border-b border-(--color-border)">
          {/* Top-left corner above track headers — holds the snap selector */}
          <div
            class="shrink-0 sticky left-0 z-10 bg-(--color-surface) border-r border-(--color-border) flex items-center gap-1.5 px-2.5"
            style={{ width: `${TRACK_HEADER_WIDTH}px`, height: `${RULER_HEIGHT}px` }}
          >
            <UiIcon name="grid" size={13} class="text-(--color-text-muted)" />
            <select
              class="bg-(--color-bg) border border-(--color-border) rounded px-1 py-0.5 text-xs font-mono text-(--color-text) outline-none focus:border-(--color-accent)"
              value={props.clipSnapBars}
              onChange={(e) => props.onChangeSnap(Number(e.currentTarget.value))}
              title="Clip grid. Clips snap to this fraction of a bar." aria-label="Clip grid"
            >
              <For each={SNAP_OPTIONS}>
                {(o) => <option value={o.value}>{o.label}</option>}
              </For>
            </select>
            <button class="grid h-6 w-6 shrink-0 place-items-center rounded text-(--color-text-muted) hover:bg-(--color-hover) hover:text-(--color-text)" aria-label="Fit song" title="Fit song" onClick={() => {
              if (!scrollEl) return;
              props.onZoomBy(Math.max(1, scrollEl.clientWidth - TRACK_HEADER_WIDTH - 24) / Math.max(1, sessionLengthBeats(props.session) * props.pixelsPerBeat));
              scrollEl.scrollLeft = 0;
            }}><UiIcon name="fit" size={14} /></button>
            {(() => {
              const mutedCount = props.session.tracks.filter((t) => !t.is_group && t.muted).length;
              return (
                <button
                  class="toggle ml-auto shrink-0 px-1 h-5 rounded text-[10px] leading-none flex items-center gap-0.5"
                  classList={{ hidden: mutedCount === 0 && !props.hideMutedTracks }}
                  aria-label="Hide muted tracks"
                  aria-pressed={!!props.hideMutedTracks}
                  onClick={() => props.onToggleHideMutedTracks()}
                  title={
                    props.hideMutedTracks
                      ? `hiding ${mutedCount} muted track${mutedCount === 1 ? "" : "s"} — click to show them again`
                      : `hide ${mutedCount} muted track${mutedCount === 1 ? "" : "s"} from the arrangement view`
                  }
                >
                  <UiIcon name="hide" size={13} />
                  <Show when={mutedCount > 0}>
                    <span class="font-mono tabular text-[10px]">{mutedCount}</span>
                  </Show>
                </button>
              );
            })()}
            <button
              class="shrink-0 w-5 h-5 rounded text-[10px] leading-none text-(--color-text-muted) hover:text-(--color-text) hover:bg-(--color-panel-hi)"
              onClick={() => props.onSetAllCollapsed(props.session.tracks.some((t) => !t.collapsed))}
              title={props.session.tracks.some((t) => !t.collapsed) ? "Collapse all tracks" : "Expand all tracks"}
              aria-label={props.session.tracks.some((t) => !t.collapsed) ? "Collapse all tracks" : "Expand all tracks"}
            >
              <UiIcon name={props.session.tracks.some((t) => !t.collapsed) ? "collapseAll" : "expandAll"} size={13} />
            </button>
          </div>
          <Ruler
            totalBars={totalBars()}
            beatsPerBar={beatsPerBar()}
            pixelsPerBeat={props.pixelsPerBeat}
            loopRegion={props.loopRegion}
            loopEnabled={props.loopEnabled}
            markers={props.markers}
            onSeekBeat={props.onSeekBeat}
            onSetLoop={props.onSetLoop}
            onClearLoop={props.onClearLoop}
            onInsertTime={props.onInsertTime}
            onDuplicateTime={props.onDuplicateTime}
            onDeleteTime={props.onDeleteTime}
            onSelectClipsInRegion={props.onSelectClipsInRegion}
            onAddMarker={props.onAddMarker}
            onRenameMarker={props.onRenameMarker}
            onDeleteMarker={props.onDeleteMarker}
            onMoveMarker={props.onMoveMarker}
            onChangeMarkerColor={props.onChangeMarkerColor}
            playheadBeats={props.positionBeats}
            playheadSmooth={props.isPlaying}
            snapBars={props.clipSnapBars}
            tempoChanges={props.tempoChanges}
            baseBpm={props.baseBpm}
            onAddTempoChange={props.onAddTempoChange}
            onEditTempoChange={props.onEditTempoChange}
            onDeleteTempoChange={props.onDeleteTempoChange}
            onMoveTempoChange={props.onMoveTempoChange}
            sections={props.sections}
            onOpenSections={props.onOpenSections}
          />
        </div>

        <For each={displayOrder().tracks.map((track) => track.id)}>
          {(trackId) => {
            const initialTrack = props.session.tracks.find((track) => track.id === trackId)!;
            const track = createMemo(() => props.session.tracks.find((track) => track.id === trackId) ?? initialTrack);
            const arrIdx = () => props.session.tracks.indexOf(track());
            const depth = () => (displayOrder().childIds.has(track().id) ? 1 : 0);
            // Track index, 1-based, counting only non-folder tracks (folders
            // get null and render as ▣ instead of a number).
            const trackNumber = (): number | null => {
              if (track().is_group) return null;
              let n = 0;
              for (const t of props.session.tracks) {
                if (t.is_group) continue;
                n++;
                if (t.id === track().id) return n;
              }
              return null;
            };
            return (
              <div
                class="relative flex"
                data-track-row={track().id}
                onDragOver={(e) => onTrackDragOver(e, track().id)}
                onDrop={onTrackDrop}
                onDragEnd={() => setTrackDrop(null)}
              >
                <Show when={trackDropEdge(track().id)}>
                  {(edge) => (
                    <div
                      class="pointer-events-none absolute right-0 z-20 h-0.5 bg-(--color-accent)"
                      classList={{ "top-0": edge() === "top", "bottom-0": edge() === "bottom" }}
                      // The line starts one indent in when the track would join a group.
                      style={{ left: groupOfDrop(props.session.tracks, trackDrop()!) != null ? "14px" : "0px" }}
                      data-track-drop-line={edge()}
                      data-track-drop-joins-group={groupOfDrop(props.session.tracks, trackDrop()!) != null ? "true" : undefined}
                    />
                  )}
                </Show>
                <Show
                  when={track().is_group}
                  fallback={
                    <>
                      <TrackHeader
                        onBeginEdit={props.onBeginMixEdit}
                        track={track()}
                        soundExpression={onlySoundOf(track())}
                        effectCount={trackEffectCount(props.session, track())}
                        soundLabel={(() => {
                          const ids = [...new Set(track().clips.flatMap((clip) => {
                            const phrase = props.session.patterns?.find(({ id }) => id === clip.pattern_id);
                            return phrase?.instrument_id == null ? [] : [phrase.instrument_id];
                          }))];
                          if (ids.length === 0) return undefined;
                          if (ids.length > 1) return `${ids.length} sounds`;
                          return props.session.instruments?.find(({ id }) => id === ids[0])?.name;
                        })()}
                        index={arrIdx()}
                        isLast={arrIdx() === props.session.tracks.length - 1}
                        depth={depth()}
                        dimmed={trackDimmed(track())}
                        trackColor={trackColor(arrIdx())}
                        meterLevel={() => meterLevel(track())}
                        playing={props.isPlaying}
                        width={TRACK_HEADER_WIDTH}
                        height={rowHeight(track())}
                        selected={props.selectedTrackIds.has(track().id)}
                        selectedCount={props.selectedTrackIds.size}
                        onSelect={(additive, toggle) => props.onSelectTrack(track().id, additive, toggle)}
                        onBulkRemove={props.onRemoveSelectedTracks}
                        onBulkDuplicate={props.onDuplicateSelectedTracks}
                        onRename={(name) => props.onRenameTrack(track().id, name)}
                        onChangeInstrument={(inst) => props.onChangeInstrument(track().id, inst)}
                        onToggleMute={() => props.onToggleMute(track().id)}
                        onToggleSolo={(exclusive) => props.onToggleSolo(track().id, exclusive)}
                        onOpenLibrary={() => props.onOpenLibrary(track().id)}
                        onOpenPhraseSounds={() => props.onOpenPhraseSounds?.(track().id)}
                        onLoadSample={() => props.onLoadSample(track().id)}
                        onAddAudioClip={() => props.onAddAudioClip(track().id)}
                        recordArmed={props.armedTrackId === track().id}
                        onToggleRecordArm={() => props.onToggleRecordArm(track().id)}
                        onOpenEffectRack={() => props.onOpenEffectRack(track().id)}
                        buses={props.session.buses}
                        ducks={props.session.ducks}
                        onOpenBusEffects={props.onOpenBusEffects}
                        tracks={props.session.tracks}
                        padsOf={duckPads()}
                        onAddDuck={props.onAddDuck ? (...pick) => props.onAddDuck!(track().id, ...pick) : undefined}
                        onChangeDuck={props.onChangeDuck}
                        onRemoveDuck={props.onRemoveDuck}
                        onChangeVolume={(v) => props.onChangeVolume(track().id, v)}
                        onChangePan={(p) => props.onChangePan(track().id, p)}
                        onChangeTranspose={(st) => props.onChangeTranspose(track().id, st)}
                        onChangeColor={(c) => props.onChangeTrackColor(track().id, c)}
                        onToggleCollapse={() => props.onToggleTrackCollapse(track().id)}
                        onResizePreview={(height) => setRowResize(height == null ? null : { trackId: track().id, height })}
                        onResize={(h) => props.onResizeTrack(track().id, h)}
                        onToggleLock={() => props.onToggleTrackLock(track().id)}
                        onMoveUp={() => props.onMoveTrack(track().id, -1)}
                        onMoveDown={() => props.onMoveTrack(track().id, 1)}
                        onDuplicate={() => props.onDuplicateTrack(track().id)}
                        onInsertAbove={() => props.onInsertTrack(track().id, "above")}
                        onInsertBelow={() => props.onInsertTrack(track().id, "below")}
                        onIsolate={() => props.onIsolateTrack(track().id)}
                        onBounceTrack={() => props.onBounceTrack(track().id)}
                        onRemove={() => props.onRemoveTrack(track().id)}
                        onGroup={() => props.onGroupTrack(track().id)}
                        onRemoveFromGroup={() => props.onRemoveFromGroup(track().id)}
                        onMoveToGroup={props.onMoveTracksToGroup ? (groupId) => props.onMoveTracksToGroup!(track().id, groupId) : undefined}
                        onSetAutomationView={(param) => props.onSetAutomationView(track().id, param)}
                        automationView={track().automation_view}
                        onChangeDelay={(b) => props.onChangeTrackDelay(track().id, b)}
                        onChangeSwing={(s) => props.onChangeTrackSwing(track().id, s)}
                        sessionSwing={props.sessionSwing}
                        bpm={props.bpm}
                        onDropInstrument={(expr) => props.onDropInstrument(track().id, expr)}
                        onDropEffect={(kind) => props.onDropEffect(track().id, kind)}
                        onDropEffectChain={(json) => props.onDropEffectChain(track().id, json)}
                        onSaveAsPreset={() => props.onSaveTrackInstrumentAsPreset(track().id)}
                        onSaveChainAsPreset={() => props.onSaveTrackChainAsPreset(track().id)}
                        userEffectChains={props.userEffectChains}
                        onAppendEffectChain={(chain) => props.onAppendEffectChain(track().id, chain)}
                        onResetTrack={() => props.onResetTrack(track().id)}
                        onToggleSoloDefeat={() => props.onToggleSoloDefeat(track().id)}
                        onToggleFxBypass={() => props.onToggleFxBypass(track().id)}
                        onToggleDrumView={() => props.onToggleDrumView(track().id)}
                        onSelectAllClipsOnTrack={() => props.onSelectAllClipsOnTrack(track().id)}
                        mutedClipCount={track().clips.filter((c) => !!c.muted).length}
                        onUnmuteAllClipsOnTrack={() => props.onUnmuteAllClipsOnTrack(track().id)}
                        onClearAllClipsOnTrack={() => props.onClearAllClipsOnTrack(track().id)}
                        onDuplicateAsTemplate={() => props.onDuplicateTrackAsTemplate(track().id)}
                        trackNumber={trackNumber()}
                        onChangeNotes={(notes) => props.onChangeTrackNotes(track().id, notes)}
                        onChangeIcon={(icon) => props.onChangeTrackIcon(track().id, icon)}
                      />
                      <TrackLane
                        track={track()}
                        soundExpression={onlySoundOf(track())}
                        trackColor={trackColor(arrIdx())}
                        height={rowHeight(track())}
                        dimmed={trackDimmed(track())}
                        totalBars={totalBars()}
                        beatsPerBar={beatsPerBar()}
                        pixelsPerBeat={props.pixelsPerBeat}
                        selectedClipIds={props.selectedClipIds}
                        selectedPhraseId={props.selectedPhraseId}
                        selectedPhraseLengthBeats={props.session.patterns?.find((phrase) => phrase.id === props.selectedPhraseId)?.length_beats}
                        onMakeClipUnique={props.onMakeClipUnique}
                        phraseUseCount={props.phraseUseCount}
                        clipSnapBars={props.clipSnapBars}
                        clipDragDeltaBars={props.clipDragDeltaBars}
                        clipDragOffsetYPx={props.clipDragLaneMoves?.get(track().id)?.offsetPx ?? null}
                        onSelectClip={props.onSelectClip}
                        onOpenClip={props.onOpenClip}
                        onDropInstrument={(expression) => props.onDropInstrument(track().id, expression)}
                        onDropInstrumentAt={props.onDropInstrumentAt}
                        onDropInstrumentOnClip={props.onDropInstrumentOnClip}
                        onDropEffect={(kind) => props.onDropEffect(track().id, kind)}
                        onDropEffectChain={(json) => props.onDropEffectChain(track().id, json)}
                        onToggleClipMute={props.onToggleClipMute}
                        onToggleClipLoop={props.onToggleClipLoop}
                        onClipContextMenu={props.onClipContextMenu}
                        onLaneContextMenu={props.onLaneContextMenu}
                        onCreateClipAt={props.onCreateClipAt}
                        onClipMoveStart={props.onClipMoveStart}
                        onClipMoveMove={props.onClipMoveMove}
                        onClipMoveEnd={props.onClipMoveEnd}
                        onResizeClip={props.onResizeClip}
                        onResizeClipLeft={props.onResizeClipLeft}
                        onChangeAutomation={(param, pts) => props.onChangeAutomation(track().id, param, pts)}
                        onSetAutomationView={(param) => props.onSetAutomationView(track().id, param)}
                        onDropPattern={props.onDropPattern}
                        playheadBars={
                          props.isPlaying
                            ? props.positionBeats / beatsPerBar()
                            : null
                        }
                        samplePeaks={props.samplePeaks?.(track().id)}
                        clipPeaks={props.clipPeaks}
                        clipWindow={props.clipWindow}
                        clipMaxLengthBars={props.clipMaxLengthBars}
                        clipMinStartBars={props.clipMinStartBars}
                        groupResize={groupResize()}
                        onGroupResizePreview={(clipId, deltaBars) => setGroupResize(deltaBars == null ? null : { clipId, deltaBars })}
                        onOpenUndoStep={props.onOpenUndoStep}
                        onCloseUndoStep={props.onCloseUndoStep}
                      />
                    </>
                  }
                >
                  <GroupHeader
                    track={track()}
                    color={track().color ?? trackColor(arrIdx())}
                    width={TRACK_HEADER_WIDTH}
                    height={COLLAPSED_TRACK_HEIGHT}
                    childCount={childCountOf(track().id)}
                    dimmed={trackDimmed(track())}
                    meterLevel={() => meterLevel(track())}
                    playing={props.isPlaying}
                    selected={props.selectedTrackIds.has(track().id)}
                    onSelect={(additive, toggle) => props.onSelectTrack(track().id, additive, toggle)}
                    onToggleCollapse={() => props.onToggleTrackCollapse(track().id)}
                    onRename={(name) => props.onRenameTrack(track().id, name)}
                    onToggleMute={() => props.onToggleMute(track().id)}
                    onToggleSolo={(exclusive) => props.onToggleSolo(track().id, exclusive)}
                    onChangeVolume={(v) => props.onChangeVolume(track().id, v)}
                    onChangeColor={(c) => props.onChangeTrackColor(track().id, c)}
                    onUngroup={() => props.onUngroup(track().id)}
                    onAddTrack={() => props.onAddTrackToGroup(track().id)}
                    onRemove={() => props.onRemoveTrack(track().id)}
                  />
                  <div
                    class="bg-(--color-panel)/40 border-b border-(--color-border) shrink-0 transition-opacity"
                    classList={{ "opacity-50": trackDimmed(track()) }}
                    style={{
                      width: `${totalBars() * beatsPerBar() * props.pixelsPerBeat}px`,
                      height: `${COLLAPSED_TRACK_HEIGHT}px`,
                      "box-shadow": `inset 0 2px 0 ${track().color ?? trackColor(arrIdx())}33`,
                    }}
                  >
                    {/* A collapsed group shows where its tracks have phrases:
                        one thin row per track. */}
                    <Show when={track().collapsed}>
                      {(() => {
                        const members = () => props.session.tracks.filter((t) => t.group_id === track().id && !t.is_group);
                        const rowHeight = () => Math.max(2, Math.min(6, (COLLAPSED_TRACK_HEIGHT - 8) / Math.max(1, members().length)));
                        const pxPerBar = () => beatsPerBar() * props.pixelsPerBeat;
                        return (
                          <div class="pointer-events-none relative h-full w-full" data-group-overview={track().id} aria-hidden="true">
                            <For each={members()}>
                              {(member, row) => (
                                <For each={member.clips}>
                                  {(clip) => (
                                    <div data-overview-clip class="absolute rounded-[1px]"
                                      style={{
                                        left: `${clip.start_bars * pxPerBar()}px`,
                                        width: `${Math.max(2, clip.length_bars * pxPerBar())}px`,
                                        top: `${4 + row() * (rowHeight() + 1)}px`,
                                        height: `${rowHeight()}px`,
                                        "background-color": member.color ?? track().color ?? trackColor(arrIdx()),
                                        opacity: 0.75,
                                      }} />
                                  )}
                                </For>
                              )}
                            </For>
                          </div>
                        );
                      })()}
                    </Show>
                  </div>
                </Show>
              </div>
            );
          }}
        </For>

        {/* Add track row + below-content empty workspace */}
        <div
          class="relative flex flex-1 min-h-0"
          onDragOver={(e) => onTrackDragOver(e, null)}
          onDrop={onTrackDrop}
        >
          <Show when={(() => { const drop = trackDrop(); return !!drop && "end" in drop; })()}>
            <div class="pointer-events-none absolute inset-x-0 top-0 z-20 h-0.5 bg-(--color-accent)" data-track-drop-line="end" />
          </Show>
          <button
            class="shrink-0 sticky left-0 z-10 bg-(--color-surface) border-r border-(--color-border) flex items-center justify-center text-xs text-(--color-text-muted) hover:text-(--color-text) hover:bg-(--color-panel-hi) cursor-pointer transition-colors"
            style={{ width: `${TRACK_HEADER_WIDTH}px`, height: `${TRACK_HEIGHT}px` }}
            onClick={() => props.onAddTrack()}
            onContextMenu={(e) => {
              e.preventDefault();
              openContextMenu(e, [
                menuItem("Add empty track", () => props.onAddTrack(), { hint: "left-click" }),
                menuItem("Add sample track…", () => props.onAddSampleTrack(), { hint: AUDIO_FORMATS }),
              ]);
            }}
            title="Add track · right-click for sample track" aria-label="Add track"
          >
            <UiIcon name="plus" size={20} />
          </button>
          <div
            class="bg-(--color-bg) shrink-0 relative"
            data-arrangement-empty="true"
            style={{
              width: `${totalBars() * beatsPerBar() * props.pixelsPerBeat}px`,
              "min-height": `${TRACK_HEIGHT}px`,
            }}
          >
            {/* First-run empty-state hint — only shown when the session has
                no tracks. Surfaces the three most useful shortcuts so the
                user doesn't bounce off a blank canvas. */}
            <Show when={props.session.tracks.length === 0}>
              <div class="absolute inset-0 flex items-center pointer-events-none">
                <div class="ml-6 text-xs text-(--color-text-muted) leading-relaxed">
                  <div class="text-(--color-text-dim) mb-1 text-sm">No tracks yet — start here</div>
                  <div class="font-mono text-[11px]">
                    <span class="text-(--color-text)">+ Add track</span> at left ·
                    drop an <span class="text-(--color-text)">audio file</span> on the workspace ·
                    press <span class="text-(--color-text)">?</span> for shortcuts
                  </div>
                </div>
              </div>
            </Show>
          </div>
        </div>

        {/* Loop region band over the lanes (below the ruler, which draws its own bracket) */}
        <Show when={props.loopRegion}>
          {(r) => (
            <div
              class="absolute pointer-events-none border-x"
              data-loop-band
              classList={{
                "bg-(--color-accent)/12 border-(--color-accent)/50": props.loopEnabled,
                "bg-(--color-text-dim)/[0.06] border-(--color-text-dim)/30": !props.loopEnabled,
              }}
              style={{
                left: `${TRACK_HEADER_WIDTH + r()[0] * props.pixelsPerBeat}px`,
                width: `${(r()[1] - r()[0]) * props.pixelsPerBeat}px`,
                top: `${RULER_HEIGHT}px`,
                bottom: 0,
              }}
            />
          )}
        </Show>

        {/* Marker guide lines down through the lanes (the flags live in the ruler) */}
        <For each={props.markers}>
          {(m) => (
            <div
              class="absolute w-px pointer-events-none"
              style={{
                left: `${TRACK_HEADER_WIDTH + m.bar * beatsPerBar() * props.pixelsPerBeat}px`,
                top: `${RULER_HEIGHT}px`,
                bottom: 0,
                "background-color": m.color ?? "var(--color-marker)",
                opacity: 0.3,
              }}
            />
          )}
        </For>

        {/* Playhead line through the lanes, shifted by header width. The ruler
            draws the head above it. */}
        <div
          class="absolute z-20 pointer-events-none"
          data-playhead-overlay
          style={{
            left: `${TRACK_HEADER_WIDTH}px`,
            top: 0,
            bottom: 0,
          }}
        >
          <Playhead
            positionBeats={props.positionBeats}
            pixelsPerBeat={props.pixelsPerBeat}
            smooth={props.isPlaying}
            head={false}
          />
        </div>
        </div>
      </div>
    </section>
  );
}
