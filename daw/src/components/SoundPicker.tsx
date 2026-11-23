import { For, Show, createEffect, createMemo, createSignal, on, onCleanup, type JSX } from "solid-js";
import { Portal } from "solid-js/web";
import { closeOnEscape } from "../escapeDismiss";
import { pitchForTypingKey } from "../midiTyping";
import { INSTRUMENT_PRESETS, YOUR_SOUNDS, userPresetList, type InstrumentPreset } from "../presets";
import { pluginInstrumentPresets } from "../plugins";
import { createPresetPointerDrag } from "../presetPointerDrag";
import { soundPhrase } from "../soundPhrases";
import {
  NO_FILTER, SOURCE_CATEGORIES, engineOf, groupByKind, kindLabel, loadRecentSounds, pickerResults, rememberRecentSound,
  type PickerFilter,
} from "../soundPicker";
import { envelopePath, extractEnvelope } from "../synthShape";
import SynthShape from "./SynthShape";
import UiIcon from "./UiIcon";

/** A sound the picker can hear or hand over. */
export interface PickedSound {
  expression: string;
  name: string;
  category?: string;
}

export type SoundPickerProps = {
  /** The dialog's heading, such as "New track". */
  title: string;
  /** The main button, such as "Add track". */
  chooseLabel: string;
  onChoose: (sound: PickedSound) => void;
  onClose: () => void;
  /** Plays the phrase a sound plays in the picker. Left out where nothing can
   *  play, such as in a browser tab. */
  onAudition?: (sound: PickedSound) => void;
  onStopAudition?: () => void;
  /** Holds `pitches` on a sound, for the picker's keyboard. An empty map
   *  lets go. */
  onPlayKeys?: (sound: PickedSound, pitches: ReadonlyMap<number, number>) => void;
  favourites?: ReadonlySet<string>;
  onToggleFavourite?: (name: string) => void;
  /** Returns true when a sound dragged out of the picker was dropped on
   *  something that took it. The picker then closes. */
  onDropAt?: (sound: PickedSound, clientX: number, clientY: number) => boolean | void;
  /** Ways to add a track that plays no sound. */
  onAddAudioTrack?: () => void;
  onImportAudio?: () => void;
  /** The sound being replaced. It is listed first, and shaping it changes it
   *  at once through `onShapeCurrent`. */
  current?: PickedSound;
  onShapeCurrent?: (expression: string) => void;
};

const KEYBOARD_KEYS = 24;
const BLACK = new Set([1, 3, 6, 8, 10]);
const CURRENT = "__current__";

/** The new-track and change-sound dialog: kinds of sound, instruments and the
 *  person's own sounds on the left, the sounds in the middle, and the
 *  selected sound on the right with what it plays and a keyboard. A click
 *  selects a sound and plays it. A double-click or Enter picks it. */
