import { For, Show, createSignal, type JSX } from "solid-js";
import { RULER_DRAG_PX, loopBarsBetween } from "../rulerGesture";
import { loopLabel } from "../loopBars";
import type { Marker, Section, TempoChange } from "../types";
import { menuButtons, menuItem, menuSeparator, menuSwatches, openContextMenu } from "../contextMenu";
import { timeRangeLabels } from "../timeEdit";
import { CLIP_COLORS } from "./PianoRoll";
import { enterNumber, enterText } from "../choiceDialog";
import { snapToGrid } from "../snap";
import { barAt } from "../barPosition";
import Playhead from "./Playhead";
import { asHandler } from "../asHandler";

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
  /** Clip grid in bars (0 = off). A click seeks to it, Alt-click seeks to the
   *  exact point. */
  snapBars: number;
  /** Drag on the ruler set a new loop region, its ends on the snap grid. */
  onSetLoop: (startBeat: number, endBeat: number) => void;
  /** A double-click on the ruler clears the bar selection. */
  onClearLoop?: () => void;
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
  /** Animate the playhead head between position updates (while playing). */
  playheadSmooth: boolean;
  /** Mid-song tempo / time changes (Tier 2.1), drawn as flags along the ruler's
   *  bottom. The static base tempo lives at bar 0 (`baseBpm`/`baseTimeSig`). */
  tempoChanges: TempoChange[];
  baseBpm: number;
  /** Add / replace a tempo change at a 0-based bar (>0). `timeSig` undefined ⇒
   *  the meter carries on. */
  onAddTempoChange: (bar: number, bpm: number, timeSig: [number, number] | undefined) => void;
  /** Edit the bpm / time-sig of the change at `bar`. */
  onEditTempoChange: (bar: number, bpm: number, timeSig: [number, number] | undefined) => void;
  onDeleteTempoChange: (bar: number) => void;
  onMoveTempoChange: (oldBar: number, newBar: number) => void;
  /** Authored sections (Tier 2.2), drawn as faint named bands. Read-only here;
   *  editing happens in the Sections panel. */
  sections: Section[];
  /** Open the Sections panel (clicking a section band). */
  onOpenSections: () => void;
}

/** Parse a `"n/d"` time-signature string → `[n, d]`, or `undefined` if blank /
 *  malformed. Empty input means "keep the current meter". */
function parseTimeSig(s: string): [number, number] | undefined {
  const t = s.trim();
  if (t === "") return undefined;
  const m = /^(\d+)\s*\/\s*(\d+)$/.exec(t);
  if (!m) return undefined;
  const n = Number(m[1]);
  const d = Number(m[2]);
  if (n >= 1 && n <= 64 && [1, 2, 4, 8, 16, 32].includes(d)) return [n, d];
  return undefined;
}

const DRAG_THRESHOLD_PX = RULER_DRAG_PX;
const MARKER_COLOR = "var(--color-marker)";
const TEMPO_COLOR = "var(--color-tempo)";

/** Format a BPM compactly: integers as-is, fractions to ≤2 dp without trailing
 *  zeros (so 120 → "120", 128.5 → "128.5"). */
