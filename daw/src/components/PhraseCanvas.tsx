import { For, Show, createMemo, createSignal, createEffect, untrack, onCleanup, onMount, type JSX } from "solid-js";
import type { Note, Pattern, ProjectDocument, Session, SongDocument } from "../types";
import UiIcon from "./UiIcon";
import { menuItem, menuSeparator, openContextMenu } from "../contextMenu";
import { choose, confirmAction } from "../choiceDialog";
import { showToast } from "../toasts";
import { PRESET_NAME_MIME } from "../presets";
import { phraseUses } from "../projectDocument";
import { canvasRelationships, isCanvasOverview } from "./canvasRelationships";
import SongRegion from "./SongRegion";
import { SONG_REGION_CONTENT_PADDING, SONG_REGION_HEADER_HEIGHT, SONG_REGION_PX_PER_BAR, SONG_REGION_RULER_HEIGHT, songRegionClipY, songCardSnapBars, songRegionDropAtPoint, songRegionSize } from "./songRegionGeometry";
import { samePlacement, type PlacementSource, type PlacementTarget } from "../canvasPlacements";
import { boundCanvasView, fitCanvasView, freeCardPosition } from "../canvasView";
import { samplePath } from "../warp";
import { formatBeats } from "../units";

const INSTRUMENT_EXPRESSION_MIME = "application/x-lovelace-instrument";

export interface CanvasPosition { x: number; y: number }
export interface CanvasView extends CanvasPosition { zoom: number }
export interface CanvasOpenSongOptions { intent: "default" | "zoom" | "drag"; canvasView: CanvasView; origin?: { left: number; top: number; width: number; height: number } }
export interface CanvasInstrument {
  id: number;
  name: string;
  expression: string;
  kind: "melodic" | "drums";
}
export interface CanvasPhrase extends Pattern {
  name?: string;
  instrument_id?: number;
  canvas_position?: CanvasPosition;
  audio?: string;
}

type CanvasSession = Session & {
  instruments?: CanvasInstrument[];
  patterns?: CanvasPhrase[];
};

export interface PhraseCanvasProps {
  session: CanvasSession;
  /** False while a focused song hides the canvas. Split browsing should keep this true. */
  active?: boolean;
  project?: ProjectDocument;
  activeSongId?: number | null;
  selectedPhraseId?: number | null;
  /** The card or clip that is playing on its own. Its play button shows Stop. */
  auditioningPlacement?: PlacementSource | null;
  onSelectPhrase?: (id: number | null) => void;
  onRenamePhrase?: (id: number, name: string) => void;
  onCreatePhrase: (instrumentId: number, position: CanvasPosition) => void;
  onEditPhrase: (id: number) => void;
  onZoomIntoPhrase?: (id: number, rect: { left: number; top: number; width: number; height: number }) => void;
  onAssignInstrument: (phraseId: number, instrumentId: number) => void;
  onDuplicatePhrase: (id: number) => void;
  onMakeInstrumentPrivate: (id: number) => void;
  /** Delete the phrase with every card and clip that plays it. */
  onDeletePhrase?: (id: number) => void;
  /** Remove one card. The phrase stays wherever else it is used. */
  onRemovePhraseCard?: (placementId: number) => void;
  onAddInstrument: () => void;
  onEditInstrument: (id: number) => void;
  onRenameInstrument?: (id: number, name: string) => void;
  onDuplicateInstrument?: (id: number) => void;
  onDeleteInstrument?: (id: number) => void;
  onDropInstrumentExpression?: (expression: string, position: CanvasPosition, name?: string) => void;
  onAssignInstrumentExpression?: (phraseId: number, expression: string, name?: string) => void;
  onChoosePhraseSound?: (phraseId: number) => void;
  onShowPhraseUsage?: (phraseId: number) => void;
  onRegisterInstrumentDrop?: (handler: ((expression: string, clientX: number, clientY: number, name?: string) => boolean) | null) => void;
  /** Receives a function that turns a page point into a canvas point. With
   *  `clamp`, a point outside the canvas is moved to its nearest edge. */
  onRegisterCanvasPointResolver?: (resolver: ((clientX: number, clientY: number, options?: { clamp?: boolean }) => CanvasPosition | null) | null) => void;
  /** Hands the app a resolver for where a new card goes: in view, and never under a song. */
  onRegisterCreationPosition?: (resolver: (() => CanvasPosition) | null) => void;
  /** The waveform peaks of an audio expression, from 0 to 1, once they are read. */
  audioPeaks?: (audio: string) => readonly number[] | undefined;
  /** Pointer-drag handoff for song/arrangement targets outside the canvas. */
  onDropInstrumentAt?: (instrumentId: number, clientX: number, clientY: number) => void;
  onCreateSong?: (position: CanvasPosition) => void;
  onRenameSong?: (id: number, name: string) => void;
  onMoveSong?: (id: number, position: CanvasPosition) => void;
  onOpenSong?: (id: number, options?: CanvasOpenSongOptions) => void;
  onDuplicateSong?: (id: number) => void;
  onDeleteSong?: (id: number) => void;
  initialView?: CanvasView;
  /** Change when replacing the project to reset this mounted canvas to initialView. */
  viewResetKey?: string | number;
  /** Bound a restored view to the nearest item when its viewport is empty. */
  boundInitialView?: boolean;
  /** Frame every phrase and song when the project opens with no saved view.
   *  The canvas fits once its viewport has a size and the project has items. */
  fitInitialView?: boolean;
  onViewChange?: (view: CanvasView) => void;
  onPlacePhraseInSong?: (phraseId: number, songId: number, trackId?: number, startBars?: number, y?: number) => void;
  onDropInstrumentInSong?: (instrument: { id?: number; expression?: string; name?: string }, songId: number, trackId?: number, startBars?: number, y?: number) => { trackId: number; clipId: number } | undefined;
  /** Add a phrase for a sound to a song: on the track that already plays
   *  it, or on a new track when none does. Returns where it went. */
  onAddPhraseForSound?: (instrumentId: number, songId: number) => { trackId: number; clipId: number } | undefined;
  onAuditionSong?: (songId: number) => void;
  auditioningSongId?: number | null;
  songPositionBars?: Readonly<Record<number, number>>;
  onTransferPlacement?: (source: PlacementSource, target: PlacementTarget, mode: "move" | "copy" | "repeat") => void;
  /** Mute or unmute one clip in a song card. */
  onMuteSongPlacement?: (ref: { songId: number; trackId: number; clipId: number }, muted: boolean) => void;
  /** Take one clip out of a song card. */
  onDeleteSongPlacement?: (ref: { songId: number; trackId: number; clipId: number }) => void;
  onEditSongPlacement?: (songId: number, trackId: number, clipId: number) => void;
  /** Make the song active and frame it. Only the zoom gesture does this; a click only selects. */
  onFocusSong?: (songId: number) => void;
  onSeekSong?: (songId: number, bars: number) => void;
  /** Set a song's loop to whole bars, counted from 0. */
  onSetSongLoop?: (songId: number, startBar: number, endBar: number) => void;
  onAuditionPlacement?: (source: PlacementSource) => void;
}

function defaultPosition(index: number): CanvasPosition {
  return { x: 52 + (index % 4) * 236, y: 48 + Math.floor(index / 4) * 154 };
}

function phraseTitle(phrase: CanvasPhrase, index: number): string {
  return phrase.name || phrase.source_name || `Phrase ${index + 1}`;
}

const CARD_DRAG_THRESHOLD = 3;
function cardDragStarted(start: { x: number; y: number }, next: PointerEvent): boolean {
  return Math.abs(next.clientX - start.x) + Math.abs(next.clientY - start.y) > CARD_DRAG_THRESHOLD;
}
function cardControl(target: EventTarget | null): boolean {
  return target instanceof Element && !!target.closest("button:not([data-card-surface]), input, select, textarea, [data-no-card-drag]");
}

function plural(count: number, noun: string): string {
  return `${count} ${noun}${count === 1 ? "" : "s"}`;
}
function listNames(names: readonly string[]): string {
  return names.length <= 1 ? names.join("") : `${names.slice(0, -1).join(", ")} and ${names[names.length - 1]}`;
}

