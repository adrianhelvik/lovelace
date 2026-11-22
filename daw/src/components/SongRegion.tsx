import { For, Show, createMemo, createSignal, type JSX } from "solid-js";
import type { InstrumentDefinition, Pattern, SongDocument } from "../types";
import UiIcon from "./UiIcon";
import { rulerRelease } from "../rulerGesture";
import { menuItem, menuSeparator, openContextMenu } from "../contextMenu";
import { loopBoundaries, loopPeriodBeats, tileLoopedNotes } from "../clipLoop";
import { SONG_REGION_CLIP_HEIGHT, SONG_REGION_CONTENT_PADDING, SONG_REGION_HEADER_HEIGHT, SONG_REGION_PX_PER_BAR, SONG_REGION_RULER_HEIGHT, songRegionClipY, songRegionSize, songRegionVisibleBars, type PlacedClip } from "./songRegionGeometry";

/** The most notes one clip draws on the song card. A long clip of a busy
 *  phrase would otherwise add thousands of elements. */
const MAX_DRAWN_NOTES = 256;

export interface SongPlacementSource { songId: number; trackId: number; clipId: number }
export interface SongRegionProps {
  song: SongDocument;
  patterns?: readonly Pattern[];
  instruments?: readonly InstrumentDefinition[];
  active?: boolean;
  /** Selected on the canvas. Selecting a song does not open it or make it active. */
  selected?: boolean;
  playing?: boolean;
  /** The clip in this song that is playing on its own. */
  playingPlacement?: SongPlacementSource | null;
  /** Clips that play this phrase show as selected. */
  selectedPhraseId?: number | null;
  playheadBars?: number;
  onOpen?: (songId: number) => void;
  onSelect?: (songId: number) => void;
  onPlay?: (songId: number) => void;
  onRename?: (songId: number, name: string) => void;
  onDuplicate?: (songId: number) => void;
  onDelete?: (songId: number) => void;
  /** False for the only song in the project, which cannot be deleted. */
  canDelete?: boolean;
  onMove?: (songId: number, event: PointerEvent) => void;
  onPlacementPointerDown?: (source: SongPlacementSource, event: PointerEvent) => void;
  onPlacementClick?: (source: SongPlacementSource) => void;
  onEditPlacement?: (source: SongPlacementSource) => void;
  onAuditionPlacement?: (source: SongPlacementSource) => void;
  onRepeatPlacement?: (source: SongPlacementSource) => void;
  /** Places a copy with its own phrase right after the clip. */
  onDuplicatePlacement?: (source: SongPlacementSource) => void;
  onMutePlacement?: (source: SongPlacementSource, muted: boolean) => void;
  onDeletePlacement?: (source: SongPlacementSource) => void;
  onSeek?: (songId: number, bars: number) => void;
  /** Set the song's loop to whole bars, counted from 0. */
  onSetLoop?: (songId: number, startBar: number, endBar: number) => void;
  /** The song's loop in bars, shown as a band on the ruler. */
  loop?: { startBar: number; endBar: number; enabled: boolean };
  onChooseSound?: () => void;
  onPlaceSound?: (instrumentId: number) => void;
}

