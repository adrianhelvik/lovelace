import { For, Show, createMemo, createSignal, type JSX } from "solid-js";
import type { AutoPoint, Track, AudioPeaks } from "../types";
import { snapToGrid } from "../snap";
import Clip from "./Clip";
import AutomationOverlay from "./AutomationOverlay";
import { resolveAutomationLane } from "../automationLane";
import { PRESET_NAME_MIME } from "../presets";

interface Props {
  track: Track;
  /** The text of the track's one sound, for a curve on an effect inside it. */
  soundExpression?: string;
  trackColor: string;
  height: number;
  /** When true, the lane is faded — the track won't be heard (muted, or its
   *  folder is muted, or something else is soloed and this isn't). */
  dimmed?: boolean;
  totalBars: number;
  beatsPerBar: number;
  pixelsPerBeat: number;
  selectedClipIds: ReadonlySet<number>;
  selectedPhraseId?: number | null;
  /** Resolve how many song placements share a phrase's notes. */
  phraseUseCount?: (phraseId: number) => number;
  /** Authored phrase length used by the empty-lane placement preview. */
  selectedPhraseLengthBeats?: number;
  /** Snap granularity in bars (0 = off). */
  clipSnapBars: number;
  /** Live arrangement move-drag offset (bars), or null when idle. */
  clipDragDeltaBars: number | null;
  /** Live vertical offset (px) from this lane to the lane its dragged clips
   *  land on, or null when idle. */
  clipDragOffsetYPx: number | null;
  onSelectClip: (clipId: number, additive: boolean) => void;
  onOpenClip: (clipId: number) => void;
  onDropInstrument?: (expression: string) => void;
  /** Create a phrase placement from a sound dropped on empty timeline space. */
  onDropInstrumentAt?: (instrument: { expression: string; name?: string }, trackId: number, startBars: number) => void;
  /** Assign a sound dropped directly on an existing clip. */
  onDropInstrumentOnClip?: (instrument: { expression: string; name?: string }, clipId: number) => void;
  onDropEffect?: (kind: string) => void;
  onDropEffectChain?: (json: string) => void;
  /** Detach one linked placement into its own phrase variation. */
  onMakeClipUnique?: (clipId: number) => void;
  onToggleClipMute: (clipId: number) => void;
  onToggleClipLoop: (clipId: number) => void;
  onClipContextMenu: (clipId: number, e: MouseEvent) => void;
  /** Right-click on empty lane space — `barsRaw` is the unsnapped click bar. */
  onLaneContextMenu: (trackId: number, barsRaw: number, e: MouseEvent) => void;
  /** Double-click on empty lane space. */
  onCreateClipAt: (trackId: number, startBars: number) => void;
  onClipMoveStart: (anchorClipId: number, copy?: boolean) => void;
  onClipMoveMove: (anchorClipId: number, dxBars: number, freeMove: boolean, clientY: number) => void;
  onClipMoveEnd: () => void;
  onResizeClip: (clipId: number, newLengthBars: number) => void;
  /** Commit a new clip start (left-edge resize: trims/extends from the left). */
  onResizeClipLeft: (clipId: number, newStartBars: number) => void;
  /** Replace a parameter's automation curve (empty array clears it). */
  onChangeAutomation: (param: string, points: AutoPoint[]) => void;
  /** Show / hide an automation curve overlay on this lane (`undefined` hides). */
  onSetAutomationView: (param: string | undefined) => void;
  /** Browser sidebar dropped a pattern on a clip — forwards to App. */
  onDropPattern: (clipId: number, patternJson: string) => void;
  /** Current playhead position in bars; clips whose bar range straddles this
   *  value light up with an accent ring while playing. `null` hides the
   *  highlight (transport stopped). */
  playheadBars: number | null;
  /** Optional peak envelope for this track's sample (when its instrument is
   *  a `file("…")` chain). When set, every clip on this lane renders its
   *  body as a waveform thumbnail instead of MIDI-note rectangles. */
  samplePeaks?: AudioPeaks;
  /** Per-clip waveform peaks for TRUE audio clips (`clip.audio`), keyed by clip
   *  id. Takes precedence over `samplePeaks` for a clip that carries its own
   *  audio source. */
  clipPeaks?: (clipId: number) => AudioPeaks | undefined;
  /** Per-clip retained-source window (fraction 0..1) for trimmed audio clips,
   *  keyed by clip id. Drives the waveform thumbnail's slice. */
  clipWindow?: (clipId: number) => { start: number; end: number } | undefined;
  /** Per-clip longest right-edge resize (bars): an audio clip's remaining
   *  source. Undefined means no limit. */
  clipMaxLengthBars?: (clipId: number) => number | undefined;
  /** Per-clip earliest left-edge trim (bars): an audio clip's source start.
   *  Undefined means bar 0. */
  clipMinStartBars?: (clipId: number) => number | undefined;
  /** Length change (bars) of a live group resize, or null when none is live.
   *  Selected note clips other than the dragged one preview it. */
  groupResize?: { clipId: number; deltaBars: number } | null;
  onGroupResizePreview?: (clipId: number, deltaBars: number | null) => void;
  /** One undo step per clip resize gesture. */
  onOpenUndoStep?: () => void;
  onCloseUndoStep?: () => void;
}

