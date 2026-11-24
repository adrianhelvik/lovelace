import { For, Show, createMemo, onCleanup, onMount, type JSX } from "solid-js";
import type { ProjectDocument } from "../types";
import UiIcon from "./UiIcon";

interface Props {
  project: ProjectDocument;
  phraseId: number;
  onClose: () => void;
  onOpenPlacement: (songId: number, trackId: number, clipId: number) => void;
  onCreateVariation: (phraseId: number) => void;
  onMakeSoundPrivate?: (phraseId: number) => void;
}

interface PhrasePlacement {
  songId: number;
  songName: string;
  trackId: number;
  trackName: string;
  clipId: number;
  bar: number;
}

/** Navigable project-wide placement list for one shared phrase. */
export default function PhraseUsagePanel(props: Props): JSX.Element {
  let panel!: HTMLDivElement;
  const phraseName = createMemo(() =>
    props.project.patterns.find((phrase) => phrase.id === props.phraseId)?.name ?? `Phrase ${props.phraseId}`,
  );
  const placements = createMemo<PhrasePlacement[]>(() => props.project.songs.flatMap((song) =>
    song.tracks.flatMap((track) => track.clips.flatMap((clip) =>
      clip.pattern_id === props.phraseId ? [{
        songId: song.id,
        songName: song.name,
        trackId: track.id,
        trackName: track.name,
        clipId: clip.id,
        bar: clip.start_bars + 1,
      }] : [],
    )),
  ));
  const soundShareCount = createMemo(() => {
    const phrase = props.project.patterns.find((item) => item.id === props.phraseId);
    if (phrase?.instrument_id == null) return 0;
    return props.project.patterns.filter((item) => item.instrument_id === phrase.instrument_id).length;
  });

  onMount(() => {
    const owner = panel.ownerDocument.defaultView!;
    const priorFocus = panel.ownerDocument.activeElement as HTMLElement | null;
    const outside = (event: PointerEvent) => {
      if (event.composedPath().includes(panel)) return;
      event.preventDefault();
      event.stopImmediatePropagation();
      const swallow = (click: MouseEvent) => {
        click.preventDefault();
        click.stopImmediatePropagation();
        clear();
      };
      const clear = () => {
        owner.removeEventListener("click", swallow, true);
        owner.clearTimeout(timer);
      };
      const timer = owner.setTimeout(clear, 400);
      owner.addEventListener("click", swallow, true);
      props.onClose();
    };
    const key = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return;
      event.preventDefault();
      event.stopImmediatePropagation();
      props.onClose();
    };
    owner.addEventListener("pointerdown", outside, true);
    owner.addEventListener("keydown", key, true);
    panel.querySelector<HTMLButtonElement>("button")?.focus({ preventScroll: true });
    onCleanup(() => {
      owner.removeEventListener("pointerdown", outside, true);
      owner.removeEventListener("keydown", key, true);
      if (panel.contains(panel.ownerDocument.activeElement) && priorFocus?.isConnected) {
        priorFocus.focus({ preventScroll: true });
      }
    });
  });

  const iconButton = "flex h-7 w-7 items-center justify-center rounded text-(--color-text-muted) hover:bg-(--color-hover) hover:text-(--color-text) focus-visible:outline focus-visible:outline-(--color-accent)";
  return <div
    ref={panel}
    role="dialog"
    aria-modal="false"
    aria-label={`Uses of ${phraseName()}`}
    class="absolute right-3 top-14 z-40 flex max-h-[calc(100%_-_4.5rem)] w-72 max-w-[calc(100%_-_1.5rem)] flex-col overflow-hidden rounded-lg border border-(--color-border-strong) bg-(--color-surface) shadow-xl shadow-black/30"
  >
    <header class="flex items-center gap-2 border-b border-(--color-border) px-3 py-2">
      <UiIcon name="pattern" size={16} class="text-(--color-accent-bright)" />
      <span class="min-w-0 flex-1 truncate text-xs font-medium">{phraseName()}</span>
      <button type="button" class={iconButton} aria-label="Close phrase uses" onClick={() => props.onClose()}>
        <UiIcon name="close" size={14} />
      </button>
    </header>

    <div class="border-b border-(--color-border) px-3 py-2">
      <p class="text-xs text-(--color-text)">Used in {placements().length} {placements().length === 1 ? "clip" : "clips"}</p>
      <p class="mt-0.5 text-[10px] text-(--color-text-muted)">Every clip shares the notes. The sound is set separately.</p>
      <div class="mt-2 grid grid-cols-2 gap-1.5" aria-label="Sharing model">
        <div class="rounded border border-(--color-accent-bright)/25 bg-(--color-accent-bright)/6 px-2 py-1.5"><span class="block text-[10px] font-semibold text-(--color-accent-bright)">Notes</span><span class="text-[10px] text-(--color-text-muted)">Shared across uses</span></div>
        <div class="rounded border border-(--color-sound)/25 bg-(--color-sound)/6 px-2 py-1.5"><span class="block text-[10px] font-semibold text-(--color-sound-bright)">Sound</span><span class="text-[10px] text-(--color-text-muted)">A separate choice</span></div>
      </div>
    </div>

    <div class="min-h-0 overflow-y-auto p-2">
      <Show when={placements().length > 0} fallback={<p class="px-1 py-2 text-xs text-(--color-text-muted)">Not arranged yet</p>}>
        <For each={placements()}>{(placement) =>
          <button
            type="button"
            class="flex w-full items-center gap-2 rounded px-2 py-2 text-left text-xs text-(--color-text) hover:bg-(--color-hover) focus-visible:outline focus-visible:outline-(--color-accent)"
            aria-label={`Open ${placement.songName}, ${placement.trackName}, bar ${placement.bar}`}
            onClick={() => props.onOpenPlacement(placement.songId, placement.trackId, placement.clipId)}
          >
            <UiIcon name="marker" size={14} class="shrink-0 text-(--color-text-muted)" />
            <span class="min-w-0 flex-1">
              <span class="block truncate">{placement.songName}</span>
              <span class="block truncate text-[10px] text-(--color-text-muted)">{placement.trackName}</span>
            </span>
            <span class="shrink-0 text-[10px] tabular-nums text-(--color-text-muted)">Bar {placement.bar}</span>
          </button>
        }</For>
      </Show>
    </div>

    <footer class="grid grid-cols-1 gap-1 border-t border-(--color-border) p-2">
      <button
        type="button"
        class="flex h-8 w-full items-center justify-center gap-2 rounded text-xs text-(--color-text-dim) hover:bg-(--color-hover) hover:text-(--color-text) focus-visible:outline focus-visible:outline-(--color-accent)"
        aria-label="Make variation"
        title="Copy the notes into a new phrase. The sound stays shared."
        onClick={() => props.onCreateVariation(props.phraseId)}
      >
        <UiIcon name="branch" size={14} />
        <span>Make variation</span>
      </button>
      <Show when={props.onMakeSoundPrivate && soundShareCount() > 1}>
        <button type="button" class="flex h-8 w-full items-center justify-center gap-2 rounded text-xs text-(--color-sound-bright) hover:bg-(--color-sound)/8 focus-visible:outline focus-visible:outline-(--color-accent)" aria-label="Make a private copy of the sound" title="Copy the sound for this phrase. Every clip of the phrase keeps sharing it." onClick={() => props.onMakeSoundPrivate?.(props.phraseId)}><UiIcon name="unlink" size={14} /><span>Make a private copy</span></button>
      </Show>
    </footer>
  </div>;
}
