import { For, Show, createSignal, type JSX } from "solid-js";
import type { AutoPoint, Track, WavPeaks } from "../types";
import { snapToGrid } from "../snap";
import Clip from "./Clip";
import UiIcon from "./UiIcon";
import AutomationOverlay, { paramRange, type AutoRange } from "./AutomationOverlay";
import { effectDef } from "../effects";

/** Resolve the automation curve a track's `automation_view` key points at:
 *  `"volume"` / `"pan"` (track transforms) or `"fx:<i>:<j>"` (effect `i`'s
 *  param `j`). Returns `null` when the key no longer resolves (e.g. the effect
 *  was removed) — the caller treats that as "no overlay". */
function resolveAutomationLane(
  track: Track,
  key: string,
): { points: AutoPoint[]; staticValue: number; range: AutoRange } | null {
  if (key.startsWith("fx:")) {
    const [, iStr, jStr] = key.split(":");
    const i = Number(iStr);
    const j = Number(jStr);
    const fx = track.effects?.[i];
    if (!fx) return null;
    const def = effectDef(fx.kind);
    const pdef = def?.params[j];
    if (!pdef) return null;
    const fmt = (v: number) =>
      `${pdef.step >= 1 ? v.toFixed(0) : v.toFixed(2)}${pdef.unit ? ` ${pdef.unit}` : ""}`;
    return {
      points: fx.param_automation?.[j] ?? [],
      staticValue: fx.params[j] ?? pdef.default,
      range: { lo: pdef.min, hi: pdef.max, label: `${def?.label ?? fx.kind} · ${pdef.name}`, fmt },
    };
  }
  return {
    points: track.automation?.[key] ?? [],
    staticValue: key === "pan" ? (track.pan ?? 0) : (track.volume ?? 1),
    range: paramRange(key),
  };
}

interface Props {
  track: Track;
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
  /** Authored phrase length used by the empty-lane placement preview. */
  selectedPhraseLengthBeats?: number;
  /** Snap granularity in bars (0 = off). */
  clipSnapBars: number;
  /** Live arrangement move-drag offset (bars), or null when idle. */
  clipDragDeltaBars: number | null;
  /** Live vertical move-drag delta in tracks (negative = up), or null. */
  clipDragDeltaTracks: number | null;
  /** Row pitch in pixels for the cross-track drag math (App's average row
   *  height). */
  rowPitchPx: number;
  onSelectClip: (clipId: number, additive: boolean) => void;
  onOpenClip: (clipId: number) => void;
  onDropInstrument?: (expression: string) => void;
  /** Create a phrase placement from a sound dropped on empty timeline space. */
  onDropInstrumentAt?: (instrument: { id?: number; expression: string }, trackId: number, startBars: number) => void;
  /** Assign a sound dropped directly on an existing clip. */
  onDropInstrumentOnClip?: (instrument: { id?: number; expression: string }, clipId: number) => void;
  onDropEffect?: (kind: string) => void;
  onDropEffectChain?: (json: string) => void;
  onPlacePhrase?: (phraseId: number, trackId: number, startBars: number) => void;
  /** Detach one linked placement into its own phrase variation. */
  onMakeClipUnique?: (clipId: number) => void;
  onToggleClipMute: (clipId: number) => void;
  onToggleClipLoop: (clipId: number) => void;
  onClipContextMenu: (clipId: number, e: MouseEvent) => void;
  /** Right-click on empty lane space — `barsRaw` is the unsnapped click bar. */
  onLaneContextMenu: (trackId: number, barsRaw: number, e: MouseEvent) => void;
  onCreateClipAt: (trackId: number, startBars: number) => void;
  onClipMoveStart: (anchorClipId: number, copy?: boolean) => void;
  onClipMoveMove: (anchorClipId: number, dxBars: number, freeMove: boolean, dyPx: number) => void;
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
  samplePeaks?: WavPeaks;
  /** Per-clip waveform peaks for TRUE audio clips (`clip.audio`), keyed by clip
   *  id. Takes precedence over `samplePeaks` for a clip that carries its own
   *  audio source. */
  clipPeaks?: (clipId: number) => WavPeaks | undefined;
  /** Per-clip retained-source window (fraction 0..1) for trimmed audio clips,
   *  keyed by clip id. Drives the waveform thumbnail's slice. */
  clipWindow?: (clipId: number) => { start: number; end: number } | undefined;
}

