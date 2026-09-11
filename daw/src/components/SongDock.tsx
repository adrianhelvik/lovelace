import { For, Show, createMemo, createSignal, type JSX } from "solid-js";
import type { Session } from "../types";
import { INSTRUMENT_ID_MIME, PHRASE_MIME } from "./PhraseCanvas";
import UiIcon from "./UiIcon";

const INSTRUMENT_EXPRESSION_MIME = "application/x-lovelace-instrument";

export interface SongDockProps {
  session: Session;
  onOpen: () => void;
  onPlacePhrase: (phraseId: number) => void;
  onDropInstrument?: (instrument: { id?: number; expression?: string }) => void;
}

export default function SongDock(props: SongDockProps): JSX.Element {
  const [dragOver, setDragOver] = createSignal(false);
  const tracks = createMemo(() => props.session.tracks.filter((track) => !track.is_group && track.clips.length > 0));
  const clips = createMemo(() => tracks().flatMap((track) => track.clips));
  const durationBars = createMemo(() => Math.max(1, ...clips().map((clip) => clip.start_bars + clip.length_bars)));
  const title = () => props.session.title?.trim() || "Song";

  const accepts = (transfer: DataTransfer | null): boolean => !!transfer && (
    transfer.types.includes(PHRASE_MIME)
    || !!props.onDropInstrument && (
      transfer.types.includes(INSTRUMENT_ID_MIME)
      || transfer.types.includes(INSTRUMENT_EXPRESSION_MIME)
    )
  );

  const onDrop = (event: DragEvent) => {
    setDragOver(false);
    const transfer = event.dataTransfer;
    if (!transfer) return;
    const phraseData = transfer.getData(PHRASE_MIME);
    const phraseId = Number(phraseData);
    if (phraseData !== "" && Number.isInteger(phraseId) && phraseId >= 0) {
      event.preventDefault();
      props.onPlacePhrase(phraseId);
      return;
    }
    if (!props.onDropInstrument) return;
    const instrumentData = transfer.getData(INSTRUMENT_ID_MIME);
    const id = Number(instrumentData);
    const validId = instrumentData !== "" && Number.isInteger(id) && id >= 0;
    const expression = transfer.getData(INSTRUMENT_EXPRESSION_MIME) || undefined;
    if (validId || expression) {
      event.preventDefault();
      props.onDropInstrument({ ...(validId ? { id } : {}), ...(expression ? { expression } : {}) });
    }
  };

  return (
    <button
      type="button"
      data-song-drop
      aria-label={`Open song ${title()}`}
      class={`data-[drop-active=true]:border-(--color-accent) data-[drop-active=true]:bg-(--color-accent)/10 group relative flex h-[76px] w-full items-center gap-3 overflow-hidden rounded-xl border px-3 text-left transition-colors focus-visible:outline-2 focus-visible:outline-(--color-accent) ${dragOver() ? "border-(--color-accent) bg-(--color-accent)/10" : "border-white/10 bg-black/20 hover:border-white/20 hover:bg-white/[.035]"}`}
      onClick={() => props.onOpen()}
      onDragEnter={(event) => { if (accepts(event.dataTransfer)) setDragOver(true); }}
      onDragOver={(event) => { if (accepts(event.dataTransfer)) { event.preventDefault(); event.dataTransfer!.dropEffect = "copy"; setDragOver(true); } }}
      onDragLeave={(event) => { if (!event.currentTarget.contains(event.relatedTarget as Node | null)) setDragOver(false); }}
      onDrop={onDrop}
    >
      <span class="grid size-9 shrink-0 place-items-center rounded-lg border border-white/8 bg-white/[.035] text-(--color-text-muted)">
        <UiIcon name="grid" size={16} />
      </span>
      <span class="min-w-0 flex-1">
        <span class="flex items-baseline justify-between gap-3">
          <span class="truncate text-[12px] font-medium text-(--color-text)">{title() === "Song" ? "Song" : `Song · ${title()}`}</span>
          <span class="shrink-0 text-[9px] tabular-nums text-(--color-text-muted)">
            {clips().length} {clips().length === 1 ? "clip" : "clips"} · {Math.ceil(durationBars())} bars
          </span>
        </span>
        <span class="mt-1.5 grid h-8 gap-0.5" style={{ "grid-template-rows": `repeat(${Math.min(4, Math.max(1, tracks().length))}, minmax(0, 1fr))` }} aria-hidden="true">
          <Show when={tracks().length > 0} fallback={<span class="self-center text-[9px] text-(--color-text-muted)">Drop a phrase to begin</span>}>
            <For each={tracks().slice(0, 4)}>{(track, index) => (
              <span class="relative block overflow-hidden rounded-[2px] bg-white/[.025]">
                <For each={track.clips}>{(clip) => (
                  <span
                    class="absolute inset-y-px min-w-px rounded-[2px] bg-(--color-accent) opacity-45"
                    style={{
                      left: `${clip.start_bars / durationBars() * 100}%`,
                      width: `${Math.max(.5, clip.length_bars / durationBars() * 100)}%`,
                      filter: `hue-rotate(${index() * 24}deg)`,
                    }}
                  />
                )}</For>
              </span>
            )}</For>
          </Show>
        </span>
      </span>
      <UiIcon name="chevronRight" size={15} class="shrink-0 text-(--color-text-muted) transition-transform group-hover:translate-x-0.5" />
    </button>
  );
}
