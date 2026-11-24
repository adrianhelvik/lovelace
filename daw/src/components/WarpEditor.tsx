import { For, Show, createMemo, createResource, createSignal } from "solid-js";
import { analyzeBeats, type BeatAnalysis } from "../clipTempo";
import { readAudioPeaks } from "../project";
import type { AudioPeaks } from "../types";
import { clipTimeMap, followSecondsAt, parseSampleEdit, samplePath, setSampleFollow, type FollowEdit } from "../warp";
import { addWarpMarker, hitBeats, moveWarpMarker, removeWarpMarker, resetWarpMarkers, snapBeat } from "../warpMarkers";
import UiIcon from "./UiIcon";

export interface WarpEditorProps {
  /** The clip's audio, a `follow(…)` around its file. */
  audio: string;
  title?: string;
  songBpm: number;
  beatsPerBar: number;
  /** Receives the rewritten audio after every edit. */
  onChange: (nextAudio: string) => void;
  onBeginEdit?: () => void;
  onOpenUndoStep?: () => void;
  onCloseUndoStep?: () => void;
  onClose?: () => void;
  /** Opens the vocal editor on the same clip. */
  onEditVocal?: () => void;
  /** The backend reads. A page without the backend passes its own. */
  analyze?: (path: string) => Promise<BeatAnalysis | null>;
  peaksOf?: (path: string, buckets: number) => Promise<AudioPeaks | null>;
}

const WIDTH = 1000;
const HEIGHT = 160;
const RULER = 18;
const PEAK_BUCKETS = 2000;
/** A hit weaker than this is not drawn. */
const SHOWN_HIT = 0.1;
/** Arrow keys move a marker to the next 16th note, Shift to the next 64th. */
const GRID = 0.25;

/** The waveform of an audio clip that follows the tempo, on the song's
 *  grid, with its hits and its warp markers. Double-click a hit to add a
 *  marker there. Drag a marker to pull its audio onto another beat. */
