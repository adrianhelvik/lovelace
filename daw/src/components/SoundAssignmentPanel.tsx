import { createEffect, createMemo, createSignal, For, onCleanup, onMount, Show, type JSX } from "solid-js";
import type { ProjectDocument } from "../types";
import UiIcon from "./UiIcon";

interface Props {
  project: ProjectDocument;
  phraseIds: number[];
  onAssign: (phraseId: number, instrumentId: number) => void;
  onEditShared: (instrumentId: number, phraseId?: number) => void;
  onMakePrivate: (phraseId: number) => void;
  onClose: () => void;
  onAudition?: (phraseId: number) => void;
  auditioningPhraseId?: number | null;
}

/** Phrase assignment and shared sound editing have separate, explicit scopes. */
export default function SoundAssignmentPanel(props: Props): JSX.Element {
  let panel!: HTMLDivElement;
  const phrases = createMemo(() => [...new Set(props.phraseIds)]
    .flatMap((id) => props.project.patterns.find((phrase) => phrase.id === id) ?? []));
  const [selectedId, setSelectedId] = createSignal<number>();
  createEffect(() => {
    if (!phrases().some((phrase) => phrase.id === selectedId())) setSelectedId(phrases()[0]?.id);
  });
  const phrase = createMemo(() => phrases().find((item) => item.id === selectedId()));
  const sound = createMemo(() => props.project.instruments.find((item) => item.id === phrase()?.instrument_id));
  const title = () => phrase()?.name ?? (phrase() ? `Phrase ${phrase()!.id}` : "Phrase sounds");
  const uses = (id: number) => props.project.patterns.filter((item) => item.instrument_id === id).length;
  const scope = (id: number) => `${uses(id)} ${uses(id) === 1 ? "phrase" : "phrases"}`;

  onMount(() => {
    const owner = panel.ownerDocument.defaultView!;
    const priorFocus = panel.ownerDocument.activeElement as HTMLElement | null;
    const outside = (event: PointerEvent) => {
      if (event.composedPath().includes(panel)) return;
      event.preventDefault();
      event.stopImmediatePropagation();
      // Dismissal consumes the matching click even if closing unmounts us.
      const swallow = (click: MouseEvent) => { click.preventDefault(); click.stopImmediatePropagation(); clear(); };
      const clear = () => { owner.removeEventListener("click", swallow, true); owner.clearTimeout(timer); };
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
      if (panel.contains(panel.ownerDocument.activeElement) && priorFocus?.isConnected) priorFocus.focus({ preventScroll: true });
    });
  });

  const iconButton = "flex h-7 w-7 items-center justify-center rounded text-(--color-text-muted) hover:bg-white/8 hover:text-(--color-text) focus-visible:outline focus-visible:outline-(--color-accent)";
  return <div ref={panel} role="dialog" aria-modal="false" aria-label="Phrase sound assignment"
    class="absolute right-3 top-14 z-40 flex max-h-[calc(100%_-_4.5rem)] w-72 max-w-[calc(100%_-_1.5rem)] flex-col overflow-hidden rounded-lg border border-(--color-border-strong) bg-(--color-surface) shadow-xl shadow-black/30">
    <header class="flex items-center gap-2 border-b border-(--color-border) px-3 py-2">
      <UiIcon name="sound" size={16} class="text-(--color-accent-bright)" />
      <span class="min-w-0 flex-1 truncate text-xs font-medium">{phrases().length > 1 ? "Phrase sounds" : title()}</span>
      <button type="button" class={iconButton} aria-label="Close sound assignment" onClick={props.onClose}><UiIcon name="close" size={14} /></button>
    </header>
    <Show when={phrases().length > 1}>
      <div class="flex max-h-28 flex-wrap gap-1 overflow-y-auto border-b border-(--color-border) p-2" aria-label="Choose phrase">
        <For each={phrases()}>{(item) => <button type="button" aria-pressed={selectedId() === item.id}
          class={`max-w-full truncate rounded px-2 py-1 text-[11px] ${selectedId() === item.id ? "bg-(--color-accent)/15 text-(--color-accent-bright)" : "text-(--color-text-muted) hover:bg-white/5"}`}
          onClick={() => setSelectedId(item.id)}>{item.name ?? `Phrase ${item.id}`}</button>}</For>
      </div>
    </Show>
    <Show when={phrase()} fallback={<p class="p-3 text-xs text-(--color-text-muted)">No phrase selected.</p>}>
      <Show when={phrase()!.audio == null} fallback={<p class="p-3 text-xs text-(--color-text-muted)">Audio phrase</p>}>
        <div class="flex items-center gap-1 border-b border-(--color-border) px-3 py-2">
          <div class="min-w-0 flex-1">
            <p class="truncate text-xs">{sound()?.name ?? "Choose a sound"}</p>
            <Show when={sound()}><p class="text-[10px] text-(--color-text-muted)">Shared · {scope(sound()!.id)}</p></Show>
          </div>
          <Show when={props.onAudition}>
            <button type="button" class={iconButton}
              aria-label={`${props.auditioningPhraseId === phrase()!.id ? "Stop" : "Audition"} ${title()}`}
              aria-pressed={props.auditioningPhraseId === phrase()!.id}
              title={props.auditioningPhraseId === phrase()!.id ? "Stop phrase" : "Audition phrase"}
              onClick={() => props.onAudition?.(phrase()!.id)}>
              <UiIcon name={props.auditioningPhraseId === phrase()!.id ? "stop" : "play"} size={14} />
            </button>
          </Show>
          <Show when={sound()}>
            <button type="button" class={iconButton} aria-label={`Edit shared sound ${sound()!.name}`} title={`Edit ${sound()!.name} for ${scope(sound()!.id)}`} onClick={() => props.onEditShared(sound()!.id, phrase()!.id)}><UiIcon name="settings" size={14} /></button>
            <button type="button" class={iconButton} aria-label={`Make private sound for ${title()}`} title="Make a private sound for this phrase" onClick={() => props.onMakePrivate(phrase()!.id)}><UiIcon name="duplicate" size={14} /></button>
          </Show>
        </div>
        <div class="overflow-y-auto p-2" role="group" aria-label={`Assign sound to ${title()}`}>
          <For each={props.project.instruments} fallback={<p class="p-1 text-xs text-(--color-text-muted)">No shared sounds yet.</p>}>{(instrument) =>
            <button type="button" aria-label={`Assign ${instrument.name} to ${title()}`} aria-pressed={phrase()!.instrument_id === instrument.id}
              class={`flex w-full items-center gap-2 rounded px-2 py-2 text-left text-xs ${phrase()!.instrument_id === instrument.id ? "bg-(--color-accent)/12 text-(--color-accent-bright)" : "text-(--color-text) hover:bg-white/5"}`}
              onClick={() => props.onAssign(phrase()!.id, instrument.id)}>
              <UiIcon name={instrument.kind === "drums" ? "grid" : "wave"} size={15} />
              <span class="min-w-0 flex-1 truncate">{instrument.name}</span>
              <span class="text-[9px] text-(--color-text-muted)">{scope(instrument.id)}</span>
            </button>
          }</For>
        </div>
      </Show>
    </Show>
  </div>;
}
