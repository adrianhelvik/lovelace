import { For, Show, createMemo, createSignal, createEffect, untrack, onCleanup, onMount, type JSX } from "solid-js";
import type { Note, Pattern, ProjectDocument, Session, SongDocument } from "../types";
import UiIcon from "./UiIcon";
import { menuItem, openContextMenu } from "../contextMenu";
import { miniatureVisibleBars, songDropAtPoint, type MiniatureDropTarget } from "./miniatureDrop";
import { canvasRelationships, isCanvasOverview } from "./canvasRelationships";
import SongRegion from "./SongRegion";
import { SONG_REGION_CONTENT_PADDING, SONG_REGION_HEADER_HEIGHT, SONG_REGION_PX_PER_BAR, SONG_REGION_RULER_HEIGHT, songRegionClipY, songRegionDropAtPoint, songRegionSize } from "./songRegionGeometry";
import type { PlacementSource, PlacementTarget } from "../canvasPlacements";

export const PHRASE_MIME = "application/x-lovelace-phrase";
export const INSTRUMENT_ID_MIME = "application/x-lovelace-instrument-id";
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
  auditioningPhraseId?: number | null;
  onSelectPhrase?: (id: number) => void;
  onRenamePhrase?: (id: number, name: string) => void;
  onCreatePhrase: (instrumentId: number, position: CanvasPosition) => void;
  onMovePhrase: (id: number, position: CanvasPosition) => void;
  onEditPhrase: (id: number) => void;
  onZoomIntoPhrase?: (id: number, rect: { left: number; top: number; width: number; height: number }) => void;
  onAuditionPhrase: (id: number) => void;
  onAssignInstrument: (phraseId: number, instrumentId: number) => void;
  onPlacePhrase: (id: number) => void;
  onDuplicatePhrase: (id: number) => void;
  onMakeInstrumentPrivate: (id: number) => void;
  onAddInstrument: () => void;
  onEditInstrument: (id: number) => void;
  onDropInstrumentExpression?: (expression: string, position: CanvasPosition) => void;
  onAssignInstrumentExpression?: (phraseId: number, expression: string) => void;
  onChoosePhraseSound?: (phraseId: number) => void;
  onShowPhraseUsage?: (phraseId: number) => void;
  onPhraseDragMove?: (phraseId: number, clientX: number, clientY: number) => void;
  onPhraseDragEnd?: () => void;
  onRegisterInstrumentDrop?: (handler: ((expression: string, clientX: number, clientY: number) => boolean) | null) => void;
  onRegisterCanvasPointResolver?: (resolver: ((clientX: number, clientY: number) => CanvasPosition | null) | null) => void;
  /** Pointer-drag handoff for split layouts where native HTML drag is unavailable. */
  onDropPhraseAt?: (phraseId: number, clientX: number, clientY: number) => void;
  /** Pointer-drag handoff for song/arrangement targets outside the canvas. */
  onDropInstrumentAt?: (instrumentId: number, clientX: number, clientY: number) => void;
  onCreateSong?: (position: CanvasPosition) => void;
  onRenameSong?: (id: number, name: string) => void;
  onMoveSong?: (id: number, position: CanvasPosition) => void;
  onOpenSong?: (id: number, options?: CanvasOpenSongOptions) => void;
  initialView?: CanvasView;
  /** Change when replacing the project to reset this mounted canvas to initialView. */
  viewResetKey?: string | number;
  onViewChange?: (view: CanvasView) => void;
  onPlacePhraseInSong?: (phraseId: number, songId: number, trackId?: number, startBars?: number) => void;
  onDropInstrumentInSong?: (instrument: { id?: number; expression?: string }, songId: number, trackId?: number, startBars?: number, y?: number) => void;
  onAuditionSong?: (songId: number) => void;
  auditioningSongId?: number | null;
  songPositionBars?: Readonly<Record<number, number>>;
  onTransferPlacement?: (source: PlacementSource, target: PlacementTarget, mode: "move" | "copy" | "repeat") => void;
  onEditSongPlacement?: (songId: number, trackId: number, clipId: number) => void;
  onFocusSong?: (songId: number) => void;
  onSeekSong?: (songId: number, bars: number) => void;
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

function MiniNotes(props: { notes: Note[]; length: number; audio?: boolean }): JSX.Element {
  const notes = () => props.notes.filter((note) => !note.muted);
  const range = createMemo(() => {
    const pitches = notes().map((note) => note.pitch);
    return { low: Math.min(...pitches, 60), high: Math.max(...pitches, 72) };
  });
  return (
    <svg class="h-[52px] w-full" viewBox="0 0 188 52" preserveAspectRatio="none" aria-hidden="true">
      <path d="M0 17.5H188M0 34.5H188" stroke="rgba(255,255,255,.055)" />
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
          <path d="M17 29c15-15 25 14 40-1s25 14 40-1 25 14 40-1 23 9 34-2" fill="none" stroke="currentColor" opacity=".38" />
        </Show>
      </Show>
    </svg>
  );
}

