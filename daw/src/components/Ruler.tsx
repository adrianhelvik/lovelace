import { For, Show, createSignal, type JSX } from "solid-js";
import type { Marker } from "../types";
import { menuButtons, menuItem, menuSeparator, menuSwatches, openContextMenu } from "../contextMenu";
import { timeRangeLabels } from "../timeEdit";
import { CLIP_COLORS } from "./PianoRoll";

interface Props {
  totalBars: number;
  beatsPerBar: number;
  pixelsPerBeat: number;
  /** `[startBeat, endBeat]` of the loop region, or `null` if none is set. */
  loopRegion: [number, number] | null;
  loopEnabled: boolean;
  /** Named timeline positions to draw flags for. */
  markers: Marker[];
  onSeekBeat: (beat: number) => void;
  /** Drag on the ruler set a new loop region (snapped to whole bars). */
  onSetLoop: (startBeat: number, endBeat: number) => void;
  /** Ripple edits over the current loop region (offered in the ruler's
   *  right-click menu when a region is set). */
  onInsertTime: () => void;
  onDuplicateTime: () => void;
  onDeleteTime: () => void;
  /** Select every clip whose span overlaps the current loop region; offered
   *  in the ruler's right-click menu when a region is set. The handler
   *  decides clip overlap — the ruler just signals intent. */
  onSelectClipsInRegion: () => void;
  /** Add a marker at the given 0-based bar (already snapped to a whole bar). */
  onAddMarker: (bar: number) => void;
  onRenameMarker: (id: number, name: string) => void;
  onDeleteMarker: (id: number) => void;
  /** Marker dragged to a new 0-based bar (snapped to whole bars). */
  onMoveMarker: (id: number, bar: number) => void;
  /** Pick a flag colour (or `undefined` to fall back to the default). */
  onChangeMarkerColor: (id: number, color: string | undefined) => void;
  /** Current playhead position (beats). Used by the marker context menu's
   *  "Move marker to playhead" item — when the user re-aligns a section flag
   *  to where the song is currently sitting. */
  playheadBeats: number;
}

const DRAG_THRESHOLD_PX = 3;
const MARKER_COLOR = "#b886e8";