export default function SongRegion(props: SongRegionProps): JSX.Element {
  const [renaming, setRenaming] = createSignal(false);
  const [name, setName] = createSignal("");
  const tracks = createMemo(() => props.song.tracks.filter(track => !track.is_group));
  const firstSound = createMemo(() => props.instruments?.length === 1 && !props.patterns?.length && props.onPlaceSound
    ? props.instruments[0] : undefined);
  const size = createMemo(() => songRegionSize(props.song));
  const bars = createMemo(() => songRegionVisibleBars(props.song));
  const patternFor = (id?: number) => props.patterns?.find(pattern => pattern.id === id);
  const soundName = (id?: number) => props.instruments?.find(instrument => instrument.id === id)?.name;
  function startRename() {
    if (!props.onRename) return;
    setName(props.song.name); setRenaming(true);
  }
  function finishRename(commit: boolean) {
    if (!renaming()) return;
    const next = name().trim();
    setRenaming(false);
    if (commit && next && next !== props.song.name) props.onRename?.(props.song.id, next);
  }
  function placementName(clip: PlacedClip, trackName: string): string {
    return clip.name || patternFor(clip.pattern_id)?.name || patternFor(clip.pattern_id)?.source_name || trackName;
  }
  const control = (target: EventTarget | null) => target instanceof Element && !!target.closest("button, input");
  const playingClip = (source: SongPlacementSource) => props.playingPlacement?.songId === source.songId
    && props.playingPlacement.trackId === source.trackId && props.playingPlacement.clipId === source.clipId;
  function openMenu(event: MouseEvent) {
    const id = props.song.id;
    openContextMenu(event, [
      props.onOpen && menuItem("Open", () => props.onOpen?.(id), { hint: "↵" }),
      props.onPlay && menuItem(props.playing ? "Stop" : "Play", () => props.onPlay?.(id), { hint: "Space" }),
      props.onRename && menuItem("Rename", startRename, { hint: "F2" }),
      props.onDuplicate && menuItem("Duplicate", () => props.onDuplicate?.(id)),
      menuSeparator,
      props.onDelete && menuItem("Delete", () => props.onDelete?.(id), props.canDelete === false
        ? { disabled: true, hint: "Only song" } : { danger: true, hint: "⌫" }),
    ]);
  }
  function openClipMenu(event: MouseEvent, source: SongPlacementSource, muted: boolean) {
    event.stopPropagation();
    openContextMenu(event, [
      props.onEditPlacement && menuItem("Open", () => props.onEditPlacement?.(source), { hint: "↵" }),
      props.onRepeatPlacement && menuItem("Repeat", () => props.onRepeatPlacement?.(source)),
      props.onDuplicatePlacement && menuItem("Duplicate", () => props.onDuplicatePlacement?.(source), { hint: "⌘D" }),
      props.onMutePlacement && menuItem(muted ? "Unmute" : "Mute", () => props.onMutePlacement?.(source, !muted)),
      menuSeparator,
      props.onDeletePlacement && menuItem("Delete", () => props.onDeletePlacement?.(source), { danger: true, hint: "⌫" }),
    ]);
  }
  function onClipKeyDown(event: KeyboardEvent, source: SongPlacementSource) {
    if (event.target !== event.currentTarget) return;
    if (event.key === "Enter") props.onEditPlacement?.(source);
    else if (event.key === " ") props.onAuditionPlacement?.(source);
    else if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === "d" && props.onDuplicatePlacement) props.onDuplicatePlacement(source);
    else if ((event.key === "Delete" || event.key === "Backspace") && props.onDeletePlacement) props.onDeletePlacement(source);
    else return;
    event.preventDefault(); event.stopPropagation();
  }
  function onKeyDown(event: KeyboardEvent) {
    if (event.target !== event.currentTarget) return;
    const id = props.song.id;
    if (event.key === "Enter" && props.onOpen) props.onOpen(id);
    else if (event.key === " " && props.onPlay) props.onPlay(id);
    else if (event.key === "F2" && props.onRename) startRename();
    else if ((event.key === "Delete" || event.key === "Backspace") && props.onDelete) props.onDelete(id);
    else return;
    event.preventDefault(); event.stopPropagation();
  }
  const [loopPreview, setLoopPreview] = createSignal<[number, number] | null>(null);
  /** A press on the ruler: a click seeks, a drag sets the loop, as on the
   *  arrangement's ruler. */
  function onRulerPointerDown(event: PointerEvent) {
    if (event.button !== 0 || (!props.onSeek && !props.onSetLoop)) return;
    event.preventDefault();
    event.stopPropagation();
    const rect = (event.currentTarget as HTMLElement).getBoundingClientRect();
    const scale = rect.width / size().width || 1;
    const barAt = (clientX: number) => Math.max(0, ((clientX - rect.left) / scale - SONG_REGION_CONTENT_PADDING) / SONG_REGION_PX_PER_BAR);
    const downX = event.clientX;
    const downBar = barAt(downX);
    const pointerId = event.pointerId;
    const owner = (event.currentTarget as HTMLElement).ownerDocument.defaultView ?? window;
    const move = (next: PointerEvent) => {
      if (next.pointerId !== pointerId) return;
      const gesture = rulerRelease(downBar, barAt(next.clientX), next.clientX - downX);
      setLoopPreview(gesture.kind === "loop" ? [gesture.startBar, gesture.endBar] : null);
    };
    const up = (next: PointerEvent) => {
      if (next.pointerId !== pointerId) return;
      owner.removeEventListener("pointermove", move);
      owner.removeEventListener("pointerup", up);
      owner.removeEventListener("pointercancel", up);
      setLoopPreview(null);
      if (next.type === "pointercancel") return;
      const gesture = rulerRelease(downBar, barAt(next.clientX), next.clientX - downX);
      if (gesture.kind === "loop") props.onSetLoop?.(props.song.id, gesture.startBar, gesture.endBar);
      else props.onSeek?.(props.song.id, Math.round(gesture.bar * 4) / 4);
    };
    owner.addEventListener("pointermove", move);
    owner.addEventListener("pointerup", up);
    owner.addEventListener("pointercancel", up);
  }
  /** The loop band shown on the ruler: the drag in progress, else the song's loop. */
  const loopBand = () => {
    const preview = loopPreview();
    if (preview) return { startBar: preview[0], endBar: preview[1], enabled: true };
    return props.loop;
  };
  return <article data-song-drop={props.song.id} data-selected={props.selected || undefined} tabIndex={0} class={`canvas-song-region group absolute overflow-hidden rounded-xl border bg-(--color-song-bg)/95 shadow-xl shadow-black/30 ${props.active ? "border-(--color-song-active)/70" : "border-(--color-song)/35"} ${props.selected ? "ring-2 ring-(--color-accent-bright)" : ""}`} style={{ left: `${props.song.canvas_position.x}px`, top: `${props.song.canvas_position.y}px`, width: `${size().width}px`, height: `${size().height}px` }} aria-label={`Song ${props.song.name}`} onKeyDown={onKeyDown} onContextMenu={openMenu}>
    <header class="flex cursor-grab items-center gap-2 border-b border-(--color-border-strong) bg-(--color-song-header) px-3 active:cursor-grabbing" style={{ height: `${SONG_REGION_HEADER_HEIGHT}px` }} onPointerDown={event => { if (!control(event.target)) props.onMove?.(props.song.id, event); }} onClick={event => { if (!control(event.target)) props.onSelect?.(props.song.id); }} onDblClick={event => { if (!control(event.target)) props.onOpen?.(props.song.id); }}>
      <button class="grid h-7 w-6 cursor-grab place-items-center text-(--color-text-muted) active:cursor-grabbing" aria-label={`Move ${props.song.name}`} onPointerDown={event => props.onMove?.(props.song.id, event)}><UiIcon name="grip" size={14} /></button>
      <Show when={renaming()} fallback={<span data-song-title class="min-w-0 flex-1 truncate text-left text-sm font-semibold text-(--color-text-primary)">{props.song.name}</span>}>
        <input ref={element => queueMicrotask(() => { if (element.isConnected) { element.focus(); element.select(); } })} class="h-7 min-w-0 flex-1 rounded border border-(--color-song-active) bg-(--color-bg) px-2 text-sm outline-none" aria-label={`Rename song ${props.song.name}`} value={name()} onInput={event => setName(event.currentTarget.value)} onKeyDown={event => { if (event.key === "Enter") { event.preventDefault(); event.stopPropagation(); finishRename(true); } else if (event.key === "Escape") { event.preventDefault(); event.stopPropagation(); finishRename(false); } }} onBlur={() => finishRename(true)} />
      </Show>
      <Show when={props.onRename && !renaming()}><button class="rounded px-1.5 text-[10px] text-(--color-text-muted) opacity-0 group-hover:opacity-100 focus:opacity-100" aria-label={`Rename song ${props.song.name}`} onClick={startRename}>Rename</button></Show>
      <Show when={props.onPlay}><button class="grid h-7 w-7 place-items-center rounded text-(--color-song-active) hover:bg-(--color-hover)" aria-label={`${props.playing ? "Stop" : "Play"} ${props.song.name}`} onClick={() => props.onPlay?.(props.song.id)}><UiIcon name={props.playing ? "stop" : "play"} size={13} /></button></Show>
      <Show when={props.onOpen}><button class="grid h-7 w-7 place-items-center rounded text-(--color-song) hover:bg-(--color-hover)" aria-label={`Open advanced editor for ${props.song.name}`} title="Open advanced editor" onClick={() => props.onOpen?.(props.song.id)}><UiIcon name="expand" size={13} /></button></Show>
    </header>
    <div class="relative border-b border-(--color-border) bg-(--color-song-ruler)" style={{ height: `${SONG_REGION_RULER_HEIGHT}px` }} onPointerDown={onRulerPointerDown} onClick={event => event.stopPropagation()} role={props.onSeek ? "button" : undefined} title={props.onSeek ? "Click to move the playhead. Drag to set the loop." : undefined} tabIndex={props.onSeek ? 0 : undefined} aria-label={props.onSeek ? `Seek in ${props.song.name}` : undefined} onKeyDown={event => { if (props.onSeek && (event.key === "Enter" || event.key === " ")) { event.preventDefault(); event.stopPropagation(); props.onSeek(props.song.id, 0); } }}>
      <Show when={loopBand()}>
        {(band) => <span data-song-loop class="pointer-events-none absolute inset-y-0 border-x" classList={{ "bg-(--color-accent)/25 border-(--color-accent)": band().enabled, "bg-(--color-text)/10 border-(--color-border-strong)": !band().enabled }}
          style={{ left: `${SONG_REGION_CONTENT_PADDING + band().startBar * SONG_REGION_PX_PER_BAR}px`, width: `${(band().endBar - band().startBar) * SONG_REGION_PX_PER_BAR}px` }} />}
      </Show>
      <For each={Array.from({ length: Math.ceil(bars() / 4) + 1 }, (_, index) => index * 4)}>{bar => <span class="absolute bottom-1 text-[10px] text-(--color-text-muted)" style={{ left: `${SONG_REGION_CONTENT_PADDING + bar * SONG_REGION_PX_PER_BAR}px` }}><span class="absolute bottom-3 h-2 w-px bg-(--color-text)/25" />{bar + 1}</span>}</For>
    </div>
    <div data-song-miniature={props.song.id} class="relative cursor-grab bg-(--color-song-lane) active:cursor-grabbing" style={{ height: `${size().height - SONG_REGION_HEADER_HEIGHT - SONG_REGION_RULER_HEIGHT}px`, "background-image": `repeating-linear-gradient(to right, transparent 0px, transparent ${SONG_REGION_PX_PER_BAR - 1}px, color-mix(in srgb, var(--color-song) 7%, transparent) ${SONG_REGION_PX_PER_BAR - 1}px, color-mix(in srgb, var(--color-song) 7%, transparent) ${SONG_REGION_PX_PER_BAR}px)`, "background-position-x": `${SONG_REGION_CONTENT_PADDING}px` }} onPointerDown={event => { if (!(event.target as Element).closest("[data-song-placement],button,input")) props.onMove?.(props.song.id, event); }} onClick={event => { if (!(event.target as Element).closest("[data-song-placement],button,input")) props.onSelect?.(props.song.id); }} onDblClick={event => { if (!(event.target as Element).closest("[data-song-placement],button,input")) props.onOpen?.(props.song.id); }}>
      <Show when={tracks().every(track => track.clips.length === 0)}>
        <div class="absolute inset-4 flex items-center rounded-lg border border-dashed border-(--color-song)/25 px-8 text-left">
          <Show when={props.instruments?.length === 0 && props.onChooseSound} fallback={
            <Show when={firstSound()} fallback={<span class="pointer-events-none text-[11px] text-(--color-text-muted)">Drag a phrase or sound here to build this song</span>}>
              {(sound) => <div class="flex flex-col items-start gap-2">
                <span class="text-xs font-medium text-(--color-text-dim)">Your sound is ready</span>
                <button class="rounded-md border border-(--color-accent)/60 bg-(--color-accent)/15 px-3 py-1.5 text-xs font-semibold text-(--color-accent-bright) hover:bg-(--color-accent)/25 focus-visible:outline focus-visible:outline-2 focus-visible:outline-(--color-accent-bright)" onClick={() => props.onPlaceSound?.(sound().id)}>Start a phrase with {sound().name}</button>
                <span class="text-[10px] text-(--color-text-muted)">Creates a clip at bar 1 and opens the piano roll</span>
              </div>}
            </Show>
          }>
            <div class="flex flex-col items-start gap-2">
              <span class="text-xs font-medium text-(--color-text-dim)">Start with a sound</span>
              <button class="rounded-md border border-(--color-accent)/60 bg-(--color-accent)/15 px-3 py-1.5 text-xs font-semibold text-(--color-accent-bright) hover:bg-(--color-accent)/25 focus-visible:outline focus-visible:outline-2 focus-visible:outline-(--color-accent-bright)" onClick={() => props.onChooseSound?.()}>Choose a sound</button>
              <span class="text-[10px] text-(--color-text-muted)">Then sketch a phrase and place it here</span>
            </div>
          </Show>
        </div>
      </Show>
      <For each={tracks()}>{(track, trackIndex) => <For each={track.clips}>{clip => {
        const source = { songId: props.song.id, trackId: track.id, clipId: clip.id };
        const pattern = () => patternFor(clip.pattern_id);
        const notes = () => pattern()?.notes ?? clip.notes;
        const spanBeats = () => Math.max(1, clip.length_bars * props.song.time_signature[0]);
        // One pass of the clip's notes, repeated to the end of a looping clip.
        const period = () => loopPeriodBeats(clip, notes(), props.song.time_signature[0]);
        const passStarts = () => loopBoundaries(period(), spanBeats());
        const drawnNotes = () => tileLoopedNotes(notes(), period(), spanBeats()).slice(0, MAX_DRAWN_NOTES);
        const label = () => placementName(clip as PlacedClip, track.name);
        const width = () => Math.max(26, clip.length_bars * SONG_REGION_PX_PER_BAR);
        const playing = () => playingClip(source);
        const selected = () => clip.pattern_id != null && clip.pattern_id === props.selectedPhraseId;
        return <div data-song-placement={clip.id} data-track-id={track.id} data-clip-id={clip.id} data-selected={selected() || undefined} class={`group/clip absolute overflow-hidden rounded-md border bg-(--color-song-clip)/95 ${clip.muted || track.muted ? "border-(--color-border-strong) opacity-45" : "border-(--color-song)/65"} ${selected() ? "ring-2 ring-(--color-accent-bright)" : ""}`} style={{ left: `${SONG_REGION_CONTENT_PADDING + clip.start_bars * SONG_REGION_PX_PER_BAR}px`, top: `${songRegionClipY(clip as PlacedClip, trackIndex())}px`, width: `${width()}px`, height: `${SONG_REGION_CLIP_HEIGHT}px`, "border-color": clip.color || track.color || undefined }} onPointerDown={event => props.onPlacementPointerDown?.(source, event)} onClick={event => { if (!(event.target as Element).closest("button")) props.onPlacementClick?.(source); }} onDblClick={event => { if (!(event.target as Element).closest("button")) { event.stopPropagation(); props.onEditPlacement?.(source); } }} role="button" tabIndex={0} aria-label={`${label()}, bar ${clip.start_bars + 1}${clip.muted || track.muted ? ", muted" : ""}`} onKeyDown={event => onClipKeyDown(event, source)} onContextMenu={event => openClipMenu(event, source, !!clip.muted)}>
          <div class="relative z-10 flex h-5 items-center gap-1 px-1.5 text-[10px] text-(--color-text)"><span class="min-w-0 flex-1 truncate">{label()}</span><Show when={width() >= 2 * SONG_REGION_PX_PER_BAR && soundName(pattern()?.instrument_id)}>{sound => <span class="truncate text-[10px] text-(--color-song-active)/75">{sound()}</span>}</Show></div>
          <Show when={props.onAuditionPlacement || props.onRepeatPlacement}>
            <div data-placement-actions class={`absolute right-0.5 top-0.5 z-20 flex gap-0.5 rounded bg-(--color-song-clip) group-hover/clip:opacity-100 focus-within:opacity-100 ${playing() ? "opacity-100" : "opacity-0"}`}>
              <Show when={props.onAuditionPlacement}><button class="grid h-4 w-4 shrink-0 place-items-center rounded text-(--color-song-active)" aria-label={`${playing() ? "Stop" : "Play"} ${label()}`} onPointerDown={event => event.stopPropagation()} onClick={event => { event.stopPropagation(); props.onAuditionPlacement?.(source); }}><UiIcon name={playing() ? "stop" : "play"} size={11} /></button></Show>
              <Show when={props.onRepeatPlacement}><button class="grid h-4 w-4 shrink-0 place-items-center rounded text-(--color-song-active)" aria-label={`Repeat ${label()}`} title="Repeat phrase" onPointerDown={event => event.stopPropagation()} onClick={event => { event.stopPropagation(); props.onRepeatPlacement?.(source); }}><UiIcon name="repeat" size={11} /></button></Show>
            </div>
          </Show>
          <div class="absolute inset-x-1 bottom-1 h-3 overflow-hidden">
            <For each={passStarts()}>{beat => <span data-loop-boundary class="absolute inset-y-0 w-px bg-(--color-song)/35" style={{ left: `${beat / spanBeats() * 100}%` }} />}</For>
            <For each={drawnNotes()}>{note => <span data-repeat={note.repeat || undefined} class={`absolute h-[3px] rounded-sm ${note.repeat ? "bg-(--color-song)/35" : "bg-(--color-song)/75"}`} style={{ left: `${Math.max(0, note.start_beats / spanBeats() * 100)}%`, top: `${Math.max(0, 9 - (note.pitch % 12) * .65)}px`, width: `${Math.max(note.repeat ? 0.5 : 2, note.length_beats / spanBeats() * 100)}%` }} />}</For>
          </div>
        </div>;
      }}</For>}</For>
      <Show when={props.playheadBars != null}><span class="pointer-events-none absolute inset-y-0 z-20 w-px bg-(--color-song-active)/80" style={{ left: `${SONG_REGION_CONTENT_PADDING + props.playheadBars! * SONG_REGION_PX_PER_BAR}px` }} /></Show>
    </div>
  </article>;
}