export default function PhraseCanvas(props: PhraseCanvasProps): JSX.Element {
  let viewport!: HTMLDivElement;
  const phraseElements = new Map<number, HTMLElement>();
  const songElements = new Map<number, HTMLElement>();
  let semanticZoomEntered = false;
  let semanticZoomCooldown: number | undefined;
  let cancelGesture: (() => void) | undefined;
  let suppressOccurrenceClick = false;
  let suppressCardClick: HTMLElement | null = null;
  const suppressNextCardClick = (card: HTMLElement, untilNextPointerDown = false) => {
    suppressCardClick = card;
    if (!untilNextPointerDown) viewport.ownerDocument.defaultView?.setTimeout(() => { if (suppressCardClick === card) suppressCardClick = null; }, 0);
  };
  const shouldOpenCardClick = (event: MouseEvent, card: HTMLElement) => {
    if (suppressCardClick === card) { suppressCardClick = null; event.preventDefault(); return false; }
    return !cardControl(event.target);
  };
  const [view, setView] = createSignal<CanvasView>(props.initialView ?? { x: 0, y: 0, zoom: 1 });
  let viewResetInitialized = false;
  createEffect(() => {
    void props.viewResetKey;
    if (!viewResetInitialized) { viewResetInitialized = true; return; }
    setView(props.initialView ?? { x: 0, y: 0, zoom: 1 });
    setNavigationBack(null);
  });
  const [dragPosition, setDragPosition] = createSignal<{ id: number; position: CanvasPosition } | null>(null);
  const [instrumentPointerDrag, setInstrumentPointerDrag] = createSignal<{ instrument: CanvasInstrument; x: number; y: number } | null>(null);
  const [instrumentInsertPreview, setInstrumentInsertPreview] = createSignal<CanvasPosition | null>(null);
  const [dropTarget, setDropTarget] = createSignal<number | null>(null);
  const [songDragPosition, setSongDragPosition] = createSignal<{ id: number; position: CanvasPosition } | null>(null);
  const [renaming, setRenaming] = createSignal<{ id: number; value: string } | null>(null);
  const [renamingSong, setRenamingSong] = createSignal<{ id: number; value: string } | null>(null);
  const [songDropPreview, setSongDropPreview] = createSignal<{ songId: number; target: MiniatureDropTarget } | null>(null);
  const [creationPalette, setCreationPalette] = createSignal<{ clientX: number; clientY: number; position: CanvasPosition } | null>(null);
  const [searchOpen, setSearchOpen] = createSignal(false);
  const [searchQuery, setSearchQuery] = createSignal("");
  const [searchIndex, setSearchIndex] = createSignal(0);
  const [searchOrigin, setSearchOrigin] = createSignal<{ x: number; y: number; zoom: number } | null>(null);
  const [navigationBack, setNavigationBack] = createSignal<{ x: number; y: number; zoom: number } | null>(null);
  const [phrasePointerGhost, setPhrasePointerGhost] = createSignal<{ id: number; title: string; x: number; y: number } | null>(null);
  const [phraseDwellSongId, setPhraseDwellSongId] = createSignal<number | null>(null);
  let phraseDwellTimer: number | undefined;
  let phraseDwellTarget: number | null = null;
  let phraseDwellOpened = new Set<number>();
  let activeNativePhraseDrag: number | null = null;
  let nativeDragDocument: Document | null = null;
  const nativeDocumentDragOver = (event: DragEvent) => {
    if (activeNativePhraseDrag == null) return;
    props.onPhraseDragMove?.(activeNativePhraseDrag, event.clientX, event.clientY);
    updatePhraseDwell(event.clientX, event.clientY, event.target);
  };
  const nativeDocumentDragEnd = () => phraseNativeDragEnd();
  let suppressInstrumentClick: number | null = null;
  let suppressInstrumentClickTimer: number | undefined;
  const instruments = () => props.session.instruments ?? [];
  const phrases = () => (props.session.patterns ?? []) as CanvasPhrase[];
  const loose = () => props.project?.loose_placements ?? [];
  const occurrenceMode = () => !!props.project;
  const [occurrenceDrag, setOccurrenceDrag] = createSignal<{ x: number; y: number; label: string; mode: "move" | "copy"; target?: PlacementTarget } | null>(null);
  const phraseById = createMemo(() => new Map(phrases().map((phrase) => [phrase.id, phrase])));
  const songs = () => props.project?.songs ?? [];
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
  function regionTarget(clientX: number, clientY: number, snapBars = .25): PlacementTarget | undefined {
    const hit = viewport.ownerDocument.elementFromPoint?.(clientX, clientY)?.closest<HTMLElement>("[data-song-drop]");
    const id = Number(hit?.dataset.songDrop);
    const song = songs().find((item) => item.id === id);
    if (!hit || !song) return undefined;
    const point = clientToCanvas(clientX, clientY);
    const position = songPosition(song);
    const size = songRegionSize(song);
    const rect = { left: position.x, top: position.y + SONG_REGION_HEADER_HEIGHT + SONG_REGION_RULER_HEIGHT,
      width: size.width, height: size.height - SONG_REGION_HEADER_HEIGHT - SONG_REGION_RULER_HEIGHT };
    const target = songRegionDropAtPoint(rect, song, point.x, point.y, snapBars);
    return target ? { kind: "song", songId: id, startBeats: target.startBars * (song.time_signature[0] * 4 / song.time_signature[1]), y: target.y } : undefined;
  }

  function startOccurrenceMove(event: PointerEvent, source: PlacementSource, label: string, origin: CanvasPosition) {
    if (event.button !== 0 || cardControl(event.target)) return;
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
      const target = regionTarget(next.clientX, next.clientY, next.shiftKey ? 0 : .25);
      setOccurrenceDrag({ x: next.clientX, y: next.clientY, label, mode, target });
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
    const cancel = () => cleanup();
    const key = (next: KeyboardEvent) => { if (next.key === "Escape") { next.preventDefault(); next.stopImmediatePropagation(); cancel(); } };
    owner.addEventListener("pointermove", move); owner.addEventListener("pointerup", finish);
    owner.addEventListener("pointercancel", cancel); owner.addEventListener("blur", cancel);
    owner.addEventListener("keydown", key, true); cancelGesture = cancel;
  }
  const active = () => props.active !== false;
  const overview = createMemo(() => isCanvasOverview(view().zoom));
  const relationships = createMemo(() => canvasRelationships(props.project, phrases(), props.selectedPhraseId, props.activeSongId));
  const selectedPhrase = createMemo(() => phrases().find(({ id }) => id === props.selectedPhraseId));
  const openSong = (id: number, intent: CanvasOpenSongOptions["intent"] = "default") => {
    const rect = intent === "drag" ? undefined : songElements.get(id)?.getBoundingClientRect();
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
    clearPhraseDwell();
    cancelGesture?.();
  });
  const songPosition = (song: SongDocument) => songDragPosition()?.id === song.id ? songDragPosition()!.position : song.canvas_position;
  const songVisibleBars = miniatureVisibleBars;
  function songDropAt(song: SongDocument, clientX: number, clientY: number): MiniatureDropTarget | undefined {
    const card = viewport.querySelector<HTMLElement>(`[data-song-drop="${song.id}"]`);
    return card ? songDropAtPoint(card, song, clientX, clientY) : undefined;
  }
  const placePhraseInSong = (phraseId: number, songId: number, target?: MiniatureDropTarget) => target
    ? !target.blocked && props.onPlacePhraseInSong?.(phraseId, songId, target.trackId, target.startBars)
    : props.onPlacePhraseInSong?.(phraseId, songId);
  const dropInstrumentInSong = (instrument: { id?: number; expression?: string }, songId: number, target?: MiniatureDropTarget) => target
    ? !target.blocked && props.onDropInstrumentInSong?.(instrument, songId, target.trackId, target.startBars)
    : props.onDropInstrumentInSong?.(instrument, songId);
  const instrumentById = (id?: number) => instruments().find((instrument) => instrument.id === id);
  const linkedCount = (id: number) => (props.project?.songs ?? [{ tracks: props.session.tracks }]).reduce((sum, song) =>
    sum + song.tracks.reduce((trackSum, track) => trackSum + track.clips.filter((clip) => clip.pattern_id === id).length, 0), 0);
  const positionOf = (phrase: CanvasPhrase, index: number) => dragPosition()?.id === phrase.id
    ? dragPosition()!.position
    : phrase.canvas_position ?? defaultPosition(index);
  const navigationItems = createMemo(() => {
    const query = searchQuery().trim().toLocaleLowerCase();
    return [
      ...loose().map((placement, index) => {
        const phrase = phraseById().get(placement.clip.pattern_id ?? -1);
        const instrument = instrumentById(phrase?.instrument_id);
        return { kind: "phrase" as const, id: placement.id, phraseId: phrase?.id, label: placement.clip.name ?? phrase?.name ?? `Melody ${index + 1}`, detail: instrument?.name ?? "Melody", position: placement.canvas_position, width: 204, height: 126 };
      }),
      ...songs().map((song) => ({ kind: "song" as const, id: song.id, phraseId: undefined, label: song.name, detail: "Song", position: songPosition(song), ...songRegionSize(song) })),
    ].filter((item) => !query || `${item.label} ${item.detail}`.toLocaleLowerCase().includes(query));
  });

  function centerNavigationItem(item: ReturnType<typeof navigationItems>[number], focus = false) {
    const rect = viewport.getBoundingClientRect();
    const zoom = Math.max(.8, Math.min(1, view().zoom));
    setView({ zoom, x: rect.width / 2 - (item.position.x + item.width / 2) * zoom,
      y: rect.height / 2 - (item.position.y + item.height / 2) * zoom });
    if (focus) viewport.querySelector<HTMLElement>(item.kind === "phrase" ? `[data-loose-placement="${item.id}"]` : `[data-song-drop="${item.id}"]`)?.focus({ preventScroll: true });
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
    const item = props.selectedPhraseId != null
      ? navigationItems().find((candidate) => candidate.kind === "phrase" && candidate.phraseId === props.selectedPhraseId)
      : navigationItems().find((candidate) => candidate.kind === "song" && candidate.id === props.activeSongId);
    if (!item) return;
    setNavigationBack(view()); centerNavigationItem(item, true);
  }
  function clearPhraseDwell() {
    viewport?.ownerDocument.defaultView?.clearTimeout(phraseDwellTimer);
    phraseDwellTimer = undefined; phraseDwellTarget = null; setPhraseDwellSongId(null);
  }

  function updatePhraseDwell(clientX: number, clientY: number, eventTarget?: EventTarget | null) {
    const hit = eventTarget instanceof Element ? eventTarget : viewport.ownerDocument.elementFromPoint?.(clientX, clientY);
    const raw = hit?.closest<HTMLElement>("[data-song-drop]")?.dataset.songDrop;
    const songId = raw != null && raw !== "" ? Number(raw) : NaN;
    if (!Number.isFinite(songId) || phraseDwellOpened.has(songId)) { clearPhraseDwell(); return; }
    if (phraseDwellTarget === songId) return;
    clearPhraseDwell(); phraseDwellTarget = songId; setPhraseDwellSongId(songId);
    phraseDwellTimer = viewport.ownerDocument.defaultView!.setTimeout(() => {
      if (phraseDwellTarget !== songId) return;
      phraseDwellOpened.add(songId); phraseDwellTarget = null; setPhraseDwellSongId(null);
      openSong(songId, "drag");
    }, 550);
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
    let candidate = { x: center.x - 102, y: center.y - 63 };
    const occupied = [
      ...loose().map((placement) => ({ ...placement.canvas_position, width: 216, height: 138 })),
      ...songs().map((song) => ({ ...songPosition(song), ...songRegionSize(song) })),
    ];
    for (let attempt = 0; attempt < 16; attempt++) {
      const overlaps = occupied.some((position) => candidate.x < position.x + position.width
        && candidate.x + 216 > position.x && candidate.y < position.y + position.height && candidate.y + 138 > position.y);
      if (!overlaps) return candidate;
      candidate = { x: candidate.x + 32 / current.zoom, y: candidate.y + 24 / current.zoom };
    }
    return candidate;
  }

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
  createEffect(revealSelectedPhrase);
  let knownSongIds = new Set(songs().map(({ id }) => id));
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
    if (left < 12 || top < 12 || left + 248 * current.zoom > rect.width - 12 || top + 112 * current.zoom > rect.height - 12) {
      setView({ ...current, x: rect.width / 2 - (position.x + 124) * current.zoom,
        y: rect.height / 2 - (position.y + 56) * current.zoom });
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
    props.onRegisterCanvasPointResolver((clientX, clientY) => {
      if (!active()) return null;
      const rect = viewport.getBoundingClientRect();
      if (clientX < rect.left || clientX > rect.right || clientY < rect.top || clientY > rect.bottom) return null;
      return clientToCanvas(clientX, clientY);
    });
    onCleanup(() => props.onRegisterCanvasPointResolver?.(null));
  });

  function instrumentDragStart(event: DragEvent, instrument: CanvasInstrument) {
    event.dataTransfer?.setData(INSTRUMENT_ID_MIME, String(instrument.id));
    event.dataTransfer?.setData(INSTRUMENT_EXPRESSION_MIME, instrument.expression);
    if (event.dataTransfer) event.dataTransfer.effectAllowed = "copy";
  }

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
        const song = songs().find(({ id }) => String(id) === songTarget?.dataset.songDrop);
        setSongDropPreview(song ? { songId: song.id, target: songDropAt(song, latest.x, latest.y) ?? { trackId: undefined, startBars: 0, row: song.tracks.slice(0, 4).length } } : null);
        const rect = viewport.getBoundingClientRect();
        const inside = latest.x >= rect.left && latest.x <= rect.right
          && latest.y >= rect.top && latest.y <= rect.bottom;
        if (!inside || songTarget) {
          setDropTarget(null);
          setInstrumentInsertPreview(null);
        } else {
          const phrase = phraseAtPoint(latest.x, latest.y, hit);
          const blocked = !phrase && hit instanceof Element && viewport.contains(hit)
            && !!hit.closest("button,input,select,textarea");
          setDropTarget(phrase?.[0] ?? null);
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
      setDropTarget(null);
      setSongDropPreview(null);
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
      const region = regionTarget(next.clientX, next.clientY, next.shiftKey ? 0 : .25);
      if (region?.kind === "song") {
        const song = songs().find((item) => item.id === region.songId);
        const beatsPerBar = song ? song.time_signature[0] * 4 / song.time_signature[1] : 4;
        props.onDropInstrumentInSong?.({ id: instrument.id }, region.songId, undefined, region.startBeats / beatsPerBar, region.y);
        return;
      }
      const hit = viewport.ownerDocument.elementFromPoint?.(next.clientX, next.clientY);
      const songTarget = hit?.closest<HTMLElement>("[data-song-drop]");
      const rect = viewport.getBoundingClientRect();
      const inside = next.clientX >= rect.left && next.clientX <= rect.right
        && next.clientY >= rect.top && next.clientY <= rect.bottom;
      if (songTarget || !inside) {
        const rawSongId = songTarget?.dataset.songDrop;
        const songId = Number(rawSongId);
        if (songTarget && rawSongId !== "" && rawSongId != null && Number.isFinite(songId)) {
          const song = songs().find(({ id }) => id === songId);
          const target = song && songDropAt(song, next.clientX, next.clientY);
          dropInstrumentInSong({ id: instrument.id }, songId, target);
        }
        else props.onDropInstrumentAt?.(instrument.id, next.clientX, next.clientY);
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

  function phraseDragStart(event: DragEvent, phraseId: number) {
    event.dataTransfer?.setData(PHRASE_MIME, String(phraseId));
    if (event.dataTransfer) event.dataTransfer.effectAllowed = "copyMove";
    clearPhraseDwell(); phraseDwellOpened = new Set(); activeNativePhraseDrag = phraseId;
    nativeDragDocument?.removeEventListener("dragover", nativeDocumentDragOver, true);
    nativeDragDocument?.removeEventListener("dragend", nativeDocumentDragEnd, true);
    nativeDragDocument = viewport.ownerDocument;
    nativeDragDocument.addEventListener("dragover", nativeDocumentDragOver, true);
    nativeDragDocument.addEventListener("dragend", nativeDocumentDragEnd, true);
  }

  function phraseNativeDragEnd() {
    if (activeNativePhraseDrag == null) return;
    activeNativePhraseDrag = null; clearPhraseDwell(); phraseDwellOpened.clear();
    nativeDragDocument?.removeEventListener("dragover", nativeDocumentDragOver, true);
    nativeDragDocument?.removeEventListener("dragend", nativeDocumentDragEnd, true);
    nativeDragDocument = null; props.onPhraseDragEnd?.();
  }

  onCleanup(() => cancelGesture?.());
  onCleanup(() => viewport?.ownerDocument.defaultView?.clearTimeout(semanticZoomCooldown));
  onCleanup(() => viewport?.ownerDocument.defaultView?.clearTimeout(suppressInstrumentClickTimer));
  onCleanup(() => { clearPhraseDwell(); if (activeNativePhraseDrag != null) phraseNativeDragEnd(); });

  function phraseAtPoint(clientX: number, clientY: number, eventTarget?: EventTarget | null): [number, HTMLElement] | undefined {
    const hit = (eventTarget instanceof Element ? eventTarget.closest<HTMLElement>("[data-phrase-id]") : null)
      ?? viewport.ownerDocument.elementFromPoint?.(clientX, clientY)?.closest<HTMLElement>("[data-phrase-id]");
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
    const song = [...songElements.entries()].find(([, element]) => {
      const rect = element.getBoundingClientRect();
      return rect.width > 0 && rect.height > 0 && x >= rect.left && x <= rect.right && y >= rect.top && y <= rect.bottom;
    });
    return song ?? phraseAtPoint(x, y, target);
  }

  function enterZoomTarget(id: number, element: HTMLElement): boolean {
    if (!element.hasAttribute("data-song-drop")) return enterPhrase(id, element);
    if (!props.onOpenSong || semanticZoomEntered) return false;
    semanticZoomEntered = true;
    openSong(id, "zoom");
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

  function startMove(event: PointerEvent, phrase: CanvasPhrase, index: number) {
    if (event.button !== 0 || cardControl(event.target)) return;
    event.preventDefault();
    event.stopPropagation();
    cancelGesture?.();
    const owner = viewport.ownerDocument.defaultView!;
    const start = { x: event.clientX, y: event.clientY };
    const card = event.currentTarget as HTMLElement;
    if (suppressCardClick === card) suppressCardClick = null;
    const origin = positionOf(phrase, index);
    let latest = origin;
    let moved = false;
    let ended = false;
    phraseDwellOpened = new Set(); clearPhraseDwell();
    const endDrag = () => {
      clearPhraseDwell(); setPhrasePointerGhost(null);
      if (moved && !ended) { ended = true; props.onPhraseDragEnd?.(); }
    };
    const move = (next: PointerEvent) => {
      if (next.pointerId !== event.pointerId) return;
      const zoom = view().zoom;
      latest = { x: origin.x + (next.clientX - start.x) / zoom, y: origin.y + (next.clientY - start.y) / zoom };
      moved ||= cardDragStarted(start, next);
      setDragPosition({ id: phrase.id, position: latest });
      if (moved) {
        setPhrasePointerGhost({ id: phrase.id, title: phraseTitle(phrase, index), x: next.clientX, y: next.clientY });
        props.onPhraseDragMove?.(phrase.id, next.clientX, next.clientY);
        const hit = viewport.ownerDocument.elementFromPoint?.(next.clientX, next.clientY);
        const songTarget = hit?.closest<HTMLElement>("[data-song-drop]");
        const song = songs().find(({ id }) => String(id) === songTarget?.dataset.songDrop);
        setSongDropPreview(song ? { songId: song.id, target: songDropAt(song, next.clientX, next.clientY) ?? { trackId: undefined, startBars: 0, row: song.tracks.slice(0, 4).length } } : null);
        updatePhraseDwell(next.clientX, next.clientY, hit);
      }
    };
    const finish = (next: PointerEvent) => {
      if (next.pointerId !== event.pointerId) return;
      owner.removeEventListener("pointermove", move);
      owner.removeEventListener("pointerup", finish);
      owner.removeEventListener("pointercancel", cancel);
      owner.removeEventListener("blur", cancel);
      owner.removeEventListener("keydown", key, true);
      cancelGesture = undefined;
      setDragPosition(null);
      setSongDropPreview(null);
      endDrag();
      if (moved) {
        suppressNextCardClick(card);
        const hit = viewport.ownerDocument.elementFromPoint?.(next.clientX, next.clientY);
        const songTarget = hit?.closest<HTMLElement>("[data-song-drop]");
        if (songTarget) {
          const rawSongId = songTarget.dataset.songDrop;
          const songId = Number(rawSongId);
          if (rawSongId !== "" && rawSongId != null && Number.isFinite(songId)) {
            const song = songs().find(({ id }) => id === songId);
            const target = song && songDropAt(song, next.clientX, next.clientY);
            placePhraseInSong(phrase.id, songId, target);
          }
          else props.onDropPhraseAt?.(phrase.id, next.clientX, next.clientY);
          return;
        }
        const rect = viewport.getBoundingClientRect();
        const inside = next.clientX >= rect.left && next.clientX <= rect.right && next.clientY >= rect.top && next.clientY <= rect.bottom;
        if (inside) props.onMovePhrase(phrase.id, latest);
        else props.onDropPhraseAt?.(phrase.id, next.clientX, next.clientY);
      } else {
        card.focus({ preventScroll: true });
        props.onSelectPhrase?.(phrase.id);
      }
    };
    const cancel = () => {
      owner.removeEventListener("pointermove", move);
      owner.removeEventListener("pointerup", finish);
      owner.removeEventListener("pointercancel", cancel);
      owner.removeEventListener("blur", cancel);
      owner.removeEventListener("keydown", key, true);
      cancelGesture = undefined;
      suppressNextCardClick(card, true);
      setDragPosition(null);
      setSongDropPreview(null);
      endDrag();
    };
    const key = (next: KeyboardEvent) => {
      if (next.key !== "Escape") return;
      next.preventDefault();
      next.stopImmediatePropagation();
      cancel();
    };
    owner.addEventListener("pointermove", move);
    owner.addEventListener("pointerup", finish);
    owner.addEventListener("pointercancel", cancel);
    owner.addEventListener("blur", cancel);
    owner.addEventListener("keydown", key, true);
    cancelGesture = cancel;
  }

  function startSongMove(event: PointerEvent, song: SongDocument) {
    if (event.button !== 0 || cardControl(event.target)) return;
    event.preventDefault(); event.stopPropagation();
    cancelGesture?.();
    const owner = viewport.ownerDocument.defaultView!;
    const start = { x: event.clientX, y: event.clientY };
    const origin = songPosition(song);
    const card = event.currentTarget as HTMLElement;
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
      if (moved) { suppressNextCardClick(card); props.onMoveSong?.(song.id, latest); }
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

  function panCanvas(event: PointerEvent) {
    if (event.button !== 1 && !(event.button === 0 && (event.altKey || event.target === viewport))) return;
    event.preventDefault();
    cancelGesture?.();
    const owner = viewport.ownerDocument.defaultView!;
    const start = { x: event.clientX, y: event.clientY };
    const origin = view();
    const move = (next: PointerEvent) => {
      if (next.pointerId !== event.pointerId) return;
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
    if (!occurrenceMode() && event.deltaY < 0 && nextZoom >= 1.65 && target && enterZoomTarget(...target)) {
      setView({ ...current, zoom: 1 });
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
    props.onRegisterInstrumentDrop((expression, clientX, clientY) => {
      const region = regionTarget(clientX, clientY);
      if (region?.kind === "song") {
        const song = songs().find((item) => item.id === region.songId);
        const beatsPerBar = song ? song.time_signature[0] * 4 / song.time_signature[1] : 4;
        props.onDropInstrumentInSong?.({ expression }, region.songId, undefined, region.startBeats / beatsPerBar, region.y);
        return true;
      }
      const songTarget = viewport.ownerDocument.elementFromPoint?.(clientX, clientY)?.closest<HTMLElement>("[data-song-drop]");
      const rawSongId = songTarget?.dataset.songDrop;
      const songId = Number(rawSongId);
      if (songTarget && rawSongId !== "" && rawSongId != null && Number.isFinite(songId)) {
        const song = songs().find(({ id }) => id === songId);
        const target = song && songDropAt(song, clientX, clientY);
        dropInstrumentInSong({ expression }, songId, target);
        return true;
      }
      const rect = viewport.getBoundingClientRect();
      if (clientX < rect.left || clientX > rect.right || clientY < rect.top || clientY > rect.bottom) return false;
      const phrase = phraseAtPoint(clientX, clientY);
      if (phrase) {
        props.onAssignInstrumentExpression?.(phrase[0], expression);
      } else {
        if (!props.onDropInstrumentExpression) return false;
        props.onDropInstrumentExpression(expression, clientToCanvas(clientX, clientY));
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
        setView({ ...startView, zoom: 1 });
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
    const rawInstrumentId = event.dataTransfer?.getData(INSTRUMENT_ID_MIME) ?? "";
    const instrumentId = Number(rawInstrumentId);
    const hasInstrument = rawInstrumentId !== "" && Number.isFinite(instrumentId);
    const expression = event.dataTransfer?.getData(INSTRUMENT_EXPRESSION_MIME);
    if (!hasInstrument && !expression) return;
    event.preventDefault();
    const target = regionTarget(event.clientX, event.clientY);
    if (target?.kind === "song") {
      const song = songs().find((item) => item.id === target.songId);
      const beatsPerBar = song ? song.time_signature[0] * 4 / song.time_signature[1] : 4;
      props.onDropInstrumentInSong?.(hasInstrument ? { id: instrumentId } : { expression: expression! }, target.songId, undefined, target.startBeats / beatsPerBar, target.y);
      return;
    }
    const position = clientToCanvas(event.clientX, event.clientY);
    if (hasInstrument) props.onCreatePhrase(instrumentId, position);
    else if (expression) props.onDropInstrumentExpression?.(expression, position);
  }

  function moveWithKeyboard(event: KeyboardEvent, phrase: CanvasPhrase, index: number) {
    // Card shortcuts belong to the focused card, never its rename field or
    // nested action buttons (whose keys retain their native behavior).
    if (event.target !== event.currentTarget) return;
    const directions: Record<string, CanvasPosition> = { ArrowLeft: { x: -1, y: 0 }, ArrowRight: { x: 1, y: 0 }, ArrowUp: { x: 0, y: -1 }, ArrowDown: { x: 0, y: 1 } };
    if (event.key === "F2" && props.onRenamePhrase) {
      event.preventDefault(); event.stopPropagation(); startRename(phrase, index);
    } else if (directions[event.key]) {
      event.preventDefault(); event.stopPropagation();
      const amount = event.shiftKey ? 20 : 4;
      const current = positionOf(phrase, index);
      props.onMovePhrase(phrase.id, { x: current.x + directions[event.key].x * amount, y: current.y + directions[event.key].y * amount });
    } else if (event.key === "Enter") {
      event.preventDefault(); event.stopPropagation(); openPhrase(phrase.id);
    } else if (event.key === " ") {
      event.preventDefault(); event.stopPropagation(); props.onAuditionPhrase(phrase.id);
    }
  }

  function startRename(phrase: CanvasPhrase, index: number) {
    if (!props.onRenamePhrase) return;
    setRenaming({ id: phrase.id, value: phraseTitle(phrase, index) });
  }

  function finishRename(id: number, commit: boolean) {
    const active = renaming();
    if (active?.id !== id) return;
    setRenaming(null);
    const name = active.value.trim();
    if (commit && name) props.onRenamePhrase?.(id, name);
    phraseElements.get(id)?.focus({ preventScroll: true });
  }

  function finishSongRename(id: number, commit: boolean) {
    const active = renamingSong();
    if (active?.id !== id) return;
    setRenamingSong(null);
    const name = active.value.trim();
    if (commit && name) props.onRenameSong?.(id, name);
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
          <button class="icon-button ml-auto !h-7 !w-7" aria-label="Add instrument" title="Add instrument" onClick={props.onAddInstrument}><UiIcon name="plus" size={15} /></button>
        </div>
        <div class="flex-1 space-y-1 overflow-y-auto p-2">
          <For each={instruments()} fallback={<button class="w-full rounded-md border border-dashed border-(--color-border-strong) py-7 text-(--color-text-muted) hover:text-(--color-text-dim)" onClick={props.onAddInstrument} aria-label="Add your first instrument"><UiIcon name="plus" class="mx-auto" /></button>}>
            {(instrument) => (
              <div class={`instrument-row group relative flex items-center gap-2 rounded-md border px-2 py-2 transition-colors ${relationships().instrumentIds.has(instrument.id) ? "border-[#66d9b4]/60 bg-[#66d9b4]/8" : "border-transparent hover:border-(--color-border) hover:bg-white/[.025]"}`} data-instrument-id={instrument.id} data-related={relationships().instrumentIds.has(instrument.id) || undefined} onPointerDown={(event) => startInstrumentPointerDrag(event, instrument)}>
                <span draggable={typeof PointerEvent === "undefined"} onDragStart={(event) => instrumentDragStart(event, instrument)} class={`grid h-7 w-7 shrink-0 place-items-center rounded ${instrument.kind === "drums" ? "bg-[#d57e9c]/12 text-[#d57e9c]" : "bg-[#66d9b4]/12 text-[#66d9b4]"}`}><UiIcon name={instrument.kind === "drums" ? "pulse" : "wave"} size={14} /></span>
                <button class="instrument-name min-w-0 flex-1 truncate text-left text-xs font-medium text-(--color-text) focus-visible:outline-2 focus-visible:outline-(--color-accent-bright)" onClick={(event) => { if (suppressInstrumentClick === instrument.id) { event.preventDefault(); suppressInstrumentClick = null; return; } props.onEditInstrument(instrument.id); }} title={`Edit ${instrument.name}`}>{instrument.name}</button>
                <button data-no-drag class="instrument-create icon-button !h-6 !w-6" aria-label={`Create phrase with ${instrument.name}`} title="Create melody with this sound" onClick={() => props.onCreatePhrase(instrument.id, visibleCreationPosition())}><UiIcon name="plus" size={12} /></button>

              </div>
            )}
          </For>
        </div>
      </aside>

      <Show when={instrumentPointerDrag()}>{(drag) => (
        <div class="pointer-events-none fixed z-[120] flex items-center gap-2 rounded-md border border-(--color-accent-bright) bg-(--color-surface) px-2 py-1.5 text-xs font-medium shadow-xl shadow-black/35" style={{ left: `${drag().x + 12}px`, top: `${drag().y + 12}px` }}>
          <UiIcon name={drag().instrument.kind === "drums" ? "pulse" : "wave"} size={13} />
          <span>{drag().instrument.name}</span>
        </div>
      )}</Show>
      <Show when={phrasePointerGhost()}>{(drag) => (
        <div class="pointer-events-none fixed z-[119] flex max-w-[180px] items-center gap-2 rounded-md border border-(--color-accent-bright) bg-(--color-surface) px-2 py-1.5 text-xs font-medium shadow-xl shadow-black/35" style={{ left: `${drag().x + 14}px`, top: `${drag().y + 14}px` }} data-phrase-drag-ghost>
          <UiIcon name="pattern" size={13} /><span class="truncate">{drag().title}</span>
        </div>
      )}</Show>

      <div ref={viewport} class="relative min-w-0 flex-1 touch-none overflow-hidden bg-[radial-gradient(circle_at_center,rgba(255,255,255,.042)_1px,transparent_1px)] bg-[size:24px_24px]" tabindex="0" onPointerDown={panCanvas} onContextMenu={(event) => {
        if ((event.target as Element).closest("[data-phrase-id],[data-song-drop],button,input,[data-creation-palette]")) return;
        const position = clientToCanvas(event.clientX, event.clientY);
        setCreationPalette(null);
        openContextMenu(event, [
          instruments().length > 0 && menuItem("New melody…", () => setCreationPalette({ clientX: event.clientX, clientY: event.clientY, position })),
          props.onCreateSong && menuItem("New song", () => props.onCreateSong?.(position)),
        ]);
      }} onDblClick={(event) => {
        if ((event.target as Element).closest("[data-phrase-id],[data-song-drop],button,input,[data-creation-palette]")) return;
        event.preventDefault();
        setCreationPalette({ clientX: event.clientX, clientY: event.clientY, position: clientToCanvas(event.clientX, event.clientY) });
      }} onDragOver={(event) => { if (event.dataTransfer?.types.includes(INSTRUMENT_ID_MIME) || event.dataTransfer?.types.includes(INSTRUMENT_EXPRESSION_MIME)) event.preventDefault(); }} onDrop={onCanvasDrop} aria-label="Open phrase workspace">
        <div class="canvas-world absolute origin-top-left" data-canvas-view={overview() ? "overview" : "detail"} style={{ transform: `translate(${view().x}px, ${view().y}px) scale(${view().zoom})` }}>
          <Show when={!occurrenceMode()}><For each={[...relationships().phraseIds]}>{(id) => {
            const phrase = () => phraseById().get(id);
            const index = () => phrases().findIndex((item) => item.id === id);
            return <Show when={phrase()}>{(item) => <div data-relationship-phrase={id} class="pointer-events-none absolute h-[126px] w-[204px] rounded-lg ring-2 ring-(--color-accent-bright)/55 shadow-[0_0_18px_rgba(224,160,80,.14)]" style={{ left: `${positionOf(item(), index()).x}px`, top: `${positionOf(item(), index()).y}px`, "z-index": 19 }} />}</Show>;
          }}</For>
          <For each={[...relationships().songIds]}>{(id) => {
            const song = () => songs().find((item) => item.id === id);
            return <Show when={song()}>{(item) => <div data-relationship-song={id} class="pointer-events-none absolute h-[112px] w-[248px] rounded-xl ring-2 ring-[#7aa7ff]/55 shadow-[0_0_18px_rgba(122,167,255,.14)]" style={{ left: `${songPosition(item()).x}px`, top: `${songPosition(item()).y}px`, "z-index": 17 }} />}</Show>;
          }}</For>
          <For each={phrases().map((phrase) => phrase.id)}>
            {(phraseId, index) => {
              const phrase = createMemo(() => phraseById().get(phraseId)!);
              const instrument = () => instrumentById(phrase().instrument_id);
              const links = () => linkedCount(phrase().id);
              return (
                <article
                  data-phrase-id={phrase().id}
                  ref={(element) => { phraseElements.set(phrase().id, element); onCleanup(() => phraseElements.delete(phrase().id)); }}
                  data-auditioning={props.auditioningPhraseId === phrase().id || undefined}
                  class={`group absolute flex h-[126px] w-[204px] select-none flex-col overflow-visible rounded-lg border bg-(--color-surface) shadow-lg shadow-black/20 transition-[border-color,box-shadow,opacity] focus-within:z-30 focus-visible:outline-2 focus-visible:outline-(--color-accent-bright) ${props.auditioningPhraseId === phrase().id ? "border-[#66d9b4] shadow-[0_0_18px_rgba(102,217,180,.22)]" : props.selectedPhraseId === phrase().id ? "border-(--color-accent-bright) shadow-[0_0_0_1px_rgba(224,160,80,.18)]" : dropTarget() === phrase().id ? "border-[#66d9b4]" : "border-(--color-border-strong) hover:border-white/25"}`}
                  style={{ left: `${positionOf(phrase(), index()).x}px`, top: `${positionOf(phrase(), index()).y}px`, "z-index": dragPosition()?.id === phrase().id ? 40 : props.selectedPhraseId === phrase().id ? 20 : undefined, "pointer-events": phrasePointerGhost()?.id === phrase().id ? "none" : undefined }}
                  tabindex="0"
                  aria-label={`${phraseTitle(phrase(), index())}, ${phrase().notes.length} notes`}
                  onKeyDown={(event) => moveWithKeyboard(event, phrase(), index())}
                  onClick={(event) => { if (shouldOpenCardClick(event, event.currentTarget)) openPhrase(phrase().id); }}
                  onPointerDown={(event) => startMove(event, phrase(), index())}
                  onDragOver={(event) => { if (event.dataTransfer?.types.includes(INSTRUMENT_ID_MIME) || event.dataTransfer?.types.includes(INSTRUMENT_EXPRESSION_MIME)) { event.preventDefault(); event.stopPropagation(); setDropTarget(phrase().id); } }}
                  onDragLeave={() => setDropTarget(null)}
                  onDrop={(event) => { const raw = event.dataTransfer?.getData(INSTRUMENT_ID_MIME) ?? ""; const id = Number(raw); const expression = event.dataTransfer?.getData(INSTRUMENT_EXPRESSION_MIME) ?? ""; if (raw !== "" && Number.isFinite(id)) { event.preventDefault(); event.stopPropagation(); props.onAssignInstrument(phrase().id, id); } else if (expression) { event.preventDefault(); event.stopPropagation(); props.onAssignInstrumentExpression?.(phrase().id, expression); } setDropTarget(null); }}
                >
                  <header class="canvas-detail-controls flex h-9 shrink-0 items-center gap-1.5 rounded-t-lg border-b border-(--color-border) px-2">
                    <span draggable={typeof PointerEvent === "undefined"} onDragStart={(event) => phraseDragStart(event, phrase().id)} onDragEnd={phraseNativeDragEnd} class="cursor-grab text-(--color-text-muted) active:cursor-grabbing" title="Drag phrase"><UiIcon name="grip" size={13} /></span>
                    <Show when={renaming()?.id === phrase().id} fallback={
                      <span class="min-w-0 flex-1 truncate text-xs font-semibold">{phraseTitle(phrase(), index())}</span>
                    }>
                      <input
                        ref={(element) => queueMicrotask(() => { element.focus(); element.select(); })}
                        class="h-6 min-w-0 flex-1 rounded border border-(--color-accent-bright) bg-black/20 px-1.5 text-xs font-semibold outline-none"
                        aria-label={`Rename ${phraseTitle(phrase(), index())}`}
                        value={renaming()!.value}
                        onInput={(event) => setRenaming({ id: phrase().id, value: event.currentTarget.value })}
                        onKeyDown={(event) => {
                          if (event.key === "Enter") { event.preventDefault(); event.stopPropagation(); finishRename(phrase().id, true); }
                          else if (event.key === "Escape") { event.preventDefault(); event.stopPropagation(); finishRename(phrase().id, false); }
                        }}
                        onBlur={() => finishRename(phrase().id, true)}
                        onDblClick={(event) => event.stopPropagation()}
                      />
                    </Show>
                    <Show when={links() > 0}><button class="rounded px-0.5 font-mono text-[9px] tabular text-(--color-text-muted) hover:bg-white/6 hover:text-(--color-text)" aria-label={`Show uses of ${phraseTitle(phrase(), index())}`} title={`${links()} placement${links() === 1 ? "" : "s"}; see where edits apply`} onClick={(event) => { event.stopPropagation(); props.onShowPhraseUsage?.(phrase().id); }}>↗{links()}</button></Show>
                    <Show when={props.onRenamePhrase && renaming()?.id !== phrase().id}>
                      <button class="grid h-5 w-5 place-items-center rounded font-mono text-[8px] text-(--color-text-muted) opacity-0 hover:bg-white/7 hover:text-(--color-text) group-hover:opacity-100 group-focus-within:opacity-100" aria-label={`Rename ${phraseTitle(phrase(), index())}`} title="Rename (F2)" onClick={() => startRename(phrase(), index())}>Aa</button>
                    </Show>
                  </header>
                  <div class="canvas-detail-preview flex-1 overflow-hidden px-2 pt-1 text-(--color-accent-bright)"><MiniNotes notes={phrase().notes} length={phrase().length_beats} audio={!!phrase().audio} /></div>
                  <footer class="canvas-detail-controls flex h-8 shrink-0 items-center overflow-hidden rounded-b-lg border-t border-(--color-border) px-1.5">
                    <button aria-label={`Edit sound for ${phraseTitle(phrase(), index())}`} title={props.onChoosePhraseSound ? "Choose phrase sound" : "Edit shared sound"} disabled={!instrument() && !props.onChoosePhraseSound} onClick={() => { if (props.onChoosePhraseSound) props.onChoosePhraseSound(phrase().id); else { const sound = instrument(); if (sound) props.onEditInstrument(sound.id); } }} class={`max-w-[72px] truncate rounded px-1.5 py-0.5 text-[9px] ${instrument() ? "bg-[#66d9b4]/10 text-[#8ee7cc]" : "border border-dashed border-(--color-border-strong) text-(--color-text-muted)"}`}>{instrument()?.name ?? "choose sound"}</button>
                    <button class="icon-button !h-5 !w-5 opacity-0 group-hover:opacity-100 group-focus-within:opacity-100" aria-label={`Make sound private for ${phraseTitle(phrase(), index())}`} title="Create private sound" disabled={!instrument()} onClick={() => props.onMakeInstrumentPrivate(phrase().id)}><UiIcon name="duplicate" size={10} /></button>
                    <div class={`ml-auto flex transition-opacity ${props.selectedPhraseId === phrase().id ? "opacity-100" : "opacity-0 group-hover:opacity-100 group-focus-within:opacity-100"}`}>
                      <button class="icon-button !h-6 !w-6" aria-label={`Audition ${phraseTitle(phrase(), index())}`} title="Audition (Space)" onClick={() => props.onAuditionPhrase(phrase().id)}><UiIcon name={props.auditioningPhraseId === phrase().id ? "stop" : "play"} size={12} /></button>
                      <button class="icon-button !h-6 !w-6" aria-label={`Edit ${phraseTitle(phrase(), index())}`} title="Edit (Enter)" onClick={() => openPhrase(phrase().id)}><UiIcon name="notes" size={12} /></button>
                      <button class="icon-button !h-6 !w-6" aria-label={`Place ${phraseTitle(phrase(), index())} in arrangement`} title="Place in arrangement" onClick={() => props.onPlacePhrase(phrase().id)}><UiIcon name="chevronRight" size={12} /></button>
                      <button class="icon-button !h-6 !w-6" aria-label={`Duplicate ${phraseTitle(phrase(), index())}`} title="Create variation" onClick={() => props.onDuplicatePhrase(phrase().id)}><UiIcon name="duplicate" size={12} /></button>
                    </div>
                  </footer>
                </article>
              );
            }}
          </For>
          <For each={songs()}>{(song) => (
            <article
              data-song-drop={song.id}
              ref={(element) => { songElements.set(song.id, element); onCleanup(() => songElements.delete(song.id)); }}
              class={`group absolute flex h-[112px] w-[248px] flex-col overflow-visible rounded-xl border bg-[#101318]/95 shadow-xl shadow-black/25 transition-[border-color,opacity] focus-within:z-30 ${phraseDwellSongId() === song.id ? "border-(--color-accent-bright)" : props.activeSongId === song.id ? "border-[#7aa7ff] shadow-[0_0_0_1px_rgba(122,167,255,.16)]" : "border-white/12 hover:border-white/24"}`}
              style={{ left: `${songPosition(song).x}px`, top: `${songPosition(song).y}px`, "z-index": songDragPosition()?.id === song.id ? 40 : props.activeSongId === song.id ? 18 : 2 }}
              tabindex="0"
              aria-label={`${song.name}, song`}
              onPointerDown={(event) => startSongMove(event, song)}
              onClick={(event) => { if (shouldOpenCardClick(event, event.currentTarget)) openSong(song.id); }}
              onKeyDown={(event) => {
                if (event.target !== event.currentTarget) return;
                if (event.key === "Enter") { event.preventDefault(); openSong(song.id); }
                else if (event.key === "F2" && props.onRenameSong) { event.preventDefault(); setRenamingSong({ id: song.id, value: song.name }); }
              }}
              onDragOver={(event) => { if (event.dataTransfer?.types.includes(PHRASE_MIME) || event.dataTransfer?.types.includes(INSTRUMENT_ID_MIME) || event.dataTransfer?.types.includes(INSTRUMENT_EXPRESSION_MIME)) { event.preventDefault(); event.stopPropagation(); const target = songDropAt(song, event.clientX, event.clientY); if (target) setSongDropPreview({ songId: song.id, target }); } }}
              onDragLeave={(event) => { if (!event.currentTarget.contains(event.relatedTarget as Node | null)) { setSongDropPreview(null); if (phraseDwellSongId() === song.id) clearPhraseDwell(); } }}
              onDrop={(event) => {
                const phraseId = Number(event.dataTransfer?.getData(PHRASE_MIME));
                const rawInstrument = event.dataTransfer?.getData(INSTRUMENT_ID_MIME) ?? "";
                const expression = event.dataTransfer?.getData(INSTRUMENT_EXPRESSION_MIME) ?? "";
                const target = songDropAt(song, event.clientX, event.clientY);
                if (event.dataTransfer?.getData(PHRASE_MIME) && Number.isFinite(phraseId)) placePhraseInSong(phraseId, song.id, target);
                else if (rawInstrument !== "" && Number.isFinite(Number(rawInstrument))) dropInstrumentInSong({ id: Number(rawInstrument) }, song.id, target);
                else if (expression) dropInstrumentInSong({ expression }, song.id, target);
                setSongDropPreview(null);
                if (activeNativePhraseDrag != null) phraseNativeDragEnd();
                event.preventDefault(); event.stopPropagation();
              }}
            >
              <Show when={phraseDwellSongId() === song.id}><span class="pointer-events-none absolute inset-x-0 top-0 z-10 h-0.5 origin-left bg-(--color-accent-bright)" style={{ animation: "phrase-song-dwell 550ms linear forwards" }} /></Show>
              <header class="canvas-detail-controls flex h-9 items-center gap-2 overflow-hidden rounded-t-xl border-b border-white/8 px-2">
                <span class="grid h-6 w-5 cursor-grab place-items-center text-(--color-text-muted) active:cursor-grabbing" aria-label={`Move ${song.name}`}><UiIcon name="grip" size={13} /></span>
                <Show when={renamingSong()?.id === song.id} fallback={
                  <button data-card-surface class="min-w-0 flex-1 truncate text-left text-xs font-semibold">{song.name}</button>
                }>
                  <input ref={(element) => queueMicrotask(() => { element.focus(); element.select(); })} class="h-6 min-w-0 flex-1 rounded border border-[#7aa7ff] bg-black/20 px-1.5 text-xs outline-none" aria-label={`Rename song ${song.name}`} value={renamingSong()!.value}
                    onInput={(event) => setRenamingSong({ id: song.id, value: event.currentTarget.value })}
                    onKeyDown={(event) => { if (event.key === "Enter") { event.preventDefault(); finishSongRename(song.id, true); } else if (event.key === "Escape") { event.preventDefault(); finishSongRename(song.id, false); } event.stopPropagation(); }}
                    onBlur={() => finishSongRename(song.id, true)} />
                </Show>
                <Show when={props.onRenameSong && renamingSong()?.id !== song.id}><button class="grid h-6 w-6 place-items-center rounded font-mono text-[8px] text-(--color-text-muted) opacity-0 group-hover:opacity-100 group-focus-within:opacity-100" aria-label={`Rename song ${song.name}`} onClick={() => setRenamingSong({ id: song.id, value: song.name })}>Aa</button></Show>
                <Show when={props.onAuditionSong}>
                  <button class="icon-button !h-6 !w-6" aria-label={`${props.auditioningSongId === song.id ? "Stop" : "Audition"} ${song.name}`} title="Audition song" onClick={(event) => { event.stopPropagation(); props.onAuditionSong?.(song.id); }}><UiIcon name={props.auditioningSongId === song.id ? "stop" : "play"} size={11} /></button>
                </Show>
                <Show when={song.tracks.length > 0}>
                  <span class="font-mono text-[8px] text-(--color-text-muted)" title={`${song.tracks.length} track${song.tracks.length === 1 ? "" : "s"}`}>{song.tracks.length}T</span>
                </Show>
              </header>
              <button data-card-surface data-song-miniature={song.id} class="canvas-song-preview relative grid flex-1 overflow-hidden rounded-b-xl px-3 py-2 text-left" style={{ "grid-template-rows": `repeat(${Math.min(4, song.tracks.filter((track) => !track.is_group).length) + 1}, minmax(0, 1fr))`, gap: "3px" }} aria-label={`Open ${song.name}`}>
                <For each={song.tracks.filter((track) => !track.is_group).slice(0, 4)}>{(track, trackIndex) => (
                  <div class={`relative min-h-[4px] rounded-sm ${track.locked ? "bg-white/[.025] opacity-45" : "bg-white/[.035]"}`}>
                    <For each={track.clips.slice(0, 8)}>{(clip) => <span class="absolute inset-y-[1px] rounded-sm bg-[#7aa7ff]/45" style={{ left: `${Math.min(96, clip.start_bars / songVisibleBars(song) * 100)}%`, width: `${Math.max(3, Math.min(35, clip.length_bars / songVisibleBars(song) * 100))}%`, opacity: `${.85 - trackIndex() * .1}` }} />}</For>
                  </div>
                )}</For>
                <div class="grid min-h-[4px] place-items-center rounded-sm border border-dashed border-white/8 text-white/20"><UiIcon name="plus" size={8} /></div>
                <Show when={props.songPositionBars?.[song.id] != null}><span class="pointer-events-none absolute inset-y-2 w-px bg-white/55" style={{ left: `${Math.min(100, props.songPositionBars![song.id] / songVisibleBars(song) * 100)}%` }} /></Show>
                <Show when={songDropPreview()?.songId === song.id}><span data-song-drop-preview class={`pointer-events-none absolute rounded-sm border ${songDropPreview()!.target.blocked ? "border-[#d57e9c] bg-[#d57e9c]/12" : "border-[#66d9b4] bg-[#66d9b4]/18"}`} style={{ left: `${songDropPreview()!.target.startBars / songVisibleBars(song) * 100}%`, top: `${songDropPreview()!.target.row / (Math.min(4, song.tracks.filter((track) => !track.is_group).length) + 1) * 100}%`, width: "12%", height: `${100 / (Math.min(4, song.tracks.filter((track) => !track.is_group).length) + 1)}%` }} /></Show>
              </button>
            </article>
          )}</For>
          </Show>
          <Show when={occurrenceMode()}>
            <For each={loose()}>{(placement, index) => {
              const phrase = () => phraseById().get(placement.clip.pattern_id ?? -1);
              const label = () => placement.clip.name ?? phrase()?.name ?? `Melody ${index() + 1}`;
              const sound = () => instrumentById(phrase()?.instrument_id);
              return <article data-loose-placement={placement.id} data-phrase-id={placement.clip.pattern_id} class="group absolute flex h-[126px] w-[204px] flex-col overflow-hidden rounded-lg border border-(--color-border-strong) bg-(--color-surface) shadow-lg shadow-black/25 hover:border-(--color-accent-bright) focus-within:border-(--color-accent-bright)" style={{ left: `${placement.canvas_position.x}px`, top: `${placement.canvas_position.y}px`, "pointer-events": occurrenceDrag() ? "none" : undefined }} tabIndex={0} aria-label={`${label()}, loose occurrence`} onPointerDown={(event) => startOccurrenceMove(event, { kind: "loose", id: placement.id }, label(), placement.canvas_position)} onClick={() => { if (!suppressOccurrenceClick && placement.clip.pattern_id != null) props.onEditPhrase(placement.clip.pattern_id); }} onKeyDown={(event) => { if (event.key === "Enter" && placement.clip.pattern_id != null) { event.preventDefault(); props.onEditPhrase(placement.clip.pattern_id); } }}>
                <header class="flex h-8 shrink-0 items-center gap-2 border-b border-(--color-border) px-2"><UiIcon name="grip" size={12} class="text-(--color-text-muted)" /><span class="min-w-0 flex-1 truncate text-xs font-semibold">{label()}</span><span class="text-[9px] text-(--color-text-dim)">Free</span></header>
                <div class="flex-1 overflow-hidden px-2 pt-1 text-(--color-accent-bright)"><MiniNotes notes={phrase()?.notes ?? placement.clip.notes} length={placement.clip.length_bars * placement.beats_per_bar} audio={!!placement.clip.audio} /></div>
                <footer class="flex h-8 shrink-0 items-center gap-2 border-t border-(--color-border) px-2"><span class="min-w-0 flex-1 truncate text-[10px] text-[#8ee7cc]">{sound()?.name ?? "Sound"}</span><span class="text-[9px] text-(--color-text-muted)">{Math.round(placement.clip.length_bars * placement.beats_per_bar * 10) / 10} beats</span></footer>
              </article>;
            }}</For>
            <For each={songs()}>{(song) => <SongRegion song={{ ...song, canvas_position: songPosition(song) }} patterns={phrases()} instruments={instruments()} active={props.activeSongId === song.id} playing={props.auditioningSongId === song.id} playheadBars={props.songPositionBars?.[song.id]} onFocus={focusSongRegion} onOpen={(id) => openSong(id)} onPlay={props.onAuditionSong} onRename={props.onRenameSong} onMove={(_id, event) => startSongMove(event, song)} onPlacementPointerDown={(source, event) => {
              const clip = song.tracks.find((track) => track.id === source.trackId)?.clips.find((item) => item.id === source.clipId);
              if (!clip) return;
              const name = clip.name ?? phraseById().get(clip.pattern_id ?? -1)?.name ?? "Melody";
              const trackIndex = song.tracks.filter((item) => !item.is_group).findIndex((item) => item.id === source.trackId);
              const origin = { x: songPosition(song).x + SONG_REGION_CONTENT_PADDING + clip.start_bars * SONG_REGION_PX_PER_BAR, y: songPosition(song).y + SONG_REGION_HEADER_HEIGHT + SONG_REGION_RULER_HEIGHT + songRegionClipY(clip, Math.max(0, trackIndex)) };
              startOccurrenceMove(event, { kind: "song", ...source }, name, origin);
            }} onEditPlacement={(source) => props.onEditSongPlacement?.(source.songId, source.trackId, source.clipId)} onRepeatPlacement={(source) => {
              const clip = song.tracks.find((track) => track.id === source.trackId)?.clips.find((item) => item.id === source.clipId);
              if (clip) props.onTransferPlacement?.({ kind: "song", ...source }, { kind: "song", songId: source.songId, startBeats: (clip.start_bars + clip.length_bars) * (song.time_signature[0] * 4 / song.time_signature[1]), y: songRegionClipY(clip, Math.max(0, song.tracks.filter((item) => !item.is_group).findIndex((item) => item.id === source.trackId))) }, "repeat");
            }} onSeek={props.onSeekSong} />}</For>
            <Show when={occurrenceDrag()?.target?.kind === "song" ? occurrenceDrag()?.target as Extract<PlacementTarget, { kind: "song" }> : undefined}>{(target) => {
              const song = () => songs().find((item) => item.id === target().songId);
              return <Show when={song()}>{(item) => <div data-song-drop-preview class="pointer-events-none absolute z-50 min-h-[42px] min-w-[86px] rounded-md border border-[#66d9b4] bg-[#66d9b4]/15 px-2 py-1 text-[10px] text-[#a8f3dc] shadow-lg" style={{ left: `${songPosition(item()).x + SONG_REGION_CONTENT_PADDING + target().startBeats / (item().time_signature[0] * 4 / item().time_signature[1]) * SONG_REGION_PX_PER_BAR}px`, top: `${songPosition(item()).y + SONG_REGION_HEADER_HEIGHT + SONG_REGION_RULER_HEIGHT + target().y}px` }}>{occurrenceDrag()!.mode === "copy" ? "Copy" : "Move"} · bar {Math.round(target().startBeats / (item().time_signature[0] * 4 / item().time_signature[1]) * 4) / 4 + 1}</div>}</Show>;
            }}</Show>
          </Show>
          <Show when={instrumentInsertPreview()}>{(position) => (
            <div data-instrument-drop-preview="canvas" class="pointer-events-none absolute h-[126px] w-[204px] rounded-lg border border-dashed border-[#66d9b4]/80 bg-[#66d9b4]/6 shadow-[0_0_24px_rgba(102,217,180,.08)]" style={{ left: `${position().x}px`, top: `${position().y}px` }} aria-hidden="true" />
          )}</Show>
        </div>
        <Show when={phrases().length === 0 && songs().length === 0}>
          <div class="pointer-events-none absolute inset-0 grid place-items-center">
            <div class="grid h-28 w-44 place-items-center rounded-xl border border-dashed border-(--color-border-strong) text-(--color-text-muted)"><div class="text-center"><UiIcon name="sound" size={22} class="mx-auto mb-2" /><span class="text-[11px]">Drag a sound here</span></div></div>
          </div>
        </Show>
        <Show when={searchOpen()}>
          <div class="absolute right-3 top-3 z-[90] w-[300px] overflow-hidden rounded-lg border border-(--color-border-strong) bg-(--color-surface) shadow-xl shadow-black/40" role="dialog" aria-label="Find an idea" onKeyDown={(event) => {
            event.stopPropagation();
            if (event.key === "ArrowDown" || event.key === "ArrowUp") {
              event.preventDefault();
              const items = navigationItems(); if (!items.length) return;
              const next = (searchIndex() + (event.key === "ArrowDown" ? 1 : -1) + items.length) % items.length;
              setSearchIndex(next); centerNavigationItem(items[next]);
            } else if (event.key === "Enter") {
              event.preventDefault();
              const item = navigationItems()[searchIndex()];
              if (item) { const origin = searchOrigin(); if (origin) setNavigationBack(origin); centerNavigationItem(item, true); closeSearch(false); }
            } else if (event.key === "Escape") { event.preventDefault(); closeSearch(true); }
          }}>
            <div class="flex h-10 items-center gap-2 border-b border-(--color-border) px-2.5">
              <UiIcon name="search" size={14} class="text-(--color-text-muted)" />
              <input ref={(element) => queueMicrotask(() => element.focus())} class="min-w-0 flex-1 bg-transparent text-xs outline-none placeholder:text-(--color-text-muted)" aria-label="Search phrases and songs" placeholder="Phrase, song, or sound" value={searchQuery()} onInput={(event) => { setSearchQuery(event.currentTarget.value); setSearchIndex(0); }} />
              <button class="icon-button !h-7 !w-7" aria-label="Close idea search" title="Close and restore view" onClick={() => closeSearch(true)}><UiIcon name="close" size={12} /></button>
            </div>
            <div class="max-h-[280px] overflow-y-auto p-1.5" role="listbox" aria-label="Ideas">
              <For each={navigationItems()} fallback={<div class="px-3 py-5 text-center text-[10px] text-(--color-text-muted)">No matching ideas</div>}>{(item, index) => (
                <button role="option" aria-selected={index() === searchIndex()} class={`flex h-10 w-full items-center gap-2 rounded px-2 text-left ${index() === searchIndex() ? "bg-white/8 text-(--color-text)" : "text-(--color-text-dim) hover:bg-white/5"}`} onPointerMove={() => setSearchIndex(index())} onClick={() => { const origin = searchOrigin(); if (origin) setNavigationBack(origin); centerNavigationItem(item, true); closeSearch(false); }}>
                  <UiIcon name={item.kind === "phrase" ? "pattern" : "grid"} size={14} class={item.kind === "phrase" ? "text-(--color-accent-bright)" : "text-[#7aa7ff]"} />
                  <span class="min-w-0 flex-1 truncate text-xs font-medium">{item.label}</span><span class="max-w-[92px] truncate text-[9px] text-(--color-text-muted)">{item.detail}</span>
                </button>
              )}</For>
            </div>
          </div>
        </Show>
        <Show when={overview() && !searchOpen()}>
          <nav class="absolute left-3 top-3 z-[65] flex max-h-[min(280px,calc(100%_-_96px))] w-[min(190px,calc(100%_-_24px))] flex-col overflow-hidden rounded-lg border border-(--color-border-strong) bg-(--color-surface)/95 shadow-xl shadow-black/30" aria-label="Canvas overview navigator">
            <div class="flex h-8 shrink-0 items-center gap-2 border-b border-(--color-border) px-2 text-[10px] font-semibold"><UiIcon name="expand" size={12} /><span class="flex-1">Overview · {navigationItems().length} ideas</span><button class="icon-button !h-6 !w-6" aria-label="Search all ideas" onClick={openSearch}><UiIcon name="search" size={11} /></button></div>
            <div class="min-h-0 overflow-y-auto p-1">
              <For each={navigationItems()}>{(item) => <button class={`flex h-7 w-full items-center gap-1.5 rounded px-1.5 text-left text-[10px] hover:bg-white/6 ${item.kind === "phrase" && item.id === props.selectedPhraseId || item.kind === "song" && item.id === props.activeSongId ? "bg-white/8 text-(--color-text)" : "text-(--color-text-dim)"}`} aria-label={`Focus ${item.label}`} onClick={() => { setNavigationBack(view()); centerNavigationItem(item, true); }}><UiIcon name={item.kind === "phrase" ? "pattern" : "grid"} size={11} class={item.kind === "phrase" ? "text-(--color-accent-bright)" : "text-[#7aa7ff]"} /><span class="min-w-0 flex-1 truncate">{item.label}</span><span class="max-w-14 truncate text-[8px] text-(--color-text-muted)">{item.detail}</span></button>}</For>
            </div>
          </nav>
        </Show>
        <Show when={creationPalette()}>{(palette) => {
          const rect = () => viewport.getBoundingClientRect();
          return <div data-creation-palette class="absolute z-[80] grid max-h-[200px] w-[min(320px,calc(100%-16px))] grid-cols-2 gap-1 overflow-y-auto rounded-lg border border-(--color-border-strong) bg-(--color-surface) p-1.5 shadow-xl shadow-black/35" style={{ left: `${Math.max(8, Math.min(rect().width - 320, palette().clientX - rect().left))}px`, top: `${Math.max(8, Math.min(rect().height - 80, palette().clientY - rect().top))}px` }} role="toolbar" aria-label="Create at pointer">
            <For each={instruments()}>{(instrument) => <button class="flex h-9 min-w-0 items-center gap-2 rounded px-2 text-left text-[10px] text-(--color-text-dim) hover:bg-white/6 hover:text-(--color-text) focus-visible:outline-2 focus-visible:outline-(--color-accent-bright)" aria-label={`Create phrase with ${instrument.name} here`} title={instrument.name} onClick={() => { const position = palette().position; setCreationPalette(null); props.onCreatePhrase(instrument.id, position); }}><span class={instrument.kind === "drums" ? "text-[#d57e9c]" : "text-[#66d9b4]"}><UiIcon name={instrument.kind === "drums" ? "pulse" : "wave"} size={14} /></span><span class="truncate">{instrument.name}</span></button>}</For>
            <Show when={props.onCreateSong}><button class="flex h-9 min-w-0 items-center gap-2 rounded px-2 text-left text-[10px] text-[#7aa7ff] hover:bg-white/6 focus-visible:outline-2 focus-visible:outline-(--color-accent-bright)" aria-label="Create song here" title="New song" onClick={() => { const position = palette().position; setCreationPalette(null); props.onCreateSong?.(position); }}><UiIcon name="plus" size={14} /><span>New song</span></button></Show>
          </div>;
        }}</Show>
        <Show when={selectedPhrase()}>{(phrase) => {
          const index = () => phrases().findIndex(({ id }) => id === phrase().id);
          const instrument = () => instrumentById(phrase().instrument_id);
          return <div data-selected-toolbar class="absolute bottom-12 left-3 z-[70] flex min-h-9 max-w-[calc(100%_-_24px)] flex-wrap items-center gap-1 rounded-lg border border-(--color-border-strong) bg-(--color-surface)/95 px-1.5 py-1 shadow-lg shadow-black/25" aria-label={`Actions for ${phraseTitle(phrase(), index())}`}>
            <span class="max-w-32 truncate px-1.5 text-[10px] font-semibold">{phraseTitle(phrase(), index())}</span>
            <span class="hidden h-5 items-center rounded bg-(--color-accent-bright)/10 px-1.5 text-[9px] text-(--color-accent-bright) sm:flex" title="Melody notes are shared by every placement">Shared notes</span>
            <button disabled={!props.onChoosePhraseSound} class="hidden h-5 max-w-28 truncate rounded bg-[#66d9b4]/10 px-1.5 text-[9px] text-[#8ee7cc] disabled:opacity-55 sm:block" aria-label={`Choose sound for ${phraseTitle(phrase(), index())}`} title="Sound is chosen separately from the shared notes" onClick={() => props.onChoosePhraseSound?.(phrase().id)}>{instrument()?.name ?? "Choose sound"}</button>
            <button class={`flex h-7 items-center gap-1 rounded px-1.5 text-[9px] ${props.auditioningPhraseId === phrase().id ? "bg-[#66d9b4]/15 text-[#8ee7cc]" : "text-(--color-text-muted) hover:bg-white/6"}`} aria-label={`Play selected ${phraseTitle(phrase(), index())}`} onClick={() => props.onAuditionPhrase(phrase().id)}><UiIcon name={props.auditioningPhraseId === phrase().id ? "stop" : "play"} size={12} /><Show when={props.auditioningPhraseId === phrase().id}><span>Playing</span></Show></button>
            <button class="icon-button !h-7 !w-7" aria-label={`Edit selected ${phraseTitle(phrase(), index())}`} onClick={() => openPhrase(phrase().id)}><UiIcon name="notes" size={12} /></button>
            <button class="icon-button !h-7 !w-7" aria-label={`Show connections for ${phraseTitle(phrase(), index())}`} onClick={() => props.onShowPhraseUsage?.(phrase().id)}><UiIcon name="marker" size={12} /></button>
          </div>;
        }}</Show>
        <div class="absolute bottom-3 right-3 flex items-center gap-1 rounded bg-black/25 p-1 text-(--color-text-muted)">
          <Show when={navigationBack()}><button class="icon-button !h-7 !w-7 hover:text-(--color-text)" aria-label="Back to previous canvas view" title="Back to previous view" onClick={() => { const previous = navigationBack(); if (previous) setView(previous); setNavigationBack(null); }}><UiIcon name="undo" size={13} /></button></Show>
          <button class="icon-button !h-7 !w-7 hover:text-(--color-text)" aria-label="Find a phrase or song" title="Find phrase or song" onClick={openSearch}><UiIcon name="search" size={13} /></button>
          <button class="icon-button !h-7 !w-7 hover:text-(--color-text)" aria-label="Focus selected idea" title="Focus selected phrase or active song" disabled={props.selectedPhraseId == null && props.activeSongId == null} onClick={focusSelectedIdea}><UiIcon name="pattern" size={13} /></button>
          <Show when={props.onCreateSong}>
            <button class="icon-button !h-7 !w-7 hover:text-(--color-text)" aria-label="Create song in view" title="Create song in view" onClick={() => props.onCreateSong?.(visibleSongPosition())}><UiIcon name="plus" size={13} /></button>
          </Show>
          <button class="flex h-7 items-center gap-2 rounded px-1.5 hover:text-(--color-text)" aria-label="Fit all phrases" title="Fit all phrases and songs" onClick={() => {
            const rect = viewport.getBoundingClientRect();
            const bounds = [
              ...loose().map((placement) => ({ position: placement.canvas_position, width: 204, height: 126 })),
              ...songs().map((song) => ({ position: songPosition(song), ...songRegionSize(song) })),
            ];
            const left = Math.min(0, ...bounds.map(({ position }) => position.x));
            const top = Math.min(0, ...bounds.map(({ position }) => position.y));
            const right = Math.max(204, ...bounds.map(({ position, width }) => position.x + width));
            const bottom = Math.max(126, ...bounds.map(({ position, height }) => position.y + height));
            const zoom = Math.max(.1, Math.min(1, (rect.width - 48) / (right - left), (rect.height - 48) / (bottom - top)));
            setView({ x: 24 - left * zoom, y: 24 - top * zoom, zoom });
          }}><UiIcon name="expand" size={12} /><span class="font-mono text-[9px]">{Math.round(view().zoom * 100)}%</span></button>
        </div>
      </div>
    </section>
  );
}