export default function SoundPicker(props: SoundPickerProps): JSX.Element {
  const [query, setQuery] = createSignal("");
  const [filter, setFilter] = createSignal<PickerFilter>(NO_FILTER);
  const [recent, setRecent] = createSignal(loadRecentSounds());
  const [hearOnSelect, setHearOnSelect] = createSignal(loadHearOnSelect());
  const [dragging, setDragging] = createSignal(false);
  const [shaping, setShaping] = createSignal(false);
  /** The selected sound's shaped version, while "Shape it" is open. */
  const [draft, setDraft] = createSignal<string | null>(null);
  const [held, setHeld] = createSignal<ReadonlyMap<number, number>>(new Map());
  let searchInput: HTMLInputElement | undefined;
  let listEl: HTMLDivElement | undefined;

  const keyOf = (sound: InstrumentPreset) => (sound.category === CURRENT ? CURRENT : sound.name);
  const rowId = (sound: InstrumentPreset) => `sound-picker-row-${results().indexOf(sound)}`;
  const showsEverything = () => { const f = filter(); return f.kind == null && f.engine == null && f.own == null; };
  const currentPreset = (): InstrumentPreset | null => props.current
    ? { category: CURRENT, name: props.current.name, description: "The sound this plays now.", expression: props.current.expression }
    : null;
  const library = createMemo(() => [
    ...userPresetList().map((preset) => ({ ...preset, category: YOUR_SOUNDS })),
    ...pluginInstrumentPresets(),
    ...INSTRUMENT_PRESETS,
  ]);
  const kinds = createMemo(() => [...new Set(library().map((sound) => sound.category))].filter((kind) => !SOURCE_CATEGORIES.has(kind)));
  const engines = createMemo(() => [...new Set(library().map((sound) => engineOf(sound.expression)))].sort(engineOrder));
  const results = createMemo(() => {
    const found = pickerResults(library(), filter(), query(), { favourites: props.favourites ?? new Set(), recent: recent() });
    const mine = currentPreset();
    return mine && showsEverything() && query() === "" ? [mine, ...found] : found;
  });
  const groups = createMemo(() => groupByKind(results()));
  const [selectedName, setSelectedName] = createSignal<string>(props.current ? CURRENT : "");
  const selected = createMemo(() => {
    const name = selectedName();
    return results().find((sound) => keyOf(sound) === name) ?? results()[0] ?? null;
  });
  const pickedOf = (sound: InstrumentPreset): PickedSound => ({
    expression: shaping() && draft() && selected() === sound ? draft()! : sound.expression,
    name: sound.name,
    category: sound.category === CURRENT ? undefined : sound.category,
  });

  // A new selection leaves the shaping of the last one.
  createEffect(on(() => selected()?.name, () => { setShaping(false); setDraft(null); }, { defer: true }));

  function select(sound: InstrumentPreset, hear: boolean) {
    setSelectedName(keyOf(sound));
    if (hear && hearOnSelect()) props.onAudition?.(pickedOf(sound));
    queueMicrotask(() => document.getElementById(rowId(sound))?.scrollIntoView({ block: "nearest" }));
  }
  function choose(sound: InstrumentPreset | null) {
    if (!sound) return;
    if (sound.category !== CURRENT) setRecent(rememberRecentSound(sound.name));
    props.onStopAudition?.();
    props.onChoose(pickedOf(sound));
  }
  function close() {
    props.onStopAudition?.();
    props.onClose();
  }
  closeOnEscape(close);

  /** The arrow keys move the selection from the search field or the list. */
  function step(by: number) {
    const list = results();
    if (list.length === 0) return;
    const at = list.findIndex((sound) => sound === selected());
    select(list[Math.max(0, Math.min(list.length - 1, at + by))]!, true);
  }
  function onKeyDown(event: KeyboardEvent) {
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      step(event.key === "ArrowDown" ? 1 : -1);
    } else if (event.key === "Enter") {
      event.preventDefault();
      choose(selected());
    }
  }

  // The letter keys play the selected sound while the list has the focus,
  // as on a keyboard: A is the lowest C of the picker's keyboard.
  const typed = new Map<string, number>();
  function onListKey(event: KeyboardEvent) {
    onKeyDown(event);
    if (event.defaultPrevented || event.metaKey || event.ctrlKey || event.altKey) return;
    const key = event.key.toLowerCase();
    if (key === " ") {
      event.preventDefault();
      const sound = selected();
      if (sound) props.onAudition?.(pickedOf(sound));
      return;
    }
    const from = pitchForTypingKey(key, 0);
    if (from == null || event.repeat || typed.has(key)) return;
    event.preventDefault();
    typed.set(key, from - 60 + keyboardLow());
    pressKeys();
  }
  function onListKeyUp(event: KeyboardEvent) {
    if (typed.delete(event.key.toLowerCase())) pressKeys();
  }
  const [mouseKey, setMouseKey] = createSignal<number | null>(null);
  function pressKeys() {
    const next = new Map<number, number>();
    for (const pitch of typed.values()) next.set(pitch, 0.8);
    const mouse = mouseKey();
    if (mouse != null) next.set(mouse, 0.8);
    setHeld(next);
    const sound = selected();
    if (sound) props.onPlayKeys?.(pickedOf(sound), next);
  }
  function pressKey(pitch: number) {
    setMouseKey(pitch);
    pressKeys();
    const up = () => { window.removeEventListener("pointerup", up); setMouseKey(null); pressKeys(); };
    window.addEventListener("pointerup", up);
  }
  onCleanup(() => { if (held().size > 0) { typed.clear(); setMouseKey(null); pressKeys(); } });

  const phrase = createMemo(() => {
    const sound = selected();
    return sound ? soundPhrase(sound.expression, sound.category) : null;
  });
  const keyboardLow = () => phrase()?.keyboardLow ?? 48;

  const drag = createPresetPointerDrag({
    onDrop: (preset, x, y) => props.onDropAt?.({ ...preset, category: selected()?.category }, x, y),
    onDragging: setDragging,
    onTaken: close,
  });
  onCleanup(() => drag.dispose());

  function toggleHear() {
    const next = !hearOnSelect();
    setHearOnSelect(next);
    saveHearOnSelect(next);
    if (!next) props.onStopAudition?.();
  }

  function setOnly(next: Partial<PickerFilter>) {
    setFilter({ ...NO_FILTER, ...next });
  }

  const railButton = (label: JSX.Element, count: number | null, pressed: () => boolean, onPress: () => void) => (
    <button class="flex w-full items-center justify-between gap-2 rounded px-2 py-1 text-left text-xs text-(--color-text-dim) hover:bg-(--color-panel-hi) hover:text-(--color-text) aria-pressed:bg-(--color-accent)/15 aria-pressed:text-(--color-accent-bright)"
      aria-pressed={pressed()} onClick={onPress}>
      <span class="flex min-w-0 items-center gap-1.5 truncate">{label}</span>
      <Show when={count != null}><span class="text-[10px] text-(--color-text-muted)">{count}</span></Show>
    </button>
  );
  const railHeading = (text: string) => <h3 class="mt-3 mb-1 px-2 text-[10px] font-semibold uppercase tracking-wider text-(--color-text-muted) first:mt-0">{text}</h3>;
  const count = (pass: (sound: InstrumentPreset) => boolean) => library().filter(pass).length;

  return (
    <Portal>
      <div class="fixed inset-0 z-[100] flex items-start justify-center bg-(--color-scrim) px-4 pb-4 pt-[min(6vh,56px)] backdrop-blur-sm"
        classList={{ "pointer-events-none opacity-0": dragging() }}
        role="dialog" aria-modal="true" aria-labelledby="sound-picker-title" onClick={close}>
        <div class="flex max-h-[calc(100dvh-min(6vh,56px)-1rem)] w-full max-w-[1100px] flex-col overflow-hidden rounded-lg border border-(--color-border-strong) bg-(--color-surface) shadow-2xl"
          onClick={(event) => event.stopPropagation()}>
          <header class="flex shrink-0 items-center gap-3 border-b border-(--color-border) px-4 py-2.5">
            <h2 id="sound-picker-title" class="text-sm font-semibold">{props.title}</h2>
            <span class="text-[11px] text-(--color-text-muted)">Click a sound to hear it. Double-click or Enter picks it.</span>
            <button class="icon-button ml-auto" onClick={close} aria-label="Close the sound picker (Esc)" title="Close · Esc"><UiIcon name="close" size={16} /></button>
          </header>

          <div class="flex shrink-0 items-center gap-3 border-b border-(--color-border) px-4 py-2">
            <UiIcon name="search" size={15} class="text-(--color-text-muted)" />
            <input ref={(element) => { searchInput = element; queueMicrotask(() => element.isConnected && element.focus({ preventScroll: true })); }}
              type="search" aria-label="Search sounds" placeholder="Search by name or character: warm, squelchy, airy…"
              class="h-8 flex-1 rounded border border-(--color-border) bg-(--color-bg) px-2 text-sm outline-none focus:border-(--color-accent)"
              value={query()} onInput={(event) => setQuery(event.currentTarget.value)} onKeyDown={onKeyDown} />
            <Show when={props.onAudition}>
              <label class="flex shrink-0 cursor-pointer items-center gap-1.5 text-[11px] text-(--color-text-dim)">
                <input type="checkbox" checked={hearOnSelect()} onChange={toggleHear} class="accent-(--color-accent)" />
                Hear on click
              </label>
            </Show>
          </div>

          <div class="grid min-h-0 flex-1 grid-cols-[170px_minmax(0,1fr)_300px]">
            <nav class="min-h-0 overflow-y-auto border-r border-(--color-border) p-2" aria-label="Filter sounds">
              {railHeading("Sounds")}
              {railButton("All", library().length, showsEverything, () => setFilter(NO_FILTER))}
              <For each={kinds()}>{(kind) => railButton(kindLabel(kind), count((sound) => sound.category === kind),
                () => filter().kind === kind, () => setFilter({ ...filter(), own: null, kind: filter().kind === kind ? null : kind }))}</For>
              {railHeading("Instruments")}
              <For each={engines()}>{(engine) => railButton(engine, count((sound) => engineOf(sound.expression) === engine),
                () => filter().engine === engine, () => setFilter({ ...filter(), own: null, engine: filter().engine === engine ? null : engine }))}</For>
              {railHeading("Yours")}
              {railButton(<><UiIcon name="star" size={12} />Favourites</>, props.favourites?.size ?? 0, () => filter().own === "favourites", () => setOnly({ own: "favourites" }))}
              {railButton("Recently used", recent().length, () => filter().own === "recent", () => setOnly({ own: "recent" }))}
              {railButton("Saved sounds", count((sound) => sound.category === YOUR_SOUNDS), () => filter().own === "saved", () => setOnly({ own: "saved" }))}
              {railButton("Plugins", count((sound) => sound.category === "Plugins"), () => filter().own === "plugins", () => setOnly({ own: "plugins" }))}
              <Show when={props.onAddAudioTrack || props.onImportAudio}>
                {railHeading("Other tracks")}
                <Show when={props.onAddAudioTrack}>{railButton(<><UiIcon name="mic" size={12} />Audio track</>, null, () => false, () => { close(); props.onAddAudioTrack?.(); })}</Show>
                <Show when={props.onImportAudio}>{railButton(<><UiIcon name="audio" size={12} />Audio file…</>, null, () => false, () => { close(); props.onImportAudio?.(); })}</Show>
              </Show>
            </nav>

            <div ref={listEl} class="min-h-0 overflow-y-auto overscroll-contain py-1 outline-none focus-visible:ring-1 focus-visible:ring-inset focus-visible:ring-(--color-accent)"
              role="listbox" tabIndex={0} aria-label="Sounds" aria-activedescendant={selected() ? rowId(selected()!) : undefined}
              onKeyDown={onListKey} onKeyUp={onListKeyUp}>
              <Show when={results().length > 0} fallback={<p class="px-4 py-8 text-center text-sm text-(--color-text-muted)">No sounds match. Clear the search or pick another list.</p>}>
                <For each={groups()}>{(group) => (
                  <div role="group" aria-label={group.kind === CURRENT ? "Now" : kindLabel(group.kind)}>
                    <h4 class="sticky top-0 z-10 bg-(--color-surface) px-4 pt-2 pb-1 text-[10px] font-semibold uppercase tracking-wider text-(--color-text-muted)">
                      {group.kind === CURRENT ? "Now" : kindLabel(group.kind)}
                    </h4>
                    <For each={group.sounds}>{(sound) => (
                      <div id={rowId(sound)} data-preset-choice role="option" aria-selected={selected() === sound}
                        aria-label={sound.name} aria-description={sound.description}
                        class="grid cursor-pointer grid-cols-[44px_minmax(0,1fr)_auto] items-center gap-3 border-l-2 border-transparent px-4 py-1.5 hover:bg-(--color-panel-hi) aria-selected:border-(--color-accent) aria-selected:bg-(--color-accent)/10"
                        style={{ "touch-action": props.onDropAt ? "none" : undefined }}
                        onPointerDown={(event) => props.onDropAt && drag.start(event, { expression: sound.expression, name: sound.name })}
                        onClick={() => select(sound, true)} onDblClick={() => choose(sound)}>
                        <NoteShape expression={sound.expression} width={44} height={22} />
                        <span class="min-w-0 truncate text-xs">
                          <span class="font-semibold text-(--color-text)">{sound.name}</span>
                          <Show when={(sound.tags?.length ?? 0) > 0}><span class="ml-2 text-(--color-text-muted)">{sound.tags!.join(" · ")}</span></Show>
                        </span>
                        <span class="flex items-center gap-2 text-[10px] text-(--color-text-muted)">
                          <Show when={props.favourites?.has(sound.name)}><UiIcon name="star" size={11} class="text-(--color-accent-bright)" /></Show>
                          {engineOf(sound.expression)}
                        </span>
                      </div>
                    )}</For>
                  </div>
                )}</For>
              </Show>
            </div>

            <aside class="flex min-h-0 flex-col gap-3 overflow-y-auto border-l border-(--color-border) p-4" aria-label="Selected sound">
              <Show when={selected()} fallback={<p class="text-xs text-(--color-text-muted)">Pick a sound on the left.</p>}>
                {(sound) => (
                  <>
                    <div>
                      <p class="text-lg font-bold leading-tight">{sound().name}</p>
                      <p class="text-[11px] text-(--color-text-muted)">{sound().category === CURRENT ? "Now" : kindLabel(sound().category)} · {engineOf(sound().expression)}</p>
                    </div>
                    <NoteShape expression={draft() ?? sound().expression} width={268} height={56} filled />
                    <p class="text-xs leading-snug text-(--color-text-dim)">{sound().description}</p>
                    <Show when={(sound().tags?.length ?? 0) > 0}>
                      <p class="flex flex-wrap gap-1">
                        <For each={sound().tags}>{(tag) => (
                          <button class="rounded-full border border-(--color-border-strong) px-2 py-0.5 text-[10px] text-(--color-text-dim) hover:border-(--color-accent) hover:text-(--color-text)"
                            title={`Find sounds that are ${tag}`} onClick={() => { setFilter(NO_FILTER); setQuery(tag); searchInput?.focus(); }}>{tag}</button>
                        )}</For>
                      </p>
                    </Show>
                    <Show when={props.onAudition}>
                      <button class="flex items-center gap-2 rounded-md border border-(--color-border) bg-(--color-bg) px-2.5 py-2 text-left text-xs text-(--color-text-dim) hover:border-(--color-accent)"
                        onClick={() => props.onAudition?.(pickedOf(sound()))} aria-label={`Hear ${sound().name}`}>
                        <span class="grid size-6 place-items-center rounded-full bg-(--color-accent) text-(--color-bg)"><UiIcon name="play" size={11} /></span>
                        Plays {phrase()?.label ?? "a note"} in C minor
                      </button>
                    </Show>
                    <Show when={props.onPlayKeys}>
                      <div class="relative flex h-14 select-none overflow-hidden rounded border border-(--color-border)" aria-label="Keyboard: press a key, or the letters A to K with the list in focus">
                        <For each={Array.from({ length: KEYBOARD_KEYS }, (_, i) => i).filter((i) => !BLACK.has(i % 12))}>{(i) => (
                          <button class="flex-1 border-r border-black/30 bg-[#d9d7d1] hover:bg-[#ece9e2] aria-pressed:bg-(--color-accent)" tabIndex={-1}
                            aria-label={`Key ${i + 1}`} aria-pressed={held().has(keyboardLow() + i)}
                            onPointerDown={(event) => { event.preventDefault(); pressKey(keyboardLow() + i); }} />
                        )}</For>
                        <For each={Array.from({ length: KEYBOARD_KEYS }, (_, i) => i).filter((i) => BLACK.has(i % 12))}>{(i) => (
                          <button class="absolute top-0 h-[60%] w-[5%] rounded-b-sm bg-[#1b1e23] aria-pressed:bg-(--color-accent)" tabIndex={-1}
                            aria-label={`Key ${i + 1}`} aria-pressed={held().has(keyboardLow() + i)}
                            style={{ left: `${(whitesBefore(i) / whiteCount()) * 100 - 2.5}%` }}
                            onPointerDown={(event) => { event.preventDefault(); pressKey(keyboardLow() + i); }} />
                        )}</For>
                      </div>
                    </Show>
                    <Show when={shaping()}>
                      <div class="rounded-md border border-(--color-border) bg-(--color-bg)/70 p-2">
                        <SynthShape expression={draft() ?? sound().expression} onChange={(next) => {
                          setDraft(next);
                          if (sound().category === CURRENT) props.onShapeCurrent?.(next);
                        }} />
                      </div>
                    </Show>
                    <div class="mt-auto flex gap-2 pt-2">
                      <Show when={props.onToggleFavourite && sound().category !== CURRENT}>
                        <button class="chip-button hover:chip-button-hover" aria-pressed={props.favourites?.has(sound().name) ?? false}
                          aria-label={props.favourites?.has(sound().name) ? `Remove ${sound().name} from favourites` : `Add ${sound().name} to favourites`}
                          onClick={() => props.onToggleFavourite?.(sound().name)}>
                          <UiIcon name="star" size={13} class={props.favourites?.has(sound().name) ? "text-(--color-accent-bright)" : undefined} />
                        </button>
                      </Show>
                      <button class="chip-button hover:chip-button-hover flex-1" aria-pressed={shaping()} onClick={() => setShaping(!shaping())}>
                        {shaping() ? "Hide the shape" : "Shape it"}
                      </button>
                      <button class="flex-1 rounded-md bg-(--color-accent) px-3 py-1.5 text-xs font-semibold text-(--color-bg) hover:brightness-110"
                        onClick={() => choose(sound())}>{props.chooseLabel} ⏎</button>
                    </div>
                  </>
                )}
              </Show>
            </aside>
          </div>

          <footer class="flex shrink-0 flex-wrap gap-x-5 gap-y-1 border-t border-(--color-border) px-4 py-1.5 text-[11px] text-(--color-text-muted)">
            <span>↑ ↓ hear the next</span><span>⏎ pick</span><span>Tab, then A–K play the keys</span><span>Space plays it again</span><span>Esc closes</span>
          </footer>
        </div>
      </div>
    </Portal>
  );
}