export default function WarpEditor(props: WarpEditorProps) {
  const path = createMemo(() => samplePath(props.audio));
  // eslint-disable-next-line solid/reactivity -- createResource calls the fetcher untracked, each time the path changes
  const [analysis] = createResource(path, (p) => (props.analyze ?? analyzeBeats)(p));
  // eslint-disable-next-line solid/reactivity -- createResource calls the fetcher untracked, each time the path changes
  const [peaks] = createResource(path, (p) => (props.peaksOf ?? readAudioPeaks)(p, PEAK_BUCKETS));
  const edit = createMemo(() => parseSampleEdit(props.audio));
  const follow = createMemo(() => edit()?.follow ?? null);
  const offset = createMemo(() => Math.max(0, edit()?.trimStart ?? 0));
  const takeSeconds = createMemo(() => analysis()?.duration_seconds ?? 0);
  /** How many beats the clip lasts, at least one bar. */
  const lengthBeats = createMemo(() => {
    const map = takeSeconds() > 0 ? clipTimeMap(props.audio, takeSeconds(), props.songBpm) : null;
    const beats = map ? (map.length * props.songBpm) / 60 : 0;
    return Math.max(props.beatsPerBar, beats);
  });
  const xOf = (beat: number) => (beat / lengthBeats()) * WIDTH;
  const [selected, setSelected] = createSignal<number | null>(null);
  let svg: SVGSVGElement | undefined;

  const write = (next: FollowEdit) => props.onChange(setSampleFollow(props.audio, next));
  const beatAtPointer = (clientX: number) => {
    const box = svg!.getBoundingClientRect();
    return ((clientX - box.left) / Math.max(1, box.width)) * lengthBeats();
  };

  /** The outline of the waveform: for each column, the peak of the audio
   *  that plays on that column's beat. */
  const wave = createMemo(() => {
    const f = follow();
    const p = peaks();
    const take = takeSeconds();
    if (!f || !p || !(take > 0)) return "";
    const columns = 500;
    const mid = RULER + (HEIGHT - RULER) / 2;
    const half = (HEIGHT - RULER) / 2 - 4;
    let d = "";
    for (let c = 0; c < columns; c++) {
      const beat = ((c + 0.5) / columns) * lengthBeats();
      const seconds = offset() + followSecondsAt(f, beat);
      if (seconds < 0 || seconds >= take) continue;
      const peak = p.left[Math.min(p.left.length - 1, Math.floor((seconds / take) * p.left.length))] ?? 0;
      const x = ((c + 0.5) / columns) * WIDTH;
      d += `M${x.toFixed(1)} ${(mid - peak * half).toFixed(1)}V${(mid + peak * half).toFixed(1)}`;
    }
    return d;
  });

  const hits = createMemo(() => {
    const f = follow();
    const found = analysis()?.hits ?? [];
    if (!f) return [];
    const shown = found.filter((h) => h.strength >= SHOWN_HIT);
    const beats = hitBeats(f, shown.map((h) => h.seconds), offset());
    return shown.flatMap((h, i) => {
      const beat = beats[i];
      return beat === undefined ? [] : [{ seconds: h.seconds - offset(), beat }];
    }).filter((h) => h.seconds >= 0 && h.beat >= 0 && h.beat <= lengthBeats());
  });

  const gridLines = createMemo(() => Array.from({ length: Math.floor(lengthBeats()) + 1 }, (_, beat) => beat));

  function addAt(seconds: number) {
    const f = follow();
    if (!f) return;
    props.onBeginEdit?.();
    const next = addWarpMarker(f, Math.round(seconds * 1000) / 1000);
    write(next);
    setSelected(next.markers.findIndex((m) => Math.abs(m.at - Math.round(seconds * 1000) / 1000) < 1e-9));
  }

  function remove(index: number) {
    const f = follow();
    if (!f) return;
    props.onBeginEdit?.();
    write(removeWarpMarker(f, index));
    setSelected(null);
  }

  function startDrag(index: number, event: PointerEvent) {
    event.preventDefault();
    event.stopPropagation();
    setSelected(index);
    (event.currentTarget as Element).setPointerCapture?.(event.pointerId);
    props.onOpenUndoStep?.();
    const move = (e: PointerEvent) => {
      const f = follow();
      if (!f) return;
      const raw = beatAtPointer(e.clientX);
      write(moveWarpMarker(f, index, e.altKey ? raw : snapBeat(raw, GRID)));
    };
    const up = () => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
      props.onCloseUndoStep?.();
    };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
  }

  function onMarkerKey(index: number, event: KeyboardEvent) {
    const f = follow();
    const m = f?.markers[index];
    if (!f || !m) return;
    const step = event.shiftKey ? GRID / 4 : GRID;
    if (event.key === "ArrowLeft" || event.key === "ArrowRight") {
      event.preventDefault();
      props.onBeginEdit?.();
      // The next line of the grid in that direction.
      const target = event.key === "ArrowLeft" ? Math.ceil(m.beat / step - 1e-6) * step - step : Math.floor(m.beat / step + 1e-6) * step + step;
      write(moveWarpMarker(f, index, target));
    } else if (event.key === "Delete" || event.key === "Backspace") {
      event.preventDefault();
      remove(index);
    }
  }

  return (
    <div class="absolute inset-0 z-50 flex flex-col bg-(--color-bg)" role="dialog" aria-label="Warp markers">
      <header class="flex h-9 shrink-0 items-center gap-2 border-b border-(--color-border-strong) bg-(--color-surface) px-3">
        <UiIcon name="audio" size={15} class="text-(--color-accent-bright)" />
        <h2 class="truncate text-sm font-semibold">{props.title ?? "Audio"}</h2>
        <Show when={follow()}>
          {(f) => <span class="font-mono text-[11px] text-(--color-text-muted)">Clip tempo {Math.round(f().tempo * 100) / 100} BPM</span>}
        </Show>
        <div class="ml-auto flex items-center gap-1">
          <button
            class="rounded px-2 py-0.5 text-[11px]"
            disabled={(follow()?.markers.length ?? 0) === 0}
            onClick={() => {
              const f = follow();
              if (!f) return;
              props.onBeginEdit?.();
              write(resetWarpMarkers(f));
              setSelected(null);
            }}
          >
            Reset markers
          </button>
          <Show when={props.onEditVocal}>
            <button class="rounded px-2 py-0.5 text-[11px]" onClick={() => props.onEditVocal?.()}>Edit vocal</button>
          </Show>
          <button class="icon-button" aria-label="Close warp markers" title="Close · Esc" onClick={() => props.onClose?.()}><UiIcon name="close" size={15} /></button>
        </div>
      </header>
      <p class="px-3 py-1 text-[11px] text-(--color-text-muted)">
        Double-click a hit to add a warp marker. Drag a marker onto the beat. Alt drags off the grid.
      </p>
      <div class="relative min-h-0 flex-1 px-3 pb-3">
        <Show when={follow()} fallback={<p class="text-sm">This clip plays as recorded. Turn on Follow tempo in the clip menu to place warp markers.</p>}>
          <div class="flex h-full flex-col">
          <div class="relative h-4 shrink-0 font-mono text-[10px] text-(--color-text-muted)" aria-hidden="true">
            <For each={gridLines().filter((b) => b % props.beatsPerBar === 0 && b < lengthBeats())}>
              {(beat) => <span class="absolute pl-1" style={{ left: `${(beat / lengthBeats()) * 100}%` }}>{beat / props.beatsPerBar + 1}</span>}
            </For>
          </div>
          <svg
            ref={svg}
            class="min-h-0 w-full flex-1 select-none rounded border border-(--color-border) bg-(--color-surface)"
            viewBox={`0 0 ${WIDTH} ${HEIGHT}`}
            preserveAspectRatio="none"
            data-warp-editor
            onDblClick={(e) => {
              const f = follow();
              if (!f) return;
              const beat = beatAtPointer(e.clientX);
              // A double-click near a hit adds the marker on the hit.
              const near = hits().reduce<{ seconds: number; beat: number } | null>((best, h) => (Math.abs(h.beat - beat) < Math.abs((best?.beat ?? Infinity) - beat) ? h : best), null);
              const tolerance = (lengthBeats() / WIDTH) * 8;
              addAt(near && Math.abs(near.beat - beat) <= tolerance ? near.seconds : followSecondsAt(f, beat));
            }}
          >
            <For each={gridLines()}>
              {(beat) => (
                <line
                  x1={xOf(beat)} x2={xOf(beat)} y1={beat % props.beatsPerBar === 0 ? 0 : RULER} y2={HEIGHT}
                  stroke={beat % props.beatsPerBar === 0 ? "var(--color-text-muted)" : "var(--color-border-strong)"}
                  stroke-width={beat % props.beatsPerBar === 0 ? 1.5 : 1}
                  vector-effect="non-scaling-stroke"
                  data-grid-beat={beat}
                />
              )}
            </For>
            <path d={wave()} stroke="var(--color-accent)" stroke-width="1" vector-effect="non-scaling-stroke" fill="none" data-warp-waveform />
            <For each={hits()}>
              {(hit) => (
                <line
                  x1={xOf(hit.beat)} x2={xOf(hit.beat)} y1={RULER} y2={HEIGHT}
                  stroke="var(--color-text-muted)" stroke-dasharray="2 3" stroke-width="1" vector-effect="non-scaling-stroke"
                  data-hit-beat={hit.beat}
                >
                  <title>Hit at {hit.seconds.toFixed(3)} s</title>
                </line>
              )}
            </For>
            <For each={follow()?.markers ?? []}>
              {(marker, index) => (
                <g
                  role="slider"
                  tabIndex={0}
                  aria-label={`Warp marker at ${marker.at.toFixed(3)} s`}
                  aria-valuenow={marker.beat}
                  aria-valuetext={`beat ${marker.beat}`}
                  data-warp-marker={index()}
                  class="cursor-ew-resize outline-none"
                  onPointerDown={(e) => startDrag(index(), e)}
                  onDblClick={(e) => { e.stopPropagation(); remove(index()); }}
                  onKeyDown={(e) => onMarkerKey(index(), e)}
                  onFocus={() => setSelected(index())}
                >
                  <line x1={xOf(marker.beat)} x2={xOf(marker.beat)} y1={0} y2={HEIGHT} stroke="var(--color-accent-bright)" stroke-width={selected() === index() ? 3 : 2} vector-effect="non-scaling-stroke" />
                  <rect x={xOf(marker.beat) - 6} y={0} width={12} height={RULER} fill="var(--color-accent-bright)" />
                </g>
              )}
            </For>
          </svg>
          </div>
        </Show>
      </div>
    </div>
  );
}