export default function Ruler(props: Props): JSX.Element {
  const totalBeats = () => props.totalBars * props.beatsPerBar;
  const width = () => totalBeats() * props.pixelsPerBeat;
  const bars = () => Array.from({ length: props.totalBars + 1 }, (_, i) => i);
  const pxPerBar = () => props.beatsPerBar * props.pixelsPerBeat;

  // [startBeat, endBeat] preview while dragging out a loop region.
  const [preview, setPreview] = createSignal<[number, number] | null>(null);
  // Live bar a marker is being dragged to (its id + bar), or null when idle.
  const [markerDrag, setMarkerDrag] = createSignal<{ id: number; bar: number } | null>(null);

  function onMouseDown(e: MouseEvent) {
    if (e.button !== 0) return;
    const el = e.currentTarget as HTMLDivElement;
    const rect = el.getBoundingClientRect();
    const downX = e.clientX - rect.left;
    const downBeat = Math.max(0, downX / props.pixelsPerBeat);
    const bpb = props.beatsPerBar;
    let dragged = false;

    const beatAt = (clientX: number) =>
      Math.max(0, (clientX - rect.left) / props.pixelsPerBeat);

    const snapRegion = (b: number): [number, number] => {
      const aBar = Math.min(Math.floor(downBeat / bpb), Math.floor(b / bpb));
      const bBar = Math.max(Math.ceil(downBeat / bpb), Math.ceil(b / bpb));
      return [aBar * bpb, bBar * bpb];
    };

    const onMove = (ev: MouseEvent) => {
      if (!dragged && Math.abs(ev.clientX - rect.left - downX) > DRAG_THRESHOLD_PX) {
        dragged = true;
      }
      if (dragged) setPreview(snapRegion(beatAt(ev.clientX)));
    };

    const onUp = (ev: MouseEvent) => {
      window.removeEventListener("mousemove", onMove);
      window.removeEventListener("mouseup", onUp);
      setPreview(null);
      if (dragged) {
        const [a, b] = snapRegion(beatAt(ev.clientX));
        if (b > a) props.onSetLoop(a, b);
      } else {
        props.onSeekBeat(downBeat);
      }
    };

    window.addEventListener("mousemove", onMove);
    window.addEventListener("mouseup", onUp);
  }

  function onRulerContextMenu(e: MouseEvent) {
    e.preventDefault();
    const rect = (e.currentTarget as HTMLDivElement).getBoundingClientRect();
    const bar = Math.max(0, Math.round((e.clientX - rect.left) / pxPerBar()));
    const r = props.loopRegion;
    const bpb = props.beatsPerBar;
    const from = r ? Math.max(0, Math.round(r[0] / bpb)) : 0;
    const to = r ? Math.round(r[1] / bpb) : 0;
    const labels = r && to > from ? timeRangeLabels(from, to) : null;
    openContextMenu(e, [
      menuItem(`Add marker at bar ${bar + 1}`, () => props.onAddMarker(bar)),
      menuItem(`Add markers every N bars from bar ${bar + 1}…`, () => {
        const raw = window.prompt(
          `Drop a marker every how many bars (starting at bar ${bar + 1})?`,
          "4",
        );
        if (raw == null) return;
        const n = Math.floor(Number(raw.trim()));
        if (!Number.isFinite(n) || n <= 0) return;
        for (let b = bar; b < props.totalBars; b += n) props.onAddMarker(b);
      }, { hint: "section grid" }),
      menuSeparator,
      menuButtons(
        `Loop from bar ${bar + 1}`,
        [
          { label: "1 bar", title: `loop a 1-bar region starting at bar ${bar + 1}`, onSelect: () => props.onSetLoop(bar * bpb, (bar + 1) * bpb) },
          { label: "2", title: `loop 2 bars (bars ${bar + 1}–${bar + 2})`, onSelect: () => props.onSetLoop(bar * bpb, (bar + 2) * bpb) },
          { label: "4", title: `loop 4 bars (bars ${bar + 1}–${bar + 4})`, onSelect: () => props.onSetLoop(bar * bpb, (bar + 4) * bpb) },
          { label: "8", title: `loop 8 bars (bars ${bar + 1}–${bar + 8})`, onSelect: () => props.onSetLoop(bar * bpb, (bar + 8) * bpb) },
          { label: "16", title: `loop 16 bars (bars ${bar + 1}–${bar + 16})`, onSelect: () => props.onSetLoop(bar * bpb, (bar + 16) * bpb) },
        ],
      ),
      labels && menuSeparator,
      labels && menuItem(`Select clips in bars ${from + 1}–${to}`, () => props.onSelectClipsInRegion()),
      labels && menuItem(labels.insert, () => props.onInsertTime(), { hint: "⌘I" }),
      labels && menuItem(labels.duplicate, () => props.onDuplicateTime(), { hint: "⌘⇧D" }),
      labels && menuItem(labels.delete, () => props.onDeleteTime(), { danger: true, hint: "⌘⇧⌫" }),
    ]);
  }

  function startMarkerDrag(e: PointerEvent, m: Marker) {
    e.stopPropagation();
    if (e.button !== 0) return;
    e.preventDefault();
    const startX = e.clientX;
    let moved = false;
    const target = e.currentTarget as HTMLElement;
    target.setPointerCapture(e.pointerId);
    const move = (ev: PointerEvent) => {
      if (!moved && Math.abs(ev.clientX - startX) > DRAG_THRESHOLD_PX) moved = true;
      if (!moved) return;
      const dxBars = (ev.clientX - startX) / pxPerBar();
      setMarkerDrag({ id: m.id, bar: Math.max(0, Math.round(m.bar + dxBars)) });
    };
    const up = () => {
      target.releasePointerCapture(e.pointerId);
      target.removeEventListener("pointermove", move);
      target.removeEventListener("pointerup", up);
      target.removeEventListener("pointercancel", up);
      const d = markerDrag();
      setMarkerDrag(null);
      if (moved && d && d.bar !== m.bar) props.onMoveMarker(m.id, d.bar);
      else if (!moved) props.onSeekBeat(m.bar * props.beatsPerBar); // a click = seek there
    };
    target.addEventListener("pointermove", move);
    target.addEventListener("pointerup", up);
    target.addEventListener("pointercancel", up);
  }

  /** The first bar **after** marker `m` that another marker (or the end of the
   *  arrangement) sits on — the natural end of the "section" `m` starts. */
  function sectionEndBar(m: Marker): number {
    let end = props.totalBars;
    for (const other of props.markers) {
      if (other.bar > m.bar && other.bar < end) end = other.bar;
    }
    return Math.max(m.bar + 1, end);
  }

  function onMarkerContextMenu(e: MouseEvent, m: Marker) {
    e.preventDefault();
    e.stopPropagation();
    openContextMenu(e, [
      menuItem(`Go to "${m.name}"`, () => props.onSeekBeat(m.bar * props.beatsPerBar)),
      menuItem("Loop this section", () =>
        props.onSetLoop(m.bar * props.beatsPerBar, sectionEndBar(m) * props.beatsPerBar),
      ),
      menuItem("Rename marker…", () => {
        const next = window.prompt("Marker name", m.name);
        if (next != null && next.trim() !== "") props.onRenameMarker(m.id, next.trim());
      }),
      menuItem(
        "Move marker to playhead",
        () => props.onMoveMarker(m.id, Math.max(0, Math.round(props.playheadBeats / props.beatsPerBar))),
        { hint: `bar ${Math.max(0, Math.round(props.playheadBeats / props.beatsPerBar)) + 1}` },
      ),
      menuSwatches("Colour", CLIP_COLORS, m.color, (c) => props.onChangeMarkerColor(m.id, c), {
        clearLabel: "Default colour",
      }),
      menuSeparator,
      menuItem("Delete marker", () => props.onDeleteMarker(m.id), { danger: true }),
    ]);
  }

  /** Effective flag colour: the marker's override, else the shared default. */
  const markerColor = (m: Marker) => m.color ?? MARKER_COLOR;

  const markerBar = (m: Marker) => {
    const d = markerDrag();
    return d && d.id === m.id ? d.bar : m.bar;
  };

  const region = () => preview() ?? props.loopRegion;
  const regionActive = () => (preview() != null ? true : props.loopEnabled);

  // Live mouse-x in ruler space (px from the ruler's left edge), or null
  // when the cursor isn't over the ruler. Drives the hover tooltip below.
  const [hoverX, setHoverX] = createSignal<number | null>(null);
  function onRulerHover(e: MouseEvent) {
    const rect = (e.currentTarget as HTMLDivElement).getBoundingClientRect();
    setHoverX(e.clientX - rect.left);
  }
  /** Format the hover-x as "bar.beat" using the same 1-based bar / 1-based
   *  beat convention as the transport bar's BBT display. Ticks are dropped
   *  to keep the tooltip compact at any zoom. */
  function hoverLabel(): string | null {
    const x = hoverX();
    if (x == null) return null;
    const beats = Math.max(0, x / props.pixelsPerBeat);
    const bar = Math.floor(beats / props.beatsPerBar) + 1;
    const beat = Math.floor(beats - (bar - 1) * props.beatsPerBar) + 1;
    return `${bar}.${beat}`;
  }

  return (
    <div
      class="relative h-8 bg-(--color-bg) border-b border-(--color-border) shrink-0 select-none cursor-text"
      style={{ width: `${width()}px`, "min-width": "100%" }}
      onMouseDown={onMouseDown}
      onMouseMove={onRulerHover}
      onMouseLeave={() => setHoverX(null)}
      onContextMenu={onRulerContextMenu}
      title="click to seek · drag to set loop region · right-click to add a marker"
    >
      <For each={bars()}>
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
      <For each={Array.from({ length: totalBeats() }, (_, i) => i)}>
        {(beat) => (
          <div
            class="absolute bottom-0 h-1.5 w-px bg-(--color-border)"
            classList={{ hidden: beat % props.beatsPerBar === 0 }}
            style={{ left: `${beat * props.pixelsPerBeat}px` }}
          />
        )}
      </For>

      <Show when={region()}>
        {(r) => {
          const lenBeats = () => r()[1] - r()[0];
          const lenLabel = () => {
            const lb = lenBeats();
            if (lb <= 0) return "";
            const bars = Math.floor(lb / props.beatsPerBar);
            const beats = lb - bars * props.beatsPerBar;
            if (Math.abs(beats) < 1e-6) return `${bars}b`;
            const bStr = Number.isInteger(beats) ? `${beats}` : beats.toFixed(2).replace(/\.?0+$/, "");
            return bars === 0 ? `${bStr}♩` : `${bars}b ${bStr}♩`;
          };
          // Only label regions wide enough to fit ~32px (avoids visual noise
          // on a tiny drag-out region).
          const wide = () => (lenBeats() * props.pixelsPerBeat) >= 32;
          return (
            <>
              <div
                class="absolute bottom-0 h-2.5 pointer-events-none border-x-2"
                classList={{
                  "bg-(--color-accent)/40 border-(--color-accent)": regionActive(),
                  "bg-(--color-text-dim)/20 border-(--color-text-dim)": !regionActive(),
                }}
                style={{
                  left: `${r()[0] * props.pixelsPerBeat}px`,
                  width: `${lenBeats() * props.pixelsPerBeat}px`,
                }}
              />
              <Show when={wide()}>
                <span
                  class="absolute bottom-2.5 text-[9px] font-mono leading-none px-1 rounded-sm pointer-events-none tabular"
                  classList={{
                    "text-(--color-accent-bright) bg-(--color-bg)/70": regionActive(),
                    "text-(--color-text-muted) bg-(--color-bg)/70": !regionActive(),
                  }}
                  style={{
                    left: `${r()[0] * props.pixelsPerBeat + 2}px`,
                  }}
                >
                  {lenLabel()}
                </span>
              </Show>
            </>
          );
        }}
      </Show>

      {/* Marker flags */}
      <For each={props.markers}>
        {(m) => (
          <>
            <div
              class="absolute top-0 bottom-0 w-px pointer-events-none"
              style={{ left: `${markerBar(m) * pxPerBar()}px`, "background-color": markerColor(m) }}
            />
            <div
              class="absolute top-0 h-3.5 max-w-[120px] flex items-center pl-1 pr-1.5 text-[9px] leading-none font-medium text-white rounded-br cursor-grab active:cursor-grabbing truncate"
              style={{
                left: `${markerBar(m) * pxPerBar()}px`,
                "background-color": markerColor(m),
              }}
              title={`${m.name} — drag to move · right-click for options`}
              onMouseDown={(e) => e.stopPropagation()}
              onPointerDown={(e) => startMarkerDrag(e, m)}
              onContextMenu={(e) => onMarkerContextMenu(e, m)}
              onDblClick={(e) => {
                e.stopPropagation();
                const next = window.prompt("Marker name", m.name);
                if (next != null && next.trim() !== "") props.onRenameMarker(m.id, next.trim());
              }}
            >
              <span class="truncate">{m.name}</span>
            </div>
          </>
        )}
      </For>
      {/* Hover tooltip — small floating "bar.beat" label that follows the
          cursor. Disabled during a drag-out so it doesn't fight the loop-
          region preview. `pointer-events-none` so it never blocks a click. */}
      <Show when={hoverLabel() != null && preview() == null}>
        <span
          class="absolute top-0 -translate-x-1/2 -translate-y-full mt-[-2px] px-1.5 py-0.5 text-[9px] font-mono tabular bg-(--color-surface) border border-(--color-border-strong) text-(--color-text) rounded shadow-sm pointer-events-none whitespace-nowrap"
          style={{ left: `${hoverX()!}px` }}
        >
          {hoverLabel()}
        </span>
      </Show>
    </div>
  );
}