/** The file name of an audio expression such as `file("/takes/voice.wav")`. */
function audioFileName(audio: string): string {
  const path = samplePath(audio) ?? audio;
  return path.slice(Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\")) + 1) || path;
}

/** An SVG path of mirrored bars, one per peak, across a card preview. */
function waveformPath(peaks: readonly number[]): string {
  const step = 188 / peaks.length;
  return peaks.map((peak, index) => {
    const half = Math.max(0.5, Math.min(1, peak) * 22);
    return `M${(index * step + step / 2).toFixed(1)} ${(26 - half).toFixed(1)}V${(26 + half).toFixed(1)}`;
  }).join("");
}

function MiniNotes(props: { notes: Note[]; length: number; audio?: boolean; peaks?: readonly number[] }): JSX.Element {
  const notes = () => props.notes.filter((note) => !note.muted);
  const range = createMemo(() => {
    const pitches = notes().map((note) => note.pitch);
    return { low: Math.min(...pitches, 60), high: Math.max(...pitches, 72) };
  });
  return (
    <svg class="h-[52px] w-full" viewBox="0 0 188 52" preserveAspectRatio="none" aria-hidden="true">
      <path d="M0 17.5H188M0 34.5H188" stroke="var(--color-border)" />
      <For each={notes()}>
        {(note) => {
          const span = () => Math.max(1, range().high - range().low);
          const x = () => Math.max(0, Math.min(184, note.start_beats / Math.max(.25, props.length) * 188));
          const width = () => Math.max(3, Math.min(188 - x(), note.length_beats / Math.max(.25, props.length) * 188));
          const y = () => 42 - ((note.pitch - range().low) / span()) * 34;
          return <rect x={x()} y={y()} width={width()} height="4" rx="2" fill="currentColor" opacity={.45 + note.velocity * .5} />;
        }}
      </For>
      <Show when={notes().length === 0}>
        <Show when={props.audio} fallback={<><rect x="62" y="17" width="64" height="22" rx="6" fill="none" stroke="currentColor" stroke-dasharray="3 3" opacity=".22" /><path d="M94 22v12M88 28h12" stroke="currentColor" opacity=".45" /></>}>
          <Show when={props.peaks?.length} fallback={<path d="M17 29c15-15 25 14 40-1s25 14 40-1 25 14 40-1 23 9 34-2" fill="none" stroke="currentColor" opacity=".38" />}>
            <path data-audio-waveform d={waveformPath(props.peaks!)} stroke="currentColor" stroke-width="1.6" stroke-linecap="round" opacity=".6" />
          </Show>
        </Show>
      </Show>
    </svg>
  );
}

export default function PhraseCanvas(props: PhraseCanvasProps): JSX.Element {
  let viewport!: HTMLDivElement;
  const phraseElements = new Map<number, HTMLElement>();
  let semanticZoomEntered = false;
  let semanticZoomCooldown: number | undefined;
  let cancelGesture: (() => void) | undefined;
  let suppressOccurrenceClick = false;
  function shouldOpenOccurrenceClick() {
    if (!suppressOccurrenceClick) return true;
    suppressOccurrenceClick = false;
    return false;
  }
  let suppressCardClick: HTMLElement | null = null;
  const suppressNextCardClick = (card: HTMLElement, untilNextPointerDown = false) => {
    suppressCardClick = card;
    if (!untilNextPointerDown) viewport.ownerDocument.defaultView?.setTimeout(() => { if (suppressCardClick === card) suppressCardClick = null; }, 0);
  };
  const [view, setView] = createSignal<CanvasView>(props.initialView ?? { x: 0, y: 0, zoom: 1 });
  let pendingBoundView: CanvasView | null = null;
  const canvasBounds = () => [
    ...loose().map((placement) => ({ ...placement.canvas_position, width: 204, height: 126 })),
    ...songs().map((song) => ({ ...song.canvas_position, ...songRegionSize(song) })),
  ];
  const applyPendingBoundView = () => {
    if (!pendingBoundView || !viewport) return;
    const rect = viewport.getBoundingClientRect();
    if (rect.width <= 0 || rect.height <= 0) return;
    setView(boundCanvasView(pendingBoundView, canvasBounds(), rect.width, rect.height));
    pendingBoundView = null;
  };
  // True from a project reset until the first fit of a project with no saved
  // view. A hidden canvas has no size, so the fit waits until it is shown.
  let pendingFit = false;
  const applyPendingFit = () => {
    if (!pendingFit || !viewport) return;
    const rect = viewport.getBoundingClientRect();
    if (rect.width <= 0 || rect.height <= 0) return;
    const fitted = fitCanvasView(canvasBounds(), rect.width, rect.height);
    if (!fitted) return;
    pendingFit = false;
    pendingBoundView = null;
    setView(fitted);
  };
  const initialView = () => untrack(() => {
    const saved = props.initialView ?? { x: 0, y: 0, zoom: 1 };
    pendingBoundView = props.boundInitialView ? saved : null;
    if (!pendingBoundView || !viewport) return saved;
    const rect = viewport.getBoundingClientRect();
    if (rect.width <= 0 || rect.height <= 0) return saved;
    pendingBoundView = null;
    return boundCanvasView(saved, canvasBounds(), rect.width, rect.height);
  });
  let viewResetInitialized = false;
  createEffect(() => {
    void props.viewResetKey;
    // An empty project has nothing to frame. Its first card must not move the view.
    pendingFit = untrack(() => !!props.fitInitialView && canvasBounds().length > 0);
    if (!viewResetInitialized) {
      viewResetInitialized = true;
      if (untrack(() => props.boundInitialView)) setView(initialView());
    } else {
      setView(initialView());
      setNavigationBack(null);
    }
    applyPendingFit();
  });
  const [instrumentPointerDrag, setInstrumentPointerDrag] = createSignal<{ instrument: CanvasInstrument; x: number; y: number } | null>(null);
  const [instrumentInsertPreview, setInstrumentInsertPreview] = createSignal<CanvasPosition | null>(null);
  const [songDragPosition, setSongDragPosition] = createSignal<{ id: number; position: CanvasPosition } | null>(null);
  const [renaming, setRenaming] = createSignal<{ id: number; value: string } | null>(null);
  const [creationPalette, setCreationPalette] = createSignal<{ clientX: number; clientY: number; position: CanvasPosition } | null>(null);
  const [searchOpen, setSearchOpen] = createSignal(false);
  const [searchQuery, setSearchQuery] = createSignal("");
  const [searchIndex, setSearchIndex] = createSignal(0);
  const [searchOrigin, setSearchOrigin] = createSignal<{ x: number; y: number; zoom: number } | null>(null);
  const [navigationBack, setNavigationBack] = createSignal<{ x: number; y: number; zoom: number } | null>(null);
  let suppressInstrumentClick: number | null = null;
  let suppressInstrumentClickTimer: number | undefined;
  const instruments = () => props.session.instruments ?? [];
  /** The sounds on the shelf: library sounds, kept to start new sounds from.
   *  The sounds songs play live in their tracks, not here. */
  const library = () => instruments().filter((instrument) => instrument.library);
  const phrases = () => (props.session.patterns ?? []) as CanvasPhrase[];
  const loose = () => props.project?.loose_placements ?? [];
  const [occurrenceDrag, setOccurrenceDrag] = createSignal<{ x: number; y: number; label: string; mode: "move" | "copy"; target?: PlacementTarget } | null>(null);
  const [focusedOccurrence, setFocusedOccurrence] = createSignal<PlacementSource | null>(null);
  const phraseById = createMemo(() => new Map(phrases().map((phrase) => [phrase.id, phrase])));
  const songs = () => props.project?.songs ?? [];
  function placeSoundAndEdit(instrumentId: number, songId: number) {
    const placement = props.onDropInstrumentInSong?.({ id: instrumentId }, songId);
    if (placement) props.onEditSongPlacement?.(songId, placement.trackId, placement.clipId);
  }
  /** A sound's plus button. With one song on the canvas, the phrase joins
   *  it: after the last clip of the track that plays the sound, or on a new
   *  track when no track does. With more songs there is no clear target, so
   *  the phrase becomes a loose card. */
  function createPhraseWithSound(instrumentId: number) {
    const only = songs().length === 1 ? songs()[0] : undefined;
    if (only && props.onAddPhraseForSound) {
      const placement = props.onAddPhraseForSound(instrumentId, only.id);
      if (placement) props.onEditSongPlacement?.(only.id, placement.trackId, placement.clipId);
    } else if (only && props.onDropInstrumentInSong) placeSoundAndEdit(instrumentId, only.id);
    else props.onCreatePhrase(instrumentId, visibleCreationPosition());
  }
  /** Put a repeat (same phrase) or a copy (own phrase) of a song clip right
   *  after it, on the same row. */
  function placeAfter(song: SongDocument, source: { songId: number; trackId: number; clipId: number }, mode: "repeat" | "copy") {
    const clip = song.tracks.find((track) => track.id === source.trackId)?.clips.find((item) => item.id === source.clipId);
    if (!clip) return;
    const row = Math.max(0, song.tracks.filter((item) => !item.is_group).findIndex((item) => item.id === source.trackId));
    props.onTransferPlacement?.({ kind: "song", ...source }, { kind: "song", songId: source.songId,
      startBeats: (clip.start_bars + clip.length_bars) * song.time_signature[0], y: songRegionClipY(clip, row) }, mode);
  }
  function focusSongRegion(id: number) {
    props.onFocusSong?.(id);
    const song = songs().find((item) => item.id === id);
    if (!song) return;
    const bounds = songRegionSize(song);
    const rect = viewport.getBoundingClientRect();
    if (rect.width <= 0 || rect.height <= 0) return;
    setNavigationBack(view());
    const zoom = Math.max(.1, Math.min(1.15, (rect.width - 48) / bounds.width, (rect.height - 48) / bounds.height));
    setView({ zoom, x: rect.width / 2 - (songPosition(song).x + bounds.width / 2) * zoom,
      y: rect.height / 2 - (songPosition(song).y + bounds.height / 2) * zoom });
  }
  const [selectedSongId, setSelectedSongId] = createSignal<number | null>(null);
  function selectPhrase(id: number | null) {
    setSelectedSongId(null);
    props.onSelectPhrase?.(id);
  }
  function selectSong(id: number) {
    const element = viewport.querySelector<HTMLElement>(`[data-song-drop="${id}"]`);
    if (element && suppressCardClick === element) { suppressCardClick = null; return; }
    setSelectedSongId(id);
    props.onSelectPhrase?.(null);
    element?.focus({ preventScroll: true });
  }
  function regionTarget(clientX: number, clientY: number, snapBars = songCardSnapBars(false), offset: CanvasPosition = { x: 0, y: 0 }): PlacementTarget | undefined {
    const hit = viewport.ownerDocument.elementFromPoint?.(clientX, clientY)?.closest<HTMLElement>("[data-song-drop]");
    const id = Number(hit?.dataset.songDrop);
    const song = songs().find((item) => item.id === id);
    if (!hit || !song) return undefined;
    const pointer = clientToCanvas(clientX, clientY);
    const point = { x: pointer.x - offset.x, y: pointer.y - offset.y };
    const position = songPosition(song);
    const size = songRegionSize(song);
    const rect = { left: position.x, top: position.y + SONG_REGION_HEADER_HEIGHT + SONG_REGION_RULER_HEIGHT,
      width: size.width, height: size.height - SONG_REGION_HEADER_HEIGHT - SONG_REGION_RULER_HEIGHT };
    const target = songRegionDropAtPoint(rect, song, point.x, point.y, snapBars);
    return target ? { kind: "song", songId: id, startBeats: target.startBars * (song.time_signature[0]), y: target.y } : undefined;
  }

  function startOccurrenceMove(event: PointerEvent, source: PlacementSource, label: string, origin: CanvasPosition) {
    if (event.button !== 0 || cardControl(event.target)) return;
    suppressOccurrenceClick = false;
    event.preventDefault(); event.stopPropagation(); cancelGesture?.();
    const owner = viewport.ownerDocument.defaultView!;
    const start = { x: event.clientX, y: event.clientY };
    const offset = { x: clientToCanvas(start.x, start.y).x - origin.x, y: clientToCanvas(start.x, start.y).y - origin.y };
    let moved = false;
    const mode = event.altKey ? "copy" as const : "move" as const;
    const move = (next: PointerEvent) => {
      if (next.pointerId !== event.pointerId) return;
      moved ||= cardDragStarted(start, next);
      if (!moved) return;
      const target = regionTarget(next.clientX, next.clientY, songCardSnapBars(next.shiftKey), offset);
      const point = clientToCanvas(next.clientX, next.clientY);
      setOccurrenceDrag({ x: point.x - offset.x, y: point.y - offset.y, label, mode, target });
    };
    const cleanup = () => {
      owner.removeEventListener("pointermove", move); owner.removeEventListener("pointerup", finish);
      owner.removeEventListener("pointercancel", cancel); owner.removeEventListener("blur", cancel);
      owner.removeEventListener("keydown", key, true); setOccurrenceDrag(null); cancelGesture = undefined;
    };
    const finish = (next: PointerEvent) => {
      if (next.pointerId !== event.pointerId) return;
      move(next); const target = occurrenceDrag()?.target;
      cleanup();
      if (!moved) return;
      next.preventDefault();
      suppressOccurrenceClick = true;
      owner.setTimeout(() => { suppressOccurrenceClick = false; }, 0);
      const rect = viewport.getBoundingClientRect();
      if (!target && (next.clientX < rect.left || next.clientX > rect.right || next.clientY < rect.top || next.clientY > rect.bottom)) return;
      props.onTransferPlacement?.(source, target ?? { kind: "loose", position: { x: clientToCanvas(next.clientX, next.clientY).x - offset.x,
        y: clientToCanvas(next.clientX, next.clientY).y - offset.y } }, mode);
    };
    const cancel = () => { cleanup(); suppressOccurrenceClick = true; };
    const key = (next: KeyboardEvent) => { if (next.key === "Escape") { next.preventDefault(); next.stopImmediatePropagation(); cancel(); } };
    owner.addEventListener("pointermove", move); owner.addEventListener("pointerup", finish);
    owner.addEventListener("pointercancel", cancel); owner.addEventListener("blur", cancel);
    owner.addEventListener("keydown", key, true); cancelGesture = cancel;
  }
  const active = () => props.active !== false;
  // The tab was active or not when the canvas was made; the effect below tracks it from there.
  let wasActive = untrack(active);
  createEffect(() => {
    const isActive = active();
    if (isActive) {
      if (!wasActive && !pendingBoundView && !pendingFit) pendingBoundView = untrack(view);
      applyPendingBoundView();
      applyPendingFit();
    }
    wasActive = isActive;
  });
  onMount(() => {
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(() => { if (active()) { applyPendingBoundView(); applyPendingFit(); } });
    observer.observe(viewport);
    onCleanup(() => observer.disconnect());
  });
  const overview = createMemo(() => isCanvasOverview(view().zoom));
  /** The loop of the open song in bars. Only the open song's loop is known. */
  const songLoop = (song: { id: number; time_signature: [number, number] }) => {
    const loop = props.session.loop_region;
    if (!loop || song.id !== props.activeSongId) return undefined;
    const beatsPerBar = song.time_signature[0];
    return { startBar: loop.start_beats / beatsPerBar, endBar: loop.end_beats / beatsPerBar, enabled: loop.enabled };
  };
  const relationships = createMemo(() => canvasRelationships(props.project, phrases(), props.selectedPhraseId, props.activeSongId));
  const openSong = (id: number, intent: CanvasOpenSongOptions["intent"] = "default") => {
    const rect = intent === "drag" ? undefined : viewport.querySelector<HTMLElement>(`[data-song-drop="${id}"]`)?.getBoundingClientRect();
    const origin = rect && rect.width > 0 && rect.height > 0
      ? { left: rect.left, top: rect.top, width: rect.width, height: rect.height }
      : undefined;
    props.onOpenSong?.(id, { intent, canvasView: view(), ...(origin ? { origin } : {}) });
  };
  createEffect(() => props.onViewChange?.(view()));
  createEffect(() => {
    if (active()) return;
    setCreationPalette(null);
    setSearchOpen(false); setSearchOrigin(null); setSearchQuery(""); setSearchIndex(0);
    cancelGesture?.();
  });
  const songPosition = (song: SongDocument) => songDragPosition()?.id === song.id ? songDragPosition()!.position : song.canvas_position;
  const instrumentById = (id?: number) => instruments().find((instrument) => instrument.id === id);
  const navigationItems = createMemo(() => {
    const query = searchQuery().trim().toLocaleLowerCase();
    return [
      ...loose().map((placement, index) => {
        const phrase = phraseById().get(placement.clip.pattern_id ?? -1);
        const instrument = instrumentById(phrase?.instrument_id);
        return { kind: "phrase" as const, id: placement.id, phraseId: phrase?.id, label: placement.clip.name ?? (phrase ? phraseTitle(phrase, index) : `Phrase ${index + 1}`), detail: instrument?.name ?? "No sound", position: placement.canvas_position, width: 204, height: 126 };
      }),
      ...songs().flatMap(song => song.tracks.filter(track => !track.is_group).flatMap((track, index) => track.clips.map(clip => {
        const phrase = phraseById().get(clip.pattern_id ?? -1);
        const instrument = instrumentById(phrase?.instrument_id);
        return { kind: "placement" as const, id: clip.id, phraseId: phrase?.id,
          songId: song.id, trackId: track.id,
          label: clip.name ?? phrase?.name ?? track.name, detail: `${song.name} · ${instrument?.name ?? "No sound"}`,
          position: { x: songPosition(song).x + SONG_REGION_CONTENT_PADDING + clip.start_bars * SONG_REGION_PX_PER_BAR,
            y: songPosition(song).y + SONG_REGION_HEADER_HEIGHT + SONG_REGION_RULER_HEIGHT + songRegionClipY(clip, index) },
          width: Math.max(26, clip.length_bars * SONG_REGION_PX_PER_BAR), height: 42 };
      }))),
      ...songs().map((song) => ({ kind: "song" as const, id: song.id, phraseId: undefined, label: song.name, detail: "Song", position: songPosition(song), ...songRegionSize(song) })),
    ].filter((item) => !query || `${item.label} ${item.detail}`.toLocaleLowerCase().includes(query));
  });

  function centerNavigationItem(item: ReturnType<typeof navigationItems>[number], focus = false) {
    const rect = viewport.getBoundingClientRect();
    const zoom = Math.max(.8, Math.min(1, view().zoom));
    setView({ zoom, x: rect.width / 2 - (item.position.x + item.width / 2) * zoom,
      y: rect.height / 2 - (item.position.y + item.height / 2) * zoom });
    if (focus) viewport.querySelector<HTMLElement>(item.kind === "phrase" ? `[data-loose-placement="${item.id}"]` : item.kind === "placement" ? `[data-song-drop="${item.songId}"] [data-track-id="${item.trackId}"][data-clip-id="${item.id}"]` : `[data-song-drop="${item.id}"]`)?.focus({ preventScroll: true });
  }

  function openSearch() {
    setSearchOrigin(view());
    setSearchQuery(""); setSearchIndex(0); setSearchOpen(true);
  }

  function closeSearch(restore: boolean) {
    if (restore) { const origin = searchOrigin(); if (origin) setView(origin); }
    setSearchOpen(false); setSearchOrigin(null); setSearchQuery(""); setSearchIndex(0);
  }

  function focusSelectedIdea() {
    const source = focusedOccurrence();
    const selected = props.selectedPhraseId != null ? navigationItems().filter(candidate => candidate.phraseId === props.selectedPhraseId) : [];
    const item = selected.find(candidate => source?.kind === "loose" ? candidate.kind === "phrase" && candidate.id === source.id
      : source?.kind === "song" ? candidate.kind === "placement" && candidate.songId === source.songId && candidate.trackId === source.trackId && candidate.id === source.clipId : false)
      ?? selected[0]
      ?? navigationItems().find(candidate => candidate.kind === "song" && candidate.id === props.activeSongId);
    if (!item) return;
    setNavigationBack(view()); centerNavigationItem(item, true);
  }
  createEffect(() => {
    const count = navigationItems().length;
    if (searchIndex() >= count) setSearchIndex(Math.max(0, count - 1));
  });

  function visibleCreationPosition(): CanvasPosition {
    if (!viewport) return defaultPosition(loose().length);
    const rect = viewport.getBoundingClientRect();
    const current = view();
    const center = clientToCanvas(rect.left + rect.width / 2, rect.top + rect.height / 2);
    return freeCardPosition({ x: center.x - 102, y: center.y - 63 }, canvasBounds(), { width: 204, height: 126 },
      { x: 32 / current.zoom, y: 24 / current.zoom });
  }
  onMount(() => {
    if (!props.onRegisterCreationPosition) return;
    props.onRegisterCreationPosition(visibleCreationPosition);
    onCleanup(() => props.onRegisterCreationPosition?.(null));
  });

  function visibleSongPosition(): CanvasPosition {
    if (!viewport) return { x: 0, y: 0 };
    const rect = viewport.getBoundingClientRect();
    const center = clientToCanvas(rect.left + rect.width / 2, rect.top + rect.height / 2);
    let candidate = { x: center.x - 400, y: center.y - 150 };
    const occupied = [
      ...loose().map((placement) => ({ ...placement.canvas_position, width: 216, height: 138 })),
      ...songs().map((song) => ({ ...songPosition(song), ...songRegionSize(song) })),
    ];
    for (let attempt = 0; attempt < 16; attempt++) {
      if (!occupied.some((position) => candidate.x < position.x + position.width
        && candidate.x + 800 > position.x && candidate.y < position.y + position.height && candidate.y + 300 > position.y)) return candidate;
      candidate = { x: candidate.x + 120, y: candidate.y + 80 };
    }
    return candidate;
  }

  function revealSelectedPhrase() {
    const id = props.selectedPhraseId;
    const placement = loose().find((item) => item.clip.pattern_id === id);
    if (!placement || !viewport) return;
    const position = placement.canvas_position;
    untrack(() => {
      const rect = viewport.getBoundingClientRect();
      if (rect.width <= 0 || rect.height <= 0) return;
      const current = view();
      const x = position.x * current.zoom + current.x;
      const y = position.y * current.zoom + current.y;
      if (x < 12 || y < 12 || x + 204 * current.zoom > rect.width - 12 || y + 126 * current.zoom > rect.height - 12) {
        setView({ ...current, x: rect.width / 2 - (position.x + 102) * current.zoom,
          y: rect.height / 2 - (position.y + 63) * current.zoom });
      }
    });
  }
  let lastRevealedPhraseId: number | null | undefined;
  createEffect(() => {
    const id = props.selectedPhraseId;
    if (id === lastRevealedPhraseId) return;
    lastRevealedPhraseId = id;
    untrack(revealSelectedPhrase);
  });
  // The songs that exist now are not "new"; the effect below spots later ones.
  let knownSongIds = new Set(untrack(songs).map(({ id }) => id));
  createEffect(() => {
    const currentSongs = songs();
    const added = currentSongs.find(({ id }) => !knownSongIds.has(id));
    knownSongIds = new Set(currentSongs.map(({ id }) => id));
    if (!added || !viewport) return;
    const rect = viewport.getBoundingClientRect();
    const current = untrack(view);
    const position = songPosition(added);
    const left = position.x * current.zoom + current.x;
    const top = position.y * current.zoom + current.y;
    const bounds = songRegionSize(added);
    if (left < 12 || top < 12 || left + bounds.width * current.zoom > rect.width - 12 || top + bounds.height * current.zoom > rect.height - 12) {
      setView({ ...current, x: rect.width / 2 - (position.x + bounds.width / 2) * current.zoom,
        y: rect.height / 2 - (position.y + bounds.height / 2) * current.zoom });
    }
  });
  onMount(() => {
    const owner = viewport.ownerDocument;
    const dismiss = (event: PointerEvent) => {
      if (!active()) return;
      if (creationPalette() && !(event.target as Element | null)?.closest("[data-creation-palette]")) setCreationPalette(null);
    };
    const escape = (event: KeyboardEvent) => {
      if (!active()) return;
      if (event.key === "Escape" && creationPalette()) { event.preventDefault(); setCreationPalette(null); viewport.focus({ preventScroll: true }); }
    };
    owner.addEventListener("pointerdown", dismiss, true);
    owner.defaultView?.addEventListener("keydown", escape, true);
    onCleanup(() => { owner.removeEventListener("pointerdown", dismiss, true); owner.defaultView?.removeEventListener("keydown", escape, true); });
  });

  function clientToCanvas(clientX: number, clientY: number): CanvasPosition {
    const rect = viewport.getBoundingClientRect();
    const current = view();
    return { x: (clientX - rect.left - current.x) / current.zoom, y: (clientY - rect.top - current.y) / current.zoom };
  }

  onMount(() => {
    if (!props.onRegisterCanvasPointResolver) return;
    props.onRegisterCanvasPointResolver((clientX, clientY, options) => {
      if (!active()) return null;
      const rect = viewport.getBoundingClientRect();
      const inside = clientX >= rect.left && clientX <= rect.right && clientY >= rect.top && clientY <= rect.bottom;
      if (inside) return clientToCanvas(clientX, clientY);
      if (!options?.clamp) return null;
      return clientToCanvas(Math.max(rect.left, Math.min(rect.right, clientX)), Math.max(rect.top, Math.min(rect.bottom, clientY)));
    });
    onCleanup(() => props.onRegisterCanvasPointResolver?.(null));
  });

  function startInstrumentPointerDrag(event: PointerEvent, instrument: CanvasInstrument) {
    if (event.button !== 0 || (event.target as HTMLElement).closest("[data-no-drag]")) return;
    cancelGesture?.();
    const owner = viewport.ownerDocument.defaultView!;
    const start = { x: event.clientX, y: event.clientY };
    let latest = start;
    let moved = false;
    let activeSongTarget: HTMLElement | null = null;
    const move = (next: PointerEvent) => {
      if (next.pointerId !== event.pointerId) return;
      latest = { x: next.clientX, y: next.clientY };
      moved ||= Math.abs(latest.x - start.x) + Math.abs(latest.y - start.y) > 4;
      if (moved) {
        next.preventDefault();
        setInstrumentPointerDrag({ instrument, ...latest });
        const hit = viewport.ownerDocument.elementFromPoint?.(latest.x, latest.y);
        const songTarget = hit?.closest<HTMLElement>("[data-song-drop]") ?? null;
        if (activeSongTarget !== songTarget) {
          activeSongTarget?.removeAttribute("data-drop-active");
          songTarget?.setAttribute("data-drop-active", "true");
          activeSongTarget = songTarget;
        }
        const rect = viewport.getBoundingClientRect();
        const inside = latest.x >= rect.left && latest.x <= rect.right
          && latest.y >= rect.top && latest.y <= rect.bottom;
        if (!inside || songTarget) {
          setInstrumentInsertPreview(null);
        } else {
          const phrase = phraseAtPoint(latest.x, latest.y, hit);
          const blocked = !phrase && hit instanceof Element && viewport.contains(hit)
            && !!hit.closest("button,input,select,textarea");
          setInstrumentInsertPreview(phrase || blocked ? null : clientToCanvas(latest.x, latest.y));
        }
      }
    };
    const cleanup = () => {
      owner.removeEventListener("pointermove", move);
      owner.removeEventListener("pointerup", finish);
      owner.removeEventListener("pointercancel", cancel);
      owner.removeEventListener("blur", cancel);
      setInstrumentPointerDrag(null);
      setInstrumentInsertPreview(null);
      activeSongTarget?.removeAttribute("data-drop-active");
      activeSongTarget = null;
      cancelGesture = undefined;
    };
    const finish = (next: PointerEvent) => {
      if (next.pointerId !== event.pointerId) return;
      move(next);
      cleanup();
      if (!moved) return;
      suppressInstrumentClick = instrument.id;
      owner.clearTimeout(suppressInstrumentClickTimer);
      suppressInstrumentClickTimer = owner.setTimeout(() => {
        if (suppressInstrumentClick === instrument.id) suppressInstrumentClick = null;
      }, 0);
      const region = regionTarget(next.clientX, next.clientY, songCardSnapBars(next.shiftKey));
      if (region?.kind === "song") {
        const song = songs().find((item) => item.id === region.songId);
        const beatsPerBar = song ? song.time_signature[0] : 4;
        props.onDropInstrumentInSong?.({ id: instrument.id }, region.songId, undefined, region.startBeats / beatsPerBar, region.y);
        return;
      }
      const hit = viewport.ownerDocument.elementFromPoint?.(next.clientX, next.clientY);
      const rect = viewport.getBoundingClientRect();
      const inside = next.clientX >= rect.left && next.clientX <= rect.right
        && next.clientY >= rect.top && next.clientY <= rect.bottom;
      if (!inside) {
        props.onDropInstrumentAt?.(instrument.id, next.clientX, next.clientY);
        return;
      }
      const phrase = phraseAtPoint(next.clientX, next.clientY, hit);
      if (phrase) props.onAssignInstrument(phrase[0], instrument.id);
      else if (!(hit instanceof Element && viewport.contains(hit) && hit.closest("button,input,select,textarea"))) {
        props.onCreatePhrase(instrument.id, clientToCanvas(next.clientX, next.clientY));
      }
    };
    const cancel = () => cleanup();
    owner.addEventListener("pointermove", move);
    owner.addEventListener("pointerup", finish);
    owner.addEventListener("pointercancel", cancel);
    owner.addEventListener("blur", cancel);
    cancelGesture = cancel;
  }

  onCleanup(() => cancelGesture?.());
  onCleanup(() => viewport?.ownerDocument.defaultView?.clearTimeout(semanticZoomCooldown));
  onCleanup(() => viewport?.ownerDocument.defaultView?.clearTimeout(suppressInstrumentClickTimer));

  function phraseAtPoint(clientX: number, clientY: number, eventTarget?: EventTarget | null): [number, HTMLElement] | undefined {
    const hit = (eventTarget instanceof Element ? eventTarget.closest<HTMLElement>("[data-loose-placement]") : null)
      ?? viewport.ownerDocument.elementFromPoint?.(clientX, clientY)?.closest<HTMLElement>("[data-loose-placement]");
    if (hit && viewport.contains(hit)) return [Number(hit.dataset.phraseId), hit];
    return [...phraseElements.entries()].find(([, element]) => {
      const card = element.getBoundingClientRect();
      return clientX >= card.left && clientX <= card.right && clientY >= card.top && clientY <= card.bottom;
    });
  }

  function zoomTargetAtPoint(x: number, y: number, target?: EventTarget | null): [number, HTMLElement] | undefined {
    const hit = (target instanceof Element ? target.closest<HTMLElement>("[data-song-drop]") : null)
      ?? viewport.ownerDocument.elementFromPoint?.(x, y)?.closest<HTMLElement>("[data-song-drop]");
    if (hit && viewport.contains(hit)) return [Number(hit.dataset.songDrop), hit];
    const song = songs().map(item => [item.id, viewport.querySelector<HTMLElement>(`[data-song-drop="${item.id}"]`)] as const).find(([, element]) => {
      const rect = element?.getBoundingClientRect();
      return rect && rect.width > 0 && rect.height > 0 && x >= rect.left && x <= rect.right && y >= rect.top && y <= rect.bottom;
    });
    return song?.[1] ? [song[0], song[1]] : phraseAtPoint(x, y, target);
  }

  function enterZoomTarget(id: number, element: HTMLElement): boolean {
    if (!element.hasAttribute("data-song-drop")) return enterPhrase(id, element);
    if (semanticZoomEntered) return false;
    semanticZoomEntered = true;
    focusSongRegion(id);
    const owner = viewport.ownerDocument.defaultView!;
    owner.clearTimeout(semanticZoomCooldown);
    semanticZoomCooldown = owner.setTimeout(() => { semanticZoomEntered = false; }, 500);
    return true;
  }

  function enterPhrase(id: number, element: HTMLElement): boolean {
    if (!props.onZoomIntoPhrase || semanticZoomEntered) return false;
    semanticZoomEntered = true;
    const rect = element.getBoundingClientRect();
    props.onZoomIntoPhrase(id, { left: rect.left, top: rect.top, width: rect.width, height: rect.height });
    const owner = viewport.ownerDocument.defaultView!;
    owner.clearTimeout(semanticZoomCooldown);
    semanticZoomCooldown = owner.setTimeout(() => { semanticZoomEntered = false; }, 500);
    return true;
  }

  function startSongMove(event: PointerEvent, song: SongDocument) {
    if (event.button !== 0) return;
    event.preventDefault(); event.stopPropagation();
    cancelGesture?.();
    const owner = viewport.ownerDocument.defaultView!;
    const start = { x: event.clientX, y: event.clientY };
    const origin = songPosition(song);
    const card = viewport.querySelector<HTMLElement>(`[data-song-drop="${song.id}"]`)!;
    if (suppressCardClick === card) suppressCardClick = null;
    let latest = origin;
    let moved = false;
    const move = (next: PointerEvent) => {
      if (next.pointerId !== event.pointerId) return;
      latest = { x: origin.x + (next.clientX - start.x) / view().zoom, y: origin.y + (next.clientY - start.y) / view().zoom };
      moved ||= cardDragStarted(start, next);
      if (moved) setSongDragPosition({ id: song.id, position: latest });
    };
    const cleanup = () => {
      owner.removeEventListener("pointermove", move);
      owner.removeEventListener("pointerup", finish);
      owner.removeEventListener("pointercancel", cancel);
      owner.removeEventListener("blur", cancel);
      owner.removeEventListener("keydown", key, true);
      setSongDragPosition(null); cancelGesture = undefined;
    };
    const finish = (next: PointerEvent) => {
      if (next.pointerId !== event.pointerId) return;
      move(next); cleanup();
      if (moved) { suppressNextCardClick(card, true); props.onMoveSong?.(song.id, latest); }
    };
    const cancel = () => { cleanup(); suppressNextCardClick(card, true); };
    const key = (next: KeyboardEvent) => {
      if (next.key !== "Escape") return;
      next.preventDefault(); next.stopImmediatePropagation(); cancel();
    };
    owner.addEventListener("pointermove", move);
    owner.addEventListener("pointerup", finish);
    owner.addEventListener("pointercancel", cancel);
    owner.addEventListener("blur", cancel);
    owner.addEventListener("keydown", key, true);
    cancelGesture = cancel;
  }

  /** True after a pan moved the view, so the click that ends it keeps the selection. */
  let panMoved = false;
  function panCanvas(event: PointerEvent) {
    if (event.button !== 1 && !(event.button === 0 && (event.altKey || event.target === viewport))) return;
    event.preventDefault();
    cancelGesture?.();
    panMoved = false;
    const owner = viewport.ownerDocument.defaultView!;
    const start = { x: event.clientX, y: event.clientY };
    const origin = view();
    const move = (next: PointerEvent) => {
      if (next.pointerId !== event.pointerId) return;
      panMoved ||= cardDragStarted(start, next);
      setView((current) => ({ ...current, x: origin.x + next.clientX - start.x, y: origin.y + next.clientY - start.y }));
    };
    const cleanup = () => {
      owner.removeEventListener("pointermove", move);
      owner.removeEventListener("pointerup", finish);
      owner.removeEventListener("pointercancel", finish);
      owner.removeEventListener("blur", cleanup);
    };
    const finish = (next: PointerEvent) => { if (next.pointerId === event.pointerId) cleanup(); };
    owner.addEventListener("pointermove", move);
    owner.addEventListener("pointerup", finish);
    owner.addEventListener("pointercancel", finish);
    owner.addEventListener("blur", cleanup);
    cancelGesture = cleanup;
  }

  function zoomCanvas(event: WheelEvent) {
    if (!active()) return;
    event.preventDefault();
    if (!event.ctrlKey && !event.metaKey) {
      setView((current) => ({ ...current, x: current.x - event.deltaX, y: current.y - event.deltaY }));
      return;
    }
    const rect = viewport.getBoundingClientRect();
    const current = view();
    const nextZoom = Math.max(.1, Math.min(1.8, current.zoom * Math.exp(-event.deltaY * .002)));
    const anchorX = event.clientX - rect.left;
    const anchorY = event.clientY - rect.top;
    const worldX = (anchorX - current.x) / current.zoom;
    const worldY = (anchorY - current.y) / current.zoom;
    const target = zoomTargetAtPoint(event.clientX, event.clientY, event.target);
    if (event.deltaY < 0 && nextZoom >= 1.65 && target && enterZoomTarget(...target)) {
      if (!target[1].hasAttribute("data-song-drop")) setView({ ...current, zoom: 1 });
      return;
    }
    if (semanticZoomEntered && nextZoom < 1.45) semanticZoomEntered = false;
    setView({ zoom: nextZoom, x: anchorX - worldX * nextZoom, y: anchorY - worldY * nextZoom });
  }

  onMount(() => {
    viewport.addEventListener("wheel", zoomCanvas, { passive: false });
    onCleanup(() => viewport.removeEventListener("wheel", zoomCanvas));
  });

  onMount(() => {
    if (!props.onRegisterInstrumentDrop) return;
    props.onRegisterInstrumentDrop((expression, clientX, clientY, name) => {
      const region = regionTarget(clientX, clientY);
      if (region?.kind === "song") {
        const song = songs().find((item) => item.id === region.songId);
        const beatsPerBar = song ? song.time_signature[0] : 4;
        props.onDropInstrumentInSong?.({ expression, name }, region.songId, undefined, region.startBeats / beatsPerBar, region.y);
        return true;
      }
      const rect = viewport.getBoundingClientRect();
      if (clientX < rect.left || clientX > rect.right || clientY < rect.top || clientY > rect.bottom) return false;
      const phrase = phraseAtPoint(clientX, clientY);
      if (phrase) {
        props.onAssignInstrumentExpression?.(phrase[0], expression, name);
      } else {
        if (!props.onDropInstrumentExpression) return false;
        props.onDropInstrumentExpression(expression, clientToCanvas(clientX, clientY), name);
      }
      return true;
    });
    onCleanup(() => props.onRegisterInstrumentDrop?.(null));
  });

  onMount(() => {
    let startView = view();
    let target: [number, HTMLElement] | undefined;
    let clientX = 0;
    let clientY = 0;
    const start = (event: Event) => {
      const gesture = event as Event & { clientX?: number; clientY?: number };
      clientX = gesture.clientX ?? 0;
      clientY = gesture.clientY ?? 0;
      startView = view();
      target = zoomTargetAtPoint(clientX, clientY, event.target);
      event.preventDefault();
    };
    const change = (event: Event) => {
      const gesture = event as Event & { scale?: number; clientX?: number; clientY?: number };
      event.preventDefault();
      if (typeof gesture.scale !== "number" || gesture.scale <= 0) return;
      clientX = gesture.clientX ?? clientX;
      clientY = gesture.clientY ?? clientY;
      const nextZoom = Math.max(.1, Math.min(1.8, startView.zoom * gesture.scale));
      if (gesture.scale > 1 && nextZoom >= 1.65 && target && enterZoomTarget(...target)) {
        if (!target[1].hasAttribute("data-song-drop")) setView({ ...startView, zoom: 1 });
        return;
      }
      const rect = viewport.getBoundingClientRect();
      const anchorX = clientX - rect.left;
      const anchorY = clientY - rect.top;
      const worldX = (anchorX - startView.x) / startView.zoom;
      const worldY = (anchorY - startView.y) / startView.zoom;
      setView({ zoom: nextZoom, x: anchorX - worldX * nextZoom, y: anchorY - worldY * nextZoom });
    };
    const end = (event: Event) => {
      event.preventDefault();
      semanticZoomEntered = false;
      target = undefined;
    };
    viewport.addEventListener("gesturestart", start);
    viewport.addEventListener("gesturechange", change);
    viewport.addEventListener("gestureend", end);
    onCleanup(() => {
      viewport.removeEventListener("gesturestart", start);
      viewport.removeEventListener("gesturechange", change);
      viewport.removeEventListener("gestureend", end);
    });
  });

  function onCanvasDrop(event: DragEvent) {
    const expression = event.dataTransfer?.getData(INSTRUMENT_EXPRESSION_MIME);
    if (!expression) return;
    const name = event.dataTransfer?.getData(PRESET_NAME_MIME) || undefined;
    event.preventDefault();
    const target = regionTarget(event.clientX, event.clientY);
    if (target?.kind === "song") {
      const song = songs().find((item) => item.id === target.songId);
      const beatsPerBar = song ? song.time_signature[0] : 4;
      props.onDropInstrumentInSong?.({ expression, name }, target.songId, undefined, target.startBeats / beatsPerBar, target.y);
      return;
    }
    const phrase = phraseAtPoint(event.clientX, event.clientY, event.target);
    if (phrase) props.onAssignInstrumentExpression?.(phrase[0], expression, name);
    else props.onDropInstrumentExpression?.(expression, clientToCanvas(event.clientX, event.clientY), name);
  }

  function openPhrase(id: number) {
    const element = phraseElements.get(id);
    if (props.onZoomIntoPhrase && element) {
      const rect = element.getBoundingClientRect();
      props.onZoomIntoPhrase(id, { left: rect.left, top: rect.top, width: rect.width, height: rect.height });
    } else {
      props.onEditPhrase(id);
    }
  }

  async function deletePhraseCard(placementId: number, phraseId: number, name: string) {
    const uses = props.project ? phraseUses(props.project, phraseId) : { cards: 1, clips: 0, songs: [] };
    const otherCards = Math.max(0, uses.cards - 1);
    if (uses.clips === 0 && otherCards === 0) { props.onDeletePhrase?.(phraseId); return; }
    const songNames = listNames(uses.songs.map((song) => song.name));
    const where = [uses.clips > 0 && `in ${plural(uses.clips, "clip")} in ${songNames}`, otherCards > 0 && `on ${plural(otherCards, "other card")}`]
      .filter(Boolean).join(" and ");
    const choice = await choose({
      title: `Delete ${name}?`,
      message: `${name} is used ${where}.`,
      options: [
        { value: "card", label: "Remove this card only", description: uses.clips > 0 ? `The phrase stays in ${songNames}.` : "The phrase stays on its other cards.", primary: true },
        { value: "phrase", label: uses.clips > 0 && otherCards === 0 ? `Delete phrase and its ${uses.clips === 1 ? "clip" : `${uses.clips} clips`}` : "Delete phrase everywhere" },
      ],
    });
    if (choice === "card") props.onRemovePhraseCard?.(placementId);
    else if (choice === "phrase") props.onDeletePhrase?.(phraseId);
  }

  async function deleteSong(id: number) {
    const song = songs().find((item) => item.id === id);
    if (!song || !props.onDeleteSong) return;
    if (songs().length <= 1) { showToast("The project needs at least one song.", "info"); return; }
    const clips = song.tracks.reduce((count, track) => count + track.clips.length, 0);
    if (clips > 0 && !await confirmAction({ title: `Delete ${song.name}?`, message: `Its ${plural(clips, "clip")} ${clips === 1 ? "goes" : "go"} with it.`, confirmLabel: "Delete song" })) return;
    props.onDeleteSong(id);
  }

  function phraseCardMenu(event: MouseEvent, placementId: number, phraseId: number, name: string, rename: () => void) {
    const source: PlacementSource = { kind: "loose", id: placementId };
    const phrase = phraseById().get(phraseId);
    const sharedSound = phrase?.instrument_id != null && phrases().filter((item) => item.instrument_id === phrase.instrument_id).length > 1;
    selectPhrase(phraseId);
    openContextMenu(event, [
      menuItem("Open", () => openPhrase(phraseId), { hint: "↵" }),
      props.onAuditionPlacement && menuItem(samePlacement(props.auditioningPlacement, source) ? "Stop" : "Play", () => props.onAuditionPlacement?.(source), { hint: "Space" }),
      props.onRenamePhrase && menuItem("Rename", rename, { hint: "F2" }),
      menuItem("Duplicate", () => props.onDuplicatePhrase(phraseId)),
      ...(props.onPlacePhraseInSong ? songs().map((song) => menuItem(`Add to ${song.name}`, () => props.onPlacePhraseInSong?.(phraseId, song.id))) : []),
      props.onShowPhraseUsage && menuItem("Show where it's used", () => props.onShowPhraseUsage?.(phraseId)),
      sharedSound && menuItem("Make a private copy", () => props.onMakeInstrumentPrivate(phraseId)),
      menuSeparator,
      props.onDeletePhrase && menuItem("Delete", () => { void deletePhraseCard(placementId, phraseId, name); }, { danger: true, hint: "⌫" }),
    ]);
  }

  const [renamingInstrument, setRenamingInstrument] = createSignal<{ id: number; value: string } | null>(null);
  function finishInstrumentRename(commit: boolean) {
    const current = renamingInstrument();
    setRenamingInstrument(null);
    const name = current?.value.trim();
    if (commit && current && name && name !== instrumentById(current.id)?.name) props.onRenameInstrument?.(current.id, name);
  }
  /** A library sound plays nothing, so it can always go. */
  function instrumentMenu(event: MouseEvent, instrument: CanvasInstrument) {
    openContextMenu(event, [
      menuItem("Edit sound", () => props.onEditInstrument(instrument.id)),
      props.onRenameInstrument && menuItem("Rename", () => setRenamingInstrument({ id: instrument.id, value: instrument.name })),
      props.onDuplicateInstrument && menuItem("Duplicate", () => props.onDuplicateInstrument?.(instrument.id)),
      menuSeparator,
      props.onDeleteInstrument && menuItem("Delete", () => props.onDeleteInstrument?.(instrument.id), { danger: true }),
    ]);
  }

  return (
    <section class="flex h-full min-h-0 bg-(--color-bg)" aria-label="Phrase canvas">
      <style>{`@keyframes phrase-song-dwell{from{transform:scaleX(0)}to{transform:scaleX(1)}}
        .canvas-instrument-shelf{width:clamp(56px,18vw,196px)}
        .canvas-world[data-canvas-view=overview] .canvas-detail-controls{visibility:hidden;pointer-events:none}
        .canvas-world[data-canvas-view=overview] .canvas-detail-preview{opacity:.18;pointer-events:none}
        .canvas-world[data-canvas-view=overview] .canvas-song-preview{opacity:.18}
        @media(max-width:760px){.canvas-instrument-shelf .shelf-label{display:none}.canvas-instrument-shelf .instrument-row{gap:5px;padding-inline:5px}.canvas-instrument-shelf .instrument-row>span{width:22px;height:22px}.canvas-instrument-shelf .instrument-create{position:absolute;right:1px;bottom:1px;opacity:0}.canvas-instrument-shelf .instrument-row:hover .instrument-create,.canvas-instrument-shelf .instrument-row:focus-within .instrument-create{opacity:1}}
      `}</style>
      <aside class="canvas-instrument-shelf relative z-20 flex shrink-0 flex-col border-r border-(--color-border) bg-(--color-surface)" aria-label="Project instruments">
        <div class="flex h-11 items-center border-b border-(--color-border) px-3">
          <UiIcon name="sound" size={15} />
          <span class="shelf-label ml-2 text-[11px] font-semibold uppercase tracking-[.12em] text-(--color-text-dim)">Instruments</span>
          <button class="icon-button ml-auto !h-7 !w-7" aria-label="Add sound" title="Add sound" onClick={() => props.onAddInstrument()}><UiIcon name="plus" size={15} /></button>
        </div>
        <div class="flex-1 space-y-1 overflow-y-auto p-2">
          <For each={library()} fallback={<button class="w-full rounded-md border border-dashed border-(--color-border-strong) px-2 py-5 text-[11px] leading-snug text-(--color-text-muted) hover:text-(--color-text-dim)" onClick={props.onAddInstrument} aria-label="Add your first instrument"><UiIcon name="plus" class="mx-auto mb-1" />Keep sounds here to start new ones from. Each use gets its own copy.</button>}>
            {(instrument) => (
              <div class={`instrument-row group relative flex items-center gap-2 rounded-md border px-2 py-2 transition-colors ${relationships().instrumentIds.has(instrument.id) ? "border-(--color-sound)/60 bg-(--color-sound)/8" : "border-transparent hover:border-(--color-border) hover:bg-(--color-hover)"}`} data-instrument-id={instrument.id} data-related={relationships().instrumentIds.has(instrument.id) || undefined} onPointerDown={(event) => { if (renamingInstrument()?.id !== instrument.id) startInstrumentPointerDrag(event, instrument); }} onContextMenu={(event) => instrumentMenu(event, instrument)}>
                <span class={`grid h-7 w-7 shrink-0 place-items-center rounded ${instrument.kind === "drums" ? "bg-(--color-drums)/12 text-(--color-drums)" : "bg-(--color-sound)/12 text-(--color-sound)"}`}><UiIcon name={instrument.kind === "drums" ? "drums" : "sound"} size={14} /></span>
                <Show when={renamingInstrument()?.id === instrument.id} fallback={<button class="instrument-name min-w-0 flex-1 truncate text-left text-xs font-medium text-(--color-text) focus-visible:outline-2 focus-visible:outline-(--color-accent-bright)" onClick={(event) => { if (suppressInstrumentClick === instrument.id) { event.preventDefault(); suppressInstrumentClick = null; return; } props.onEditInstrument(instrument.id); }} title={`Edit ${instrument.name}`}>{instrument.name}</button>}>
                  <input ref={element => queueMicrotask(() => { if (element.isConnected) { element.focus(); element.select(); } })} class="h-6 min-w-0 flex-1 rounded border border-(--color-accent-bright) bg-(--color-bg) px-1.5 text-xs outline-none" aria-label={`Rename ${instrument.name}`} value={renamingInstrument()!.value} onInput={event => setRenamingInstrument({ id: instrument.id, value: event.currentTarget.value })} onKeyDown={event => { if (event.key === "Enter" || event.key === "Escape") { event.preventDefault(); event.stopPropagation(); finishInstrumentRename(event.key === "Enter"); } }} onBlur={() => finishInstrumentRename(true)} />
                </Show>
                <button data-no-drag class="instrument-create icon-button !h-6 !w-6" aria-label={`Create phrase with ${instrument.name}`} title="Create a phrase with this sound" onClick={() => createPhraseWithSound(instrument.id)}><UiIcon name="plus" size={12} /></button>

              </div>
            )}
          </For>
        </div>
      </aside>

      <Show when={instrumentPointerDrag()}>{(drag) => (
        <div class="pointer-events-none fixed z-[120] flex items-center gap-2 rounded-md border border-(--color-accent-bright) bg-(--color-surface) px-2 py-1.5 text-xs font-medium shadow-xl shadow-black/35" style={{ left: `${drag().x + 12}px`, top: `${drag().y + 12}px` }}>
          <UiIcon name={drag().instrument.kind === "drums" ? "drums" : "sound"} size={13} />
          <span>{drag().instrument.name}</span>
        </div>
      )}</Show>

      <div ref={viewport} class="relative min-w-0 flex-1 touch-none overflow-hidden bg-[radial-gradient(circle_at_center,var(--color-canvas-dot)_1px,transparent_1px)] bg-[size:24px_24px]" tabindex="0" onPointerDown={panCanvas} onClick={(event) => {
        if (event.target !== viewport || panMoved) return;
        setSelectedSongId(null);
        if (props.selectedPhraseId != null) props.onSelectPhrase?.(null);
      }} onContextMenu={(event) => {
        if (event.target.closest("[data-phrase-id],[data-song-drop],button,input,[data-creation-palette]")) return;
        const position = clientToCanvas(event.clientX, event.clientY);
        setCreationPalette(null);
        openContextMenu(event, [
          library().length > 0 && menuItem("New phrase…", () => setCreationPalette({ clientX: event.clientX, clientY: event.clientY, position })),
          props.onCreateSong && menuItem("New song", () => props.onCreateSong?.(position)),
        ]);
      }} onDblClick={(event) => {
        if (event.target.closest("[data-phrase-id],[data-song-drop],button,input,[data-creation-palette]")) return;
        event.preventDefault();
        setCreationPalette({ clientX: event.clientX, clientY: event.clientY, position: clientToCanvas(event.clientX, event.clientY) });
      }} onDragOver={(event) => { if (event.dataTransfer?.types.includes(INSTRUMENT_EXPRESSION_MIME)) event.preventDefault(); }} onDrop={onCanvasDrop} aria-label="Open phrase workspace">
        <div class="canvas-world absolute origin-top-left" data-canvas-view={overview() ? "overview" : "detail"} style={{ transform: `translate(${view().x}px, ${view().y}px) scale(${view().zoom})` }}>
            <For each={loose()}>{(placement, index) => {
              const phrase = () => phraseById().get(placement.clip.pattern_id ?? -1);
              const label = () => placement.clip.name ?? (phrase() ? phraseTitle(phrase()!, index()) : `Phrase ${index() + 1}`);
              const sound = () => instrumentById(phrase()?.instrument_id);
              const audio = () => phrase()?.audio ?? placement.clip.audio ?? null;
              const source: PlacementSource = { kind: "loose", id: placement.id };
              const rename = () => { if (phrase() && props.onRenamePhrase) setRenaming({ id: phrase()!.id, value: label() }); };
              const phraseId = () => placement.clip.pattern_id;
              const selected = () => phraseId() != null && phraseId() === props.selectedPhraseId;
              const playing = () => samePlacement(props.auditioningPlacement, source);
              const onKeyDown = (event: KeyboardEvent) => {
                if (event.target !== event.currentTarget) return;
                const id = phraseId();
                if (event.key === "Enter" && id != null) openPhrase(id);
                else if (event.key === " " && id != null) props.onAuditionPlacement?.(source);
                else if (event.key === "F2") rename();
                else if ((event.key === "Delete" || event.key === "Backspace") && id != null && props.onDeletePhrase) void deletePhraseCard(placement.id, id, label());
                else if (["ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown"].includes(event.key)) {
                  const step = event.shiftKey ? 20 : 4;
                  props.onTransferPlacement?.(source, { kind: "loose", position: { x: placement.canvas_position.x + (event.key === "ArrowRight" ? step : event.key === "ArrowLeft" ? -step : 0), y: placement.canvas_position.y + (event.key === "ArrowDown" ? step : event.key === "ArrowUp" ? -step : 0) } }, "move");
                } else return;
                event.preventDefault(); event.stopPropagation();
              };
              return <article data-loose-placement={placement.id} data-phrase-id={placement.clip.pattern_id} data-selected={selected() || undefined} ref={element => { if (phrase()) phraseElements.set(phrase()!.id, element); onCleanup(() => { if (phrase() && phraseElements.get(phrase()!.id) === element) phraseElements.delete(phrase()!.id); }); }} class={`group absolute flex h-[126px] w-[204px] flex-col overflow-hidden rounded-lg border bg-(--color-surface) shadow-lg shadow-black/25 hover:border-(--color-accent-bright) focus-within:border-(--color-accent-bright) ${selected() ? "border-(--color-accent-bright) ring-2 ring-(--color-accent-bright)/60" : "border-(--color-border-strong)"}`} style={{ left: `${placement.canvas_position.x}px`, top: `${placement.canvas_position.y}px`, "pointer-events": occurrenceDrag() ? "none" : undefined }} tabIndex={0} aria-label={`${label()}, phrase card`} onPointerDown={(event) => { setFocusedOccurrence(source); startOccurrenceMove(event, source, label(), placement.canvas_position); }} onClick={(event) => { if (event.target === event.currentTarget || !event.target.closest("button,input")) { if (shouldOpenOccurrenceClick()) selectPhrase(phraseId() ?? null); } }} onDblClick={(event) => { const id = phraseId(); if (id != null && !event.target.closest("button,input")) openPhrase(id); }} onContextMenu={(event) => { const id = phraseId(); if (id != null) phraseCardMenu(event, placement.id, id, label(), rename); }} onKeyDown={onKeyDown}>
                <header class="flex h-8 shrink-0 items-center gap-2 border-b border-(--color-border) px-2"><span class="cursor-grab text-(--color-text-muted)" aria-hidden="true"><UiIcon name="grip" size={12} /></span><Show when={renaming()?.id === phrase()?.id} fallback={<span class="min-w-0 flex-1 truncate text-xs font-semibold">{label()}</span>}><input ref={element => queueMicrotask(() => { if (element.isConnected) { element.focus(); element.select(); } })} class="h-6 min-w-0 flex-1 rounded border border-(--color-accent-bright) bg-(--color-bg) px-1.5 text-xs outline-none" aria-label={`Rename ${label()}`} value={renaming()!.value} onInput={event => setRenaming({ id: phrase()!.id, value: event.currentTarget.value })} onKeyDown={event => { if (event.key === "Enter" || event.key === "Escape") { event.preventDefault(); event.stopPropagation(); const current = renaming(); setRenaming(null); if (event.key === "Enter" && current?.value.trim()) props.onRenamePhrase?.(phrase()!.id, current.value.trim()); } }} onBlur={() => { const current = renaming(); setRenaming(null); if (current?.value.trim()) props.onRenamePhrase?.(phrase()!.id, current.value.trim()); }} /></Show><Show when={props.onRenamePhrase}><button class="rounded px-1 text-[10px] text-(--color-text-muted) opacity-0 group-hover:opacity-100 focus:opacity-100" aria-label={`Rename ${label()}`} onClick={rename}>Aa</button></Show></header>
                <div class="flex-1 overflow-hidden px-2 pt-1 text-(--color-accent-bright)"><MiniNotes notes={phrase()?.notes ?? placement.clip.notes} length={placement.clip.length_bars * placement.beats_per_bar} audio={!!audio()} peaks={audio() ? props.audioPeaks?.(audio()!) : undefined} /></div>
                <footer class="flex h-8 shrink-0 items-center gap-2 border-t border-(--color-border) px-2"><Show when={audio()} fallback={<button disabled={!props.onChoosePhraseSound || !phrase()} class="min-w-0 flex-1 truncate rounded px-1 text-left text-[10px] text-(--color-sound-bright) disabled:opacity-60" aria-label={`Choose sound for ${label()}`} onClick={() => { if (phrase()) props.onChoosePhraseSound?.(phrase()!.id); }}>{sound()?.name ?? "Choose sound"}</button>}>{(text) => <span class="flex min-w-0 flex-1 items-center gap-1 px-1 text-[10px] text-(--color-text-dim)" title={samplePath(text()) ?? undefined}><UiIcon name="audio" size={11} /><span>Audio</span><span data-audio-file class="truncate">{audioFileName(text())}</span></span>}</Show><button class={`grid h-6 w-6 place-items-center rounded text-(--color-accent-bright) group-hover:opacity-100 focus:opacity-100 ${playing() ? "opacity-100" : "opacity-0"}`} aria-label={`${playing() ? "Stop" : "Play"} ${label()}`} onClick={() => props.onAuditionPlacement?.(source)}><UiIcon name={playing() ? "stop" : "play"} size={12} /></button><span class="text-[10px] text-(--color-text-muted)">{formatBeats(Math.round(placement.clip.length_bars * placement.beats_per_bar * 10) / 10)}</span></footer>
              </article>;
            }}</For>
            <For each={songs()}>{(song) => <SongRegion song={{ ...song, canvas_position: songPosition(song) }} patterns={phrases()} instruments={instruments()} active={props.activeSongId === song.id} selected={selectedSongId() === song.id} selectedPhraseId={props.selectedPhraseId} playing={props.auditioningSongId === song.id} playingPlacement={props.auditioningPlacement?.kind === "song" ? props.auditioningPlacement : null} playheadBars={props.songPositionBars?.[song.id]} onSelect={selectSong} onOpen={(id) => openSong(id)} onPlay={props.onAuditionSong} onDuplicate={props.onDuplicateSong} onDelete={props.onDeleteSong ? (id) => { void deleteSong(id); } : undefined} canDelete={songs().length > 1} onChooseSound={props.onAddInstrument} onPlaceSound={props.onDropInstrumentInSong ? (instrumentId) => placeSoundAndEdit(instrumentId, song.id) : undefined} onRename={props.onRenameSong} onMove={(_id, event) => startSongMove(event, song)} onPlacementClick={source => { if (shouldOpenOccurrenceClick()) selectPhrase(song.tracks.find((track) => track.id === source.trackId)?.clips.find((clip) => clip.id === source.clipId)?.pattern_id ?? null); }} onAuditionPlacement={source => props.onAuditionPlacement?.({ kind: "song", ...source })} onPlacementPointerDown={(source, event) => {
              setFocusedOccurrence({ kind: "song", ...source });
              const clip = song.tracks.find((track) => track.id === source.trackId)?.clips.find((item) => item.id === source.clipId);
              if (!clip) return;
              const name = clip.name ?? phraseById().get(clip.pattern_id ?? -1)?.name ?? "Phrase";
              const trackIndex = song.tracks.filter((item) => !item.is_group).findIndex((item) => item.id === source.trackId);
              const origin = { x: songPosition(song).x + SONG_REGION_CONTENT_PADDING + clip.start_bars * SONG_REGION_PX_PER_BAR, y: songPosition(song).y + SONG_REGION_HEADER_HEIGHT + SONG_REGION_RULER_HEIGHT + songRegionClipY(clip, Math.max(0, trackIndex)) };
              startOccurrenceMove(event, { kind: "song", ...source }, name, origin);
            }} onEditPlacement={(source) => props.onEditSongPlacement?.(source.songId, source.trackId, source.clipId)} onRepeatPlacement={(source) => placeAfter(song, source, "repeat")}
            onDuplicatePlacement={props.onTransferPlacement ? (source) => placeAfter(song, source, "copy") : undefined}
            onMutePlacement={props.onMuteSongPlacement} onDeletePlacement={props.onDeleteSongPlacement} onSeek={props.onSeekSong}
            onSetLoop={props.onSetSongLoop} loop={songLoop(song)} />}</For>
            <Show when={occurrenceDrag()?.target?.kind === "song" ? occurrenceDrag()?.target as Extract<PlacementTarget, { kind: "song" }> : undefined}>{(target) => {
              const song = () => songs().find((item) => item.id === target().songId);
              return <Show when={song()}>{(item) => <div data-song-drop-preview class="pointer-events-none absolute z-50 min-h-[42px] min-w-[86px] rounded-md border border-(--color-sound) bg-(--color-sound)/15 px-2 py-1 text-[10px] text-(--color-sound-pale) shadow-lg" style={{ left: `${songPosition(item()).x + SONG_REGION_CONTENT_PADDING + target().startBeats / (item().time_signature[0]) * SONG_REGION_PX_PER_BAR}px`, top: `${songPosition(item()).y + SONG_REGION_HEADER_HEIGHT + SONG_REGION_RULER_HEIGHT + target().y}px` }}>{occurrenceDrag()!.mode === "copy" ? "Copy" : "Move"} · bar {Math.round(target().startBeats / (item().time_signature[0]) * 4) / 4 + 1}</div>}</Show>;
            }}</Show>
            <Show when={occurrenceDrag()?.target ? undefined : occurrenceDrag()}>{drag => <div data-loose-drag-preview class="pointer-events-none absolute z-50 flex h-[126px] w-[204px] items-center justify-center rounded-lg border border-dashed border-(--color-sound)/80 bg-(--color-sound)/10 px-3 text-xs text-(--color-sound-pale) shadow-lg" style={{ left: `${drag().x}px`, top: `${drag().y}px` }}>{drag().mode === "copy" ? "Copy" : "Move"} {drag().label}</div>}</Show>
          <Show when={instrumentInsertPreview()}>{(position) => (
            <div data-instrument-drop-preview="canvas" class="pointer-events-none absolute h-[126px] w-[204px] rounded-lg border border-dashed border-(--color-sound)/80 bg-(--color-sound)/6 shadow-[0_0_24px_color-mix(in_srgb,var(--color-sound)_8%,transparent)]" style={{ left: `${position().x}px`, top: `${position().y}px` }} aria-hidden="true" />
          )}</Show>
        </div>
        <Show when={phrases().length === 0 && songs().length === 0}>
          <div class="pointer-events-none absolute inset-0 grid place-items-center">
            <div class="grid h-28 w-44 place-items-center rounded-xl border border-dashed border-(--color-border-strong) text-(--color-text-muted)"><div class="text-center"><UiIcon name="sound" size={22} class="mx-auto mb-2" /><span class="text-[11px]">Drag a sound here</span></div></div>
          </div>
        </Show>
        <Show when={searchOpen()}>
          <div class="absolute right-3 top-3 z-[90] w-[300px] overflow-hidden rounded-lg border border-(--color-border-strong) bg-(--color-surface) shadow-xl shadow-black/40" role="dialog" aria-label="Find a phrase or song" onKeyDown={(event) => {
            event.stopPropagation();
            if (event.key === "ArrowDown" || event.key === "ArrowUp") {
              event.preventDefault();
              const items = navigationItems(); if (!items.length) return;
              const next = (searchIndex() + (event.key === "ArrowDown" ? 1 : -1) + items.length) % items.length;
              setSearchIndex(next);
              const item = items[next];
              if (item) centerNavigationItem(item);
            } else if (event.key === "Enter") {
              event.preventDefault();
              const item = navigationItems()[searchIndex()];
              if (item) { const origin = searchOrigin(); if (origin) setNavigationBack(origin); centerNavigationItem(item, true); closeSearch(false); }
            } else if (event.key === "Escape") { event.preventDefault(); closeSearch(true); }
          }}>
            <div class="flex h-10 items-center gap-2 border-b border-(--color-border) px-2.5">
              <UiIcon name="search" size={14} class="text-(--color-text-muted)" />
              <input ref={(element) => queueMicrotask(() => element.focus())} class="min-w-0 flex-1 bg-transparent text-xs outline-none placeholder:text-(--color-text-muted)" aria-label="Search phrases and songs" placeholder="Phrase, song, or sound" value={searchQuery()} onInput={(event) => { setSearchQuery(event.currentTarget.value); setSearchIndex(0); }} />
              <button class="icon-button !h-7 !w-7" aria-label="Close search" title="Close and restore view" onClick={() => closeSearch(true)}><UiIcon name="close" size={12} /></button>
            </div>
            <div class="max-h-[280px] overflow-y-auto p-1.5" role="listbox" aria-label="Phrases and songs">
              <For each={navigationItems()} fallback={<div class="px-3 py-5 text-center text-[10px] text-(--color-text-muted)">No matching phrase or song</div>}>{(item, index) => (
                <button role="option" aria-selected={index() === searchIndex()} class={`flex h-10 w-full items-center gap-2 rounded px-2 text-left ${index() === searchIndex() ? "bg-(--color-selected) text-(--color-text)" : "text-(--color-text-dim) hover:bg-(--color-hover)"}`} onPointerMove={() => setSearchIndex(index())} onClick={() => { const origin = searchOrigin(); if (origin) setNavigationBack(origin); centerNavigationItem(item, true); closeSearch(false); }}>
                  <UiIcon name={item.kind === "phrase" ? "pattern" : "song"} size={14} class={item.kind === "phrase" ? "text-(--color-accent-bright)" : "text-(--color-song)"} />
                  <span class="min-w-0 flex-1 truncate text-xs font-medium">{item.label}</span><span class="max-w-[92px] truncate text-[10px] text-(--color-text-muted)">{item.detail}</span>
                </button>
              )}</For>
            </div>
          </div>
        </Show>
        <Show when={overview() && !searchOpen()}>
          <nav class="absolute left-3 top-3 z-[65] flex max-h-[min(280px,calc(100%_-_96px))] w-[min(190px,calc(100%_-_24px))] flex-col overflow-hidden rounded-lg border border-(--color-border-strong) bg-(--color-surface)/95 shadow-xl shadow-black/30" aria-label="Canvas overview navigator">
            <div class="flex h-8 shrink-0 items-center gap-2 border-b border-(--color-border) px-2 text-[10px] font-semibold"><UiIcon name="map" size={12} /><span class="flex-1">Overview · {navigationItems().length} items</span><button class="icon-button !h-6 !w-6" aria-label="Search phrases and songs" onClick={openSearch}><UiIcon name="search" size={11} /></button></div>
            <div class="min-h-0 overflow-y-auto p-1">
              <For each={navigationItems()}>{(item) => <button class={`flex h-7 w-full items-center gap-1.5 rounded px-1.5 text-left text-[10px] hover:bg-(--color-hover) ${item.kind === "phrase" && item.id === props.selectedPhraseId || item.kind === "song" && item.id === props.activeSongId ? "bg-(--color-selected) text-(--color-text)" : "text-(--color-text-dim)"}`} aria-label={`Focus ${item.label}`} onClick={() => { setNavigationBack(view()); centerNavigationItem(item, true); }}><UiIcon name={item.kind === "phrase" ? "pattern" : "song"} size={11} class={item.kind === "phrase" ? "text-(--color-accent-bright)" : "text-(--color-song)"} /><span class="min-w-0 flex-1 truncate">{item.label}</span><span class="max-w-14 truncate text-[10px] text-(--color-text-muted)">{item.detail}</span></button>}</For>
            </div>
          </nav>
        </Show>
        <Show when={creationPalette()}>{(palette) => {
          const rect = () => viewport.getBoundingClientRect();
          return <div data-creation-palette class="absolute z-[80] grid max-h-[200px] w-[min(320px,calc(100%-16px))] grid-cols-2 gap-1 overflow-y-auto rounded-lg border border-(--color-border-strong) bg-(--color-surface) p-1.5 shadow-xl shadow-black/35" style={{ left: `${Math.max(8, Math.min(rect().width - 320, palette().clientX - rect().left))}px`, top: `${Math.max(8, Math.min(rect().height - 80, palette().clientY - rect().top))}px` }} role="toolbar" aria-label="Create at pointer">
            <For each={library()}>{(instrument) => <button class="flex h-9 min-w-0 items-center gap-2 rounded px-2 text-left text-[10px] text-(--color-text-dim) hover:bg-(--color-hover) hover:text-(--color-text) focus-visible:outline-2 focus-visible:outline-(--color-accent-bright)" aria-label={`Create phrase with ${instrument.name} here`} title={instrument.name} onClick={() => { const position = palette().position; setCreationPalette(null); props.onCreatePhrase(instrument.id, position); }}><span class={instrument.kind === "drums" ? "text-(--color-drums)" : "text-(--color-sound)"}><UiIcon name={instrument.kind === "drums" ? "pulse" : "wave"} size={14} /></span><span class="truncate">{instrument.name}</span></button>}</For>
            <Show when={props.onCreateSong}><button class="flex h-9 min-w-0 items-center gap-2 rounded px-2 text-left text-[10px] text-(--color-song) hover:bg-(--color-hover) focus-visible:outline-2 focus-visible:outline-(--color-accent-bright)" aria-label="Create song here" title="New song" onClick={() => { const position = palette().position; setCreationPalette(null); props.onCreateSong?.(position); }}><UiIcon name="plus" size={14} /><span>New song</span></button></Show>
          </div>;
        }}</Show>
        <div class="absolute bottom-3 right-3 flex items-center gap-1 rounded bg-(--color-scrim)/50 p-1 text-(--color-text-muted)">
          <Show when={navigationBack()}><button class="icon-button !h-7 !w-7 hover:text-(--color-text)" aria-label="Back to previous canvas view" title="Back to previous view" onClick={() => { const previous = navigationBack(); if (previous) setView(previous); setNavigationBack(null); }}><UiIcon name="back" size={13} /></button></Show>
          <button class="icon-button !h-7 !w-7 hover:text-(--color-text)" aria-label="Find a phrase or song" title="Find phrase or song" onClick={openSearch}><UiIcon name="search" size={13} /></button>
          <button class="icon-button !h-7 !w-7 hover:text-(--color-text)" aria-label="Focus selected phrase or song" title="Focus the selected phrase or the open song" disabled={props.selectedPhraseId == null && props.activeSongId == null} onClick={focusSelectedIdea}><UiIcon name="pattern" size={13} /></button>
          <Show when={props.onCreateSong}>
            <button class="icon-button !h-7 !w-7 hover:text-(--color-text)" aria-label="Create song in view" title="Create song in view" onClick={() => props.onCreateSong?.(visibleSongPosition())}><UiIcon name="plus" size={13} /></button>
          </Show>
          <button class="icon-button !h-7 !w-7 hover:text-(--color-text)" aria-label="Fit all phrases" title="Fit all phrases and songs" onClick={() => {
            const rect = viewport.getBoundingClientRect();
            const fitted = fitCanvasView(canvasBounds(), rect.width, rect.height);
            if (fitted) setView(fitted);
          }}><UiIcon name="fit" size={13} /></button>
          <span class="min-w-9 px-1 text-right font-mono text-[10px]" aria-label="Zoom">{Math.round(view().zoom * 100)}%</span>
        </div>
      </div>
    </section>
  );
}