function formatBpm(bpm: number): string {
  return Number.isInteger(bpm) ? String(bpm) : bpm.toFixed(2).replace(/\.?0+$/, "");
}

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
    // ⌘-click clears the selected bars, as a double-click does.
    if (e.metaKey && props.onClearLoop) {
      e.preventDefault();
      props.onClearLoop();
      return;
    }
    const el = e.currentTarget as HTMLDivElement;
    const rect = el.getBoundingClientRect();
    const downX = e.clientX - rect.left;
    const downBeat = Math.max(0, downX / props.pixelsPerBeat);
    const bpb = props.beatsPerBar;
    let dragged = false;

    const beatAt = (clientX: number) =>
      Math.max(0, (clientX - rect.left) / props.pixelsPerBeat);

    const snapRegion = (b: number): [number, number] => {
      const [aBar, bBar] = loopBarsBetween(downBeat / bpb, b / bpb, props.snapBars);
      return [aBar * bpb, bBar * bpb];
    };

    const onMove = (ev: MouseEvent) => {
      if (!dragged && Math.abs(ev.clientX - rect.left - downX) > DRAG_THRESHOLD_PX) {
        dragged = true;
      }
      if (dragged) setPreview(snapRegion(beatAt(ev.clientX)));
    };

    const stop = () => {
      window.removeEventListener("mousemove", onMove);
      window.removeEventListener("mouseup", onUp);
      window.removeEventListener("pointercancel", onCancel);
      setPreview(null);
    };
    /** Escape ends the drag and keeps the loop as it was. */
    const onCancel = () => stop();
    const onUp = (ev: MouseEvent) => {
      stop();
      if (dragged) {
        const [a, b] = snapRegion(beatAt(ev.clientX));
        if (b > a) props.onSetLoop(a, b);
      } else {
        props.onSeekBeat(ev.altKey || props.snapBars <= 0 ? downBeat : snapToGrid(downBeat / bpb, props.snapBars) * bpb);
      }
    };

    window.addEventListener("mousemove", onMove);
    window.addEventListener("mouseup", onUp);
    window.addEventListener("pointercancel", onCancel);
  }

  function onRulerContextMenu(e: MouseEvent) {
    e.preventDefault();
    const rect = (e.currentTarget as HTMLDivElement).getBoundingClientRect();
    const bar = barAt((e.clientX - rect.left) / pxPerBar());
    const r = props.loopRegion;
    const bpb = props.beatsPerBar;
    const from = r ? Math.max(0, Math.round(r[0] / bpb)) : 0;
    const to = r ? Math.round(r[1] / bpb) : 0;
    const labels = r && to > from ? timeRangeLabels(from, to) : null;
    async function addRepeatingMarkers() {
      const value = await enterNumber({ title: "Add repeating markers", label: `Bars between markers (starting at bar ${bar + 1})`, value: 4, min: 1, step: 1, submitLabel: "Add markers" });
      if (value == null) return;
      const n = Math.floor(value);
      for (let b = bar; b < props.totalBars; b += n) props.onAddMarker(b);
    }
    async function addTempoChange() {
      const bpm = await enterNumber({ title: `Tempo from bar ${bar + 1}`, label: "BPM", value: Math.round(props.baseBpm), min: 20, max: 300, step: .1, submitLabel: "Continue" });
      if (bpm == null) return;
      const tsRaw = await enterText({ title: `Meter from bar ${bar + 1}`, label: "Time signature (empty keeps current)", value: "", placeholder: "3/4", submitLabel: "Add tempo change" });
      if (tsRaw == null) return;
      props.onAddTempoChange(bar, bpm, parseTimeSig(tsRaw));
    }
    openContextMenu(e, [
      menuItem(`Add marker at bar ${bar + 1}`, () => props.onAddMarker(bar)),
      menuItem(`Add markers every N bars from bar ${bar + 1}…`, asHandler(addRepeatingMarkers), { hint: "section grid" }),
      bar > 0 && menuItem(`Add tempo change at bar ${bar + 1}…`, asHandler(addTempoChange), { hint: "♩ tempo map" }),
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

  /** Ask for a new name and apply it. A rejection is not swallowed: it
   *  surfaces as an unhandled rejection, as with `asHandler`. */
  async function renameMarker(m: Marker) {
    const next = await enterText({ title: "Rename marker", label: "Marker name", value: m.name, submitLabel: "Rename", validate: (value) => value.trim() ? null : "Enter a name" });
    if (next != null && next.trim() !== "") props.onRenameMarker(m.id, next.trim());
  }

  function onMarkerContextMenu(e: MouseEvent, m: Marker) {
    e.preventDefault();
    e.stopPropagation();
    openContextMenu(e, [
      menuItem(`Go to "${m.name}"`, () => props.onSeekBeat(m.bar * props.beatsPerBar)),
      menuItem("Loop this section", () =>
        props.onSetLoop(m.bar * props.beatsPerBar, sectionEndBar(m) * props.beatsPerBar),
      ),
      menuItem("Rename marker…", () => void renameMarker(m)),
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

  /** Format a tempo change's flag label: "120" or "120 · 3/4". */
  const tempoLabel = (t: TempoChange) =>
    t.time_signature ? `${formatBpm(t.bpm)} · ${t.time_signature[0]}/${t.time_signature[1]}` : formatBpm(t.bpm);

  function onTempoContextMenu(e: MouseEvent, t: TempoChange) {
    e.preventDefault();
    e.stopPropagation();
    const playheadBar = Math.max(1, Math.round(props.playheadBeats / props.beatsPerBar));
    async function editBpm() {
      const bpm = await enterNumber({ title: `Tempo from bar ${t.bar + 1}`, label: "BPM", value: t.bpm, min: 20, max: 300, step: .1, submitLabel: "Update tempo" });
      if (bpm != null) props.onEditTempoChange(t.bar, bpm, t.time_signature);
    }
    async function editTimeSignature() {
      const raw = await enterText({ title: `Meter from bar ${t.bar + 1}`, label: "Time signature (empty inherits current)", value: t.time_signature ? `${t.time_signature[0]}/${t.time_signature[1]}` : "", placeholder: "3/4", submitLabel: "Update meter" });
      if (raw == null) return;
      props.onEditTempoChange(t.bar, t.bpm, parseTimeSig(raw));
    }
    async function moveTempoChange() {
      const value = await enterNumber({ title: "Move tempo change", label: "Bar (1-based, after bar 1)", value: t.bar + 1, min: 2, step: 1, submitLabel: "Move" });
      if (value != null) props.onMoveTempoChange(t.bar, Math.floor(value) - 1);
    }
    openContextMenu(e, [
      menuItem(`Tempo change at bar ${t.bar + 1}`, () => {}, { disabled: true }),
      menuItem("Edit BPM…", asHandler(editBpm)),
      menuItem(t.time_signature ? "Edit / clear time signature…" : "Set time signature…", asHandler(editTimeSignature)),
      menuItem("Move to bar…", asHandler(moveTempoChange)),
      menuItem("Move to playhead", () => props.onMoveTempoChange(t.bar, playheadBar), { hint: `bar ${playheadBar + 1}` }),
      menuSeparator,
      menuItem("Delete tempo change", () => props.onDeleteTempoChange(t.bar), { danger: true }),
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
      class="relative h-8 bg-(--color-bg) border-b border-(--color-border) shrink-0 select-none cursor-pointer"
      style={{ width: `${width()}px`, "min-width": "100%" }}
      onMouseDown={onMouseDown}
      onMouseMove={onRulerHover}
      onMouseLeave={() => setHoverX(null)}
      onContextMenu={onRulerContextMenu}
      onDblClick={() => props.onClearLoop?.()}
      title="click to seek to the grid · Alt-click to seek exactly · drag to select bars · double-click or ⌘-click to clear them · right-click to add a marker"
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
          const lenLabel = () => lenBeats() <= 0 ? "" : loopLabel(r(), props.beatsPerBar);
          // Label only regions wide enough for the whole label, about 6px a
          // character at 9px mono.
          const wide = () => (lenBeats() * props.pixelsPerBeat) >= lenLabel().length * 6 + 8;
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
                  class="absolute bottom-2.5 text-[10px] font-mono leading-none px-1 rounded-sm pointer-events-none tabular"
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

      {/* Section bands (Tier 2.2) — faint named spans; click opens the Sections
          panel. Drawn before markers/tempo so flags sit on top. */}
      <For each={props.sections}>
        {(sec) => (
          <div
            class="absolute top-3.5 bottom-3 flex items-end pointer-events-auto cursor-pointer border-l border-(--color-accent)/40 bg-(--color-accent)/8 hover:bg-(--color-accent)/15"
            style={{ left: `${sec.start_bar * pxPerBar()}px`, width: `${sec.length_bars * pxPerBar()}px` }}
            title={`section "${sec.name}" — bars ${sec.start_bar + 1}–${sec.start_bar + sec.length_bars} (click to edit per-section mix)`}
            onClick={(e) => {
              e.stopPropagation();
              props.onOpenSections();
            }}
          >
            <span class="px-1 text-[10px] leading-tight text-(--color-accent-bright) font-medium truncate pointer-events-none">
              {sec.name}
            </span>
          </div>
        )}
      </For>
      {/* Marker flags */}
      <For each={props.markers}>
        {(m) => (
          <>
            <div
              class="absolute top-0 bottom-0 w-px pointer-events-none"
              style={{ left: `${markerBar(m) * pxPerBar()}px`, "background-color": markerColor(m) }}
            />
            <div
              class="absolute top-0 h-3.5 max-w-[120px] flex items-center pl-1 pr-1.5 text-[10px] leading-none font-medium text-(--color-text) rounded-br cursor-grab active:cursor-grabbing truncate"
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
                void renameMarker(m);
              }}
            >
              <span class="truncate">{m.name}</span>
            </div>
          </>
        )}
      </For>
      {/* Tempo / time-signature change flags (Tier 2.1) — along the bottom so
          they don't collide with marker flags at the top. */}
      <For each={props.tempoChanges}>
        {(t) => (
          <>
            <div
              class="absolute top-3.5 bottom-0 w-px pointer-events-none opacity-70"
              style={{ left: `${t.bar * pxPerBar()}px`, "background-color": TEMPO_COLOR }}
            />
            <div
              class="absolute bottom-0 h-3 flex items-center pl-1 pr-1.5 text-[10px] leading-none font-mono font-semibold text-(--color-on-tempo) rounded-tr cursor-pointer tabular whitespace-nowrap"
              style={{ left: `${t.bar * pxPerBar()}px`, "background-color": TEMPO_COLOR }}
              title={`tempo change at bar ${t.bar + 1}: ${tempoLabel(t)} — right-click to edit`}
              onMouseDown={(e) => e.stopPropagation()}
              onClick={(e) => {
                e.stopPropagation();
                props.onSeekBeat(t.bar * props.beatsPerBar);
              }}
              onContextMenu={(e) => onTempoContextMenu(e, t)}
            >
              ♩{tempoLabel(t)}
            </div>
          </>
        )}
      </For>
      {/* Hover tooltip — small floating "bar.beat" label under the ruler that
          follows the cursor. Disabled during a drag-out so it doesn't fight the loop-
          region preview. `pointer-events-none` so it never blocks a click. */}
      <Show when={hoverLabel() != null && preview() == null}>
        <span
          class="absolute top-full z-10 -translate-x-1/2 mt-0.5 px-1.5 py-0.5 text-[10px] font-mono tabular bg-(--color-surface) border border-(--color-border-strong) text-(--color-text) rounded shadow-sm pointer-events-none whitespace-nowrap"
          style={{ left: `${hoverX()!}px` }}
        >
          {hoverLabel()}
        </span>
      </Show>
      <Playhead positionBeats={props.playheadBeats} pixelsPerBeat={props.pixelsPerBeat} smooth={props.playheadSmooth} />
    </div>
  );
}