export default function TrackLane(props: Props): JSX.Element {
  const [dropActive, setDropActive] = createSignal(false);
  const assetTypes = ["application/x-lovelace-instrument", "application/x-lovelace-effect", "application/x-lovelace-effect-chain"] as const;
  const acceptsAsset = (event: DragEvent) => assetTypes.some((type) => event.dataTransfer?.types.includes(type));
  function dropAsset(event: DragEvent) {
    setDropActive(false);
    if (!acceptsAsset(event)) return;
    event.preventDefault(); event.stopPropagation();
    const data = event.dataTransfer!;
    const instrument = data.getData(assetTypes[0]);
    const effect = data.getData(assetTypes[1]);
    const chain = data.getData(assetTypes[2]);
    if (instrument) {
      if (props.track.locked) return;
      const rect = (event.currentTarget as HTMLElement).getBoundingClientRect();
      const bars = Math.max(0, (event.clientX - rect.left) / (props.beatsPerBar * props.pixelsPerBeat));
      const name = data.getData(PRESET_NAME_MIME) || undefined;
      if (props.onDropInstrumentAt) {
        props.onDropInstrumentAt({ expression: instrument, name }, props.track.id, snapToGrid(bars, props.clipSnapBars));
      } else {
        props.onDropInstrument?.(instrument);
      }
    }
    else if (effect) props.onDropEffect?.(effect);
    else if (chain) props.onDropEffectChain?.(chain);
  }
  const totalBeats = () => props.totalBars * props.beatsPerBar;
  const width = () => totalBeats() * props.pixelsPerBeat;

  function onLaneContextMenu(e: MouseEvent) {
    if ((e.target as HTMLElement).closest("[data-clip]")) return; // the Clip handles it
    const rect = (e.currentTarget as HTMLDivElement).getBoundingClientRect();
    const bars = Math.max(0, (e.clientX - rect.left) / (props.beatsPerBar * props.pixelsPerBeat));
    props.onLaneContextMenu(props.track.id, bars, e);
  }

  /** A double-click on empty space makes a clip in the grid cell under the
   *  pointer. A single click makes nothing, so a click never leaves a stray
   *  clip behind. */
  function onLaneDoubleClick(e: MouseEvent) {
    if (e.button !== 0 || props.track.locked || props.track.automation_view) return;
    if ((e.target as HTMLElement).closest("[data-clip]")) return;
    const rect = (e.currentTarget as HTMLDivElement).getBoundingClientRect();
    const bars = Math.max(0, (e.clientX - rect.left) / (props.beatsPerBar * props.pixelsPerBeat));
    const snap = props.clipSnapBars;
    props.onCreateClipAt(props.track.id, snap > 0 ? Math.floor(bars / snap + 1e-9) * snap : bars);
  }

  /** One pitch scale for every clip of the track. */
  const pitchRange = createMemo(() => {
    const pitches = props.track.clips.flatMap((clip) => clip.notes.map((note) => note.pitch));
    return pitches.length === 0 ? undefined : { min: Math.min(...pitches), max: Math.max(...pitches) };
  });

  return (
    <div
      class="relative border-b border-(--color-border)/50 bg-(--color-bg) shrink-0 transition-opacity"
      data-track-lane={props.track.id}
      data-automation-active={props.track.automation_view ? "true" : undefined}
      classList={{ "opacity-40": props.dimmed, "ring-1 ring-inset ring-(--color-accent)": dropActive() }}
      style={{ width: `${width()}px`, height: `${props.height}px`, isolation: "isolate", overflow: "hidden" }}
      onContextMenu={onLaneContextMenu}
      onDblClick={onLaneDoubleClick}
      onDragOver={(event) => { if (acceptsAsset(event)) { event.preventDefault(); event.stopPropagation(); setDropActive(true); } }}
      onDragLeave={(event) => { if (!(event.currentTarget as HTMLElement).contains(event.relatedTarget as Node | null)) setDropActive(false); }}
      onDrop={dropAsset}
    >
      {/* Bar grid */}
      <For each={Array.from({ length: props.totalBars }, (_, i) => i + 1)}>
        {(bar) => (
          <div
            class="absolute top-0 bottom-0 w-px bg-(--color-border) pointer-events-none"
            style={{ left: `${bar * props.beatsPerBar * props.pixelsPerBeat}px` }}
          />
        )}
      </For>
      {/* Beat sub-grid */}
      <For
        each={Array.from(
          { length: totalBeats() },
          (_, i) => i,
        ).filter((b) => b % props.beatsPerBar !== 0)}
      >
        {(beat) => (
          <div
            class="absolute top-0 bottom-0 w-px bg-(--color-border)/35 pointer-events-none"
            style={{ left: `${beat * props.pixelsPerBeat}px` }}
          />
        )}
      </For>
      <Show when={props.track.automation_view}>
        {(viewKey) => {
          const lane = () => resolveAutomationLane(props.track, viewKey(), props.soundExpression);
          return (
            <Show when={lane()}>
              {(l) => (
                <AutomationOverlay
                  range={l().range}
                  points={l().points}
                  staticValue={l().staticValue}
                  songBeats={props.totalBars * props.beatsPerBar}
                  pixelsPerBeat={props.pixelsPerBeat}
                  height={props.height}
                  trackColor={props.trackColor}
                  onChange={(pts) => props.onChangeAutomation(viewKey(), pts)}
                  onClose={() => props.onSetAutomationView(undefined)}
                  snapBeats={props.clipSnapBars * props.beatsPerBar}
                  beatsPerBar={props.beatsPerBar}
                />
              )}
            </Show>
          );
        }}
      </Show>
      <For each={props.track.clips}>
        {(clip) => {
          const live = () => {
            const p = props.playheadBars;
            if (p == null) return false;
            return p >= clip.start_bars && p < clip.start_bars + clip.length_bars;
          };
          return (
            <div data-clip>
              <Clip
                clip={clip}
                pitchRange={pitchRange()}
                beatsPerBar={props.beatsPerBar}
                pixelsPerBeat={props.pixelsPerBeat}
                trackHeight={props.height}
                trackColor={props.trackColor}
                selected={props.selectedClipIds.has(clip.id)}
                phraseSibling={props.selectedPhraseId != null && clip.pattern_id === props.selectedPhraseId}
                phraseUseCount={clip.pattern_id == null ? undefined : props.phraseUseCount?.(clip.pattern_id)}
                locked={!!props.track.locked || !!clip.locked}
                snapBars={props.clipSnapBars}
                dragDeltaBars={props.clipDragDeltaBars}
                dragOffsetYPx={props.clipDragOffsetYPx}
                maxLengthBars={props.clipMaxLengthBars?.(clip.id)}
                minStartBars={props.clipMinStartBars?.(clip.id)}
                groupResizeDeltaBars={(() => {
                  const live = props.groupResize;
                  return live && live.clipId !== clip.id && !clip.audio && props.selectedClipIds.has(clip.id) ? live.deltaBars : null;
                })()}
                onResizePreview={(deltaBars) => props.onGroupResizePreview?.(clip.id, deltaBars)}
                onOpenUndoStep={props.onOpenUndoStep}
                onCloseUndoStep={props.onCloseUndoStep}
                live={live()}
                onSelect={(additive) => props.onSelectClip(clip.id, additive)}
                onOpen={() => props.onOpenClip(clip.id)}
                onToggleMute={() => props.onToggleClipMute(clip.id)}
                onToggleLoop={() => props.onToggleClipLoop(clip.id)}
                onMakeUnique={props.onMakeClipUnique ? () => props.onMakeClipUnique?.(clip.id) : undefined}
                onContextMenu={(e) => props.onClipContextMenu(clip.id, e)}
                onMoveStart={props.onClipMoveStart}
                onMoveMove={props.onClipMoveMove}
                onMoveEnd={props.onClipMoveEnd}
                onResize={props.onResizeClip}
                onResizeLeft={props.onResizeClipLeft}
                onDropPattern={props.onDropPattern}
                onDropInstrument={props.onDropInstrumentOnClip ? (instrument) => props.onDropInstrumentOnClip?.(instrument, clip.id) : undefined}
                samplePeaks={clip.audio ? props.clipPeaks?.(clip.id) : props.samplePeaks}
                sampleWindow={clip.audio ? props.clipWindow?.(clip.id) : undefined}
              />
            </div>
          );
        }}
      </For>
    </div>
  );
}