export default function TrackLane(props: Props): JSX.Element {
  const [dropActive, setDropActive] = createSignal(false);
  const [hoverBar, setHoverBar] = createSignal<number | null>(null);
  const assetTypes = ["application/x-lovelace-instrument", "application/x-lovelace-effect", "application/x-lovelace-effect-chain", "application/x-lovelace-phrase"];
  const acceptsAsset = (event: DragEvent) => assetTypes.some((type) => event.dataTransfer?.types.includes(type));
  function dropAsset(event: DragEvent) {
    setDropActive(false);
    if (!acceptsAsset(event)) return;
    event.preventDefault(); event.stopPropagation();
    const data = event.dataTransfer!;
    const instrument = data.getData(assetTypes[0]);
    const effect = data.getData(assetTypes[1]);
    const chain = data.getData(assetTypes[2]);
    const phraseId = Number(data.getData(assetTypes[3]));
    if (instrument) {
      if (props.track.locked) return;
      const rect = (event.currentTarget as HTMLElement).getBoundingClientRect();
      const bars = Math.max(0, (event.clientX - rect.left) / (props.beatsPerBar * props.pixelsPerBeat));
      const rawId = data.getData("application/x-lovelace-instrument-id");
      const id = rawId !== "" && Number.isFinite(Number(rawId)) ? Number(rawId) : undefined;
      if (props.onDropInstrumentAt) {
        props.onDropInstrumentAt({ id, expression: instrument }, props.track.id, snapToGrid(bars, props.clipSnapBars));
      } else {
        props.onDropInstrument?.(instrument);
      }
    }
    else if (effect) props.onDropEffect?.(effect);
    else if (chain) props.onDropEffectChain?.(chain);
    else if (phraseId) {
      const rect = (event.currentTarget as HTMLElement).getBoundingClientRect();
      const bars = Math.max(0, (event.clientX - rect.left) / (props.beatsPerBar * props.pixelsPerBeat));
      props.onPlacePhrase?.(phraseId, props.track.id, snapToGrid(bars, props.clipSnapBars));
    }
  }
  const totalBeats = () => props.totalBars * props.beatsPerBar;
  const width = () => totalBeats() * props.pixelsPerBeat;

  function onLanePointerDown(e: PointerEvent) {
    if (e.button !== 0) return;
    if ((e.target as HTMLElement).closest("[data-clip]")) return;
    if (props.track.locked) return; // locked tracks: no new clips from the lane
    e.preventDefault();
    const rect = (e.currentTarget as HTMLDivElement).getBoundingClientRect();
    const x = e.clientX - rect.left;
    const bars = x / (props.beatsPerBar * props.pixelsPerBeat);
    const startBars = Math.max(0, snapToGrid(bars, props.clipSnapBars));
    if (props.selectedPhraseId != null && props.onPlacePhrase) {
      props.onPlacePhrase(props.selectedPhraseId, props.track.id, startBars);
    } else {
      props.onCreateClipAt(props.track.id, startBars);
    }
  }

  function onLaneContextMenu(e: MouseEvent) {
    if ((e.target as HTMLElement).closest("[data-clip]")) return; // the Clip handles it
    const rect = (e.currentTarget as HTMLDivElement).getBoundingClientRect();
    const bars = Math.max(0, (e.clientX - rect.left) / (props.beatsPerBar * props.pixelsPerBeat));
    props.onLaneContextMenu(props.track.id, bars, e);
  }

  return (
    <div
      class="relative border-b border-white/[0.035] bg-(--color-bg) shrink-0 transition-opacity"
      data-track-lane={props.track.id}
      classList={{ "opacity-40": props.dimmed, "ring-1 ring-inset ring-(--color-accent)": dropActive() }}
      style={{ width: `${width()}px`, height: `${props.height}px` }}
      onPointerDown={onLanePointerDown}
      onContextMenu={onLaneContextMenu}
      onDragOver={(event) => { if (acceptsAsset(event)) { event.preventDefault(); event.stopPropagation(); setDropActive(true); } }}
      onDragLeave={(event) => { if (!(event.currentTarget as HTMLElement).contains(event.relatedTarget as Node | null)) setDropActive(false); }}
      onDrop={dropAsset}
      onPointerMove={(event) => {
        if (props.track.locked || props.track.automation_view || (event.target as Element).closest("[data-clip]")) { setHoverBar(null); return; }
        const x = event.clientX - event.currentTarget.getBoundingClientRect().left;
        setHoverBar(Math.max(0, snapToGrid(x / (props.beatsPerBar * props.pixelsPerBeat), props.clipSnapBars)));
      }}
      onPointerLeave={() => setHoverBar(null)}
    >
      <Show when={hoverBar() !== null && !props.track.automation_view}>
        <div
          aria-hidden="true"
          data-phrase-placement-ghost={props.selectedPhraseId != null ? "true" : undefined}
          class="absolute top-2 bottom-2 rounded-md border border-dashed border-white/15 bg-white/[0.025] pointer-events-none flex items-center justify-center text-(--color-text-muted)"
          style={{
            left: `${hoverBar()! * props.beatsPerBar * props.pixelsPerBeat}px`,
            width: `${props.selectedPhraseId != null && (props.selectedPhraseLengthBeats ?? 0) > 0 ? props.selectedPhraseLengthBeats! * props.pixelsPerBeat : props.beatsPerBar * props.pixelsPerBeat}px`,
          }}
        >
          <UiIcon name={props.selectedPhraseId != null ? "pattern" : "plus"} size={16} />
        </div>
      </Show>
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
            class="absolute top-0 bottom-0 w-px bg-white/[0.025] pointer-events-none"
            style={{ left: `${beat * props.pixelsPerBeat}px` }}
          />
        )}
      </For>
      <Show when={props.track.automation_view}>
        {(viewKey) => {
          const lane = () => resolveAutomationLane(props.track, viewKey());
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
                beatsPerBar={props.beatsPerBar}
                pixelsPerBeat={props.pixelsPerBeat}
                trackHeight={props.height}
                trackColor={props.trackColor}
                selected={props.selectedClipIds.has(clip.id)}
                phraseSibling={props.selectedPhraseId != null && clip.pattern_id === props.selectedPhraseId}
                locked={!!props.track.locked || !!clip.locked}
                snapBars={props.clipSnapBars}
                dragDeltaBars={props.clipDragDeltaBars}
                dragDeltaTracks={props.clipDragDeltaTracks}
                rowPitchPx={props.rowPitchPx}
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