/** The engines in the order a musician meets them, others after. */
const ENGINE_ORDER = ["Analog", "Supersaw", "FM", "Wavetable", "Plucked string", "Voice", "Noise", "Drum machine", "Sampler", "Custom"];
function engineOrder(a: string, b: string) {
  const at = (engine: string) => { const i = ENGINE_ORDER.indexOf(engine); return i < 0 ? ENGINE_ORDER.length : i; };
  return at(a) - at(b) || a.localeCompare(b);
}

const whiteCount = () => Array.from({ length: KEYBOARD_KEYS }, (_, i) => i).filter((i) => !BLACK.has(i % 12)).length;
const whitesBefore = (key: number) => Array.from({ length: key }, (_, i) => i).filter((i) => !BLACK.has(i % 12)).length;

/** A picture of how loud a note of the sound is over time: a pad rises
 *  slowly, a pluck spikes and fades, an organ is a block. A drum, which has
 *  no envelope to read, gets a hit. */
function NoteShape(props: { expression: string; width: number; height: number; filled?: boolean }): JSX.Element {
  const path = () => {
    const envelope = extractEnvelope(props.expression);
    const { width: w, height: h } = props;
    return envelope ? envelopePath(envelope, w, h, 2) : `M 2 ${h - 2} L 4 2 L ${Math.round(w * 0.4)} ${h - 2}`;
  };
  return (
    <svg width={props.width} height={props.height} viewBox={`0 0 ${props.width} ${props.height}`} aria-hidden="true" class="shrink-0 text-(--color-accent-bright)">
      <path d={path()} fill={props.filled ? "currentColor" : "none"} fill-opacity={props.filled ? 0.12 : undefined} stroke="currentColor" stroke-width={props.filled ? 2 : 1.5} stroke-linejoin="round" />
    </svg>
  );
}

const HEAR_KEY = "lovelace-daw:hear-on-select:v1";
function loadHearOnSelect(): boolean {
  try {
    return window.localStorage?.getItem(HEAR_KEY) !== "false";
  } catch {
    return true;
  }
}
function saveHearOnSelect(on: boolean) {
  try {
    window.localStorage?.setItem(HEAR_KEY, String(on));
  } catch {
    // A convenience. Without storage it is on each time.
  }
}
