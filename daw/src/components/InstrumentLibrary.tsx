import { For, Show, createMemo, createSignal, onCleanup, untrack, type JSX } from "solid-js";
import { Portal } from "solid-js/web";
import { rankSearch } from "../soundSearch";
import { closeOnEscape } from "../escapeDismiss";
import { INSTRUMENT_PRESETS, PRESET_CATEGORIES, PRESET_NAME_MIME, YOUR_SOUNDS, presetTileIcon, synthesisType, userPresetList, type InstrumentPreset } from "../presets";
import { waveformPath } from "../synthShape";
import SynthShape from "./SynthShape";
import { single } from "../lists";
import UiIcon from "./UiIcon";
import {
  instrumentDevice,
  instrumentParamValues,
  paramControls,
  pluginInstrumentPresets,
  withInstrumentParam,
} from "../plugins";

type Props = {
  currentExpression: string;
  trackName: string;
  trackColor: string;
  onClose: () => void;
  onAudition?: (expression: string, name: string) => void;
  /** Musical material used by Hear; omitted by libraries without a known source. */
  auditionSource?: string;
  /** Return true when the pointer drop was accepted and the library should close. */
  onDropPresetAt?: (preset: { expression: string; name: string }, clientX: number, clientY: number) => boolean | void;
  /** Reuse the library's real instrument UI inside another panel. Controls
   * shows sculpt/plugin parameters; browser shows search + preset cards. */
  embedded?: "controls" | "browser";
  /** The category the picker opens on. Default: all. */
  startCategory?: string;
  /** Leave out the presets this returns true for, such as whole kits in a
   *  picker for one pad. */
  leaveOut?: (preset: InstrumentPreset) => boolean;
} & ({
  /** Edit an existing sound. */
  onAdd?: undefined;
  /** Discrete change (picking a preset) — its own undo step. */
  onSelect: (expr: string, name: string) => void;
  /** Live change (plugin param knob drag) — coalesces in undo history. */
  onTweakInstrument: (expr: string) => void;
} | {
  /** Build a new sound. Tweaks change a draft that starts at
   * `currentExpression`, and nothing exists until a preset is picked or
   * "Add sound" is pressed. Closing the library drops the draft. */
  onAdd: (expression: string, name?: string) => void;
  onSelect?: undefined;
  onTweakInstrument?: undefined;
});

export default function InstrumentLibrary(props: Props): JSX.Element {
  // The draft starts from the sound as it is when the library opens; after that
  // it is the user's own working copy.
  const [draft, setDraft] = createSignal(untrack(() => props.currentExpression));
  const expression = () => (props.onAdd ? draft() : props.currentExpression);
  function tweak(next: string) {
    if (props.onAdd) setDraft(next);
    else props.onTweakInstrument(next);
  }
  /** A new sound starts from a sine draft, so its shaping controls are folded away. */
  const creating = () => !!props.onAdd;
  function choose(preset: { expression: string; name: string }) {
    if (props.onAdd) props.onAdd(preset.expression, preset.name);
    else props.onSelect(preset.expression, preset.name);
  }
  const [search, setSearch] = createSignal("");
  const [activeCategory, setActiveCategory] = createSignal<string | null>(untrack(() => props.startCategory) ?? null);
  const [customOpen, setCustomOpen] = createSignal(false);
  const [dragging, setDragging] = createSignal(false);
  let dragFrame: number | undefined;
  let searchInput: HTMLInputElement | undefined;
  let presetResults: HTMLDivElement | undefined;

  let cancelPointerDrag: (() => void) | undefined;
  let clearDragClick: (() => void) | undefined;

  function startPresetPointer(event: PointerEvent, preset: { expression: string; name: string }) {
    if (!props.onDropPresetAt || event.button !== 0 || !event.isPrimary) return;
    cancelPointerDrag?.();
    clearDragClick?.();
    const owner = (event.currentTarget as HTMLElement).ownerDocument.defaultView;
    if (!owner) return;
    const pointerId = event.pointerId;
    const startX = event.clientX;
    const startY = event.clientY;
    let moved = false;
    const cleanup = () => {
      owner.removeEventListener("pointermove", move);
      owner.removeEventListener("pointerup", up);
      owner.removeEventListener("pointercancel", cancel);
      owner.removeEventListener("blur", cancel);
      owner.removeEventListener("keydown", key);
      cancelPointerDrag = undefined;
      setDragging(false);
    };
    const suppressClick = () => {
      const swallow = (click: MouseEvent) => {
        click.preventDefault();
        click.stopImmediatePropagation();
        clearDragClick?.();
      };
      const timer = owner.setTimeout(() => clearDragClick?.(), 250);
      owner.addEventListener("click", swallow, true);
      clearDragClick = () => {
        owner.clearTimeout(timer);
        owner.removeEventListener("click", swallow, true);
        clearDragClick = undefined;
      };
    };
    const move = (next: PointerEvent) => {
      if (next.pointerId !== pointerId) return;
      if (!moved && Math.hypot(next.clientX - startX, next.clientY - startY) >= 6) {
        moved = true;
        setDragging(true);
      }
      if (moved) next.preventDefault();
    };
    const up = (next: PointerEvent) => {
      if (next.pointerId !== pointerId) return;
      if (moved) {
        next.preventDefault();
        suppressClick();
        // Keep the overlay non-interactive while the parent hit-tests the canvas.
        const accepted = props.onDropPresetAt?.({ expression: preset.expression, name: preset.name }, next.clientX, next.clientY);
        cleanup();
        if (accepted) props.onClose();
      } else cleanup();
    };
    const cancel = () => { if (moved) suppressClick(); cleanup(); };
    const key = (next: KeyboardEvent) => { if (next.key === "Escape") cancel(); };
    cancelPointerDrag = cleanup;
    owner.addEventListener("pointermove", move, { passive: false });
    owner.addEventListener("pointerup", up);
    owner.addEventListener("pointercancel", cancel);
    owner.addEventListener("blur", cancel);
    owner.addEventListener("keydown", key);
  }

  function startPresetDrag(event: DragEvent, expression: string, name: string) {
    if (!event.dataTransfer) return;
    event.dataTransfer.setData("application/x-lovelace-instrument", expression);
    event.dataTransfer.setData(PRESET_NAME_MIME, name);
    event.dataTransfer.setData("text/plain", name);
    event.dataTransfer.effectAllowed = "copy";
    // Keep the native drag source mounted while the sheet yields to canvas
    // drop targets. Waiting one frame preserves the browser's drag image.
    dragFrame = requestAnimationFrame(() => {
      dragFrame = undefined;
      setDragging(true);
    });
  }

  function endPresetDrag(event: DragEvent) {
    if (dragFrame != null) cancelAnimationFrame(dragFrame);
    dragFrame = undefined;
    setDragging(false);
    if (event.dataTransfer?.dropEffect === "copy") props.onClose();
  }

  onCleanup(() => {
    cancelPointerDrag?.();
    clearDragClick?.();
    if (dragFrame != null) cancelAnimationFrame(dragFrame);
  });

  // Plugin instruments surface as presets under a "Plugins" category alongside
  // the built-ins. Plugins are listed first so freshly-installed packages are
  // easy to find.
  const yourSounds = createMemo(() => userPresetList().map((preset) => ({ ...preset, category: YOUR_SOUNDS })));
  const allPresets = createMemo(() => [...yourSounds(), ...pluginInstrumentPresets(), ...INSTRUMENT_PRESETS]
    .filter((preset) => !props.leaveOut?.(preset)));
  const allCategories = createMemo(() => {
    const cats = [...PRESET_CATEGORIES];
    if (pluginInstrumentPresets().length > 0) cats.unshift("Plugins");
    if (yourSounds().length > 0) cats.unshift(YOUR_SOUNDS);
    return cats;
  });

  const filtered = createMemo(() => {
    const inCategory = allPresets().filter((p) => !activeCategory() || p.category === activeCategory());
    return rankSearch(search(), inCategory, (p) => ({ name: p.name, words: [p.category], text: [p.description, p.expression] }));
  });
  const presetGroups = createMemo(() => {
    const groups = new Map<string, InstrumentPreset[]>();
    for (const preset of filtered()) {
      const group = groups.get(preset.category) ?? [];
      group.push(preset);
      groups.set(preset.category, group);
    }
    return [...groups].map(([category, presets]) => ({ category, presets }));
  });

  // When the track's current instrument is a knobbable plugin instrument, the
  // params panel shows real sliders for it (reactive to both the catalog
  // loading and the expression changing as knobs move).
  const knobDevice = createMemo(() => instrumentDevice(expression()));

  function onKeyDown(e: KeyboardEvent) {
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      props.onClose();
    }
  }

  function selectPreset(preset: InstrumentPreset) {
    choose(preset);
    props.onClose();
  }

  function resultButtons() {
    return [...(presetResults?.querySelectorAll<HTMLButtonElement>("[data-preset-choice]") ?? [])];
  }

  /** Put the focus on result `button` and play it, so the arrow keys let a
   *  person hear each sound before picking one. */
  function reach(button: HTMLButtonElement | undefined) {
    if (!button) return;
    button.focus();
    const preset = filtered().find((p) => p.name === button.getAttribute("aria-label"));
    if (preset) props.onAudition?.(preset.expression, preset.name);
  }

  function onSearchKeyDown(event: KeyboardEvent) {
    if (event.key === "ArrowDown") {
      const first = resultButtons()[0];
      if (first) {
        event.preventDefault();
        reach(first);
      }
    } else if (event.key === "Enter") {
      const only = single(filtered());
      if (!only) return;
      event.preventDefault();
      selectPreset(only);
    }
  }

  /** The arrow keys move between the results and play each one. Enter picks
   *  the focused one. */
  function onPresetKeyDown(event: KeyboardEvent, preset: InstrumentPreset) {
    if (event.key === "Enter") {
      event.preventDefault();
      selectPreset(preset);
      return;
    }
    if (event.key !== "ArrowDown" && event.key !== "ArrowUp") return;
    const buttons = resultButtons();
    const index = buttons.indexOf(event.currentTarget as HTMLButtonElement);
    if (index < 0) return;
    event.preventDefault();
    if (event.key === "ArrowUp" && index === 0) searchInput?.focus();
    else reach(buttons[index + (event.key === "ArrowDown" ? 1 : -1)]);
  }

  // The dialog's own key handler covers Escape while focus is inside it.
  closeOnEscape(() => props.onClose(), () => !props.embedded);

  const picker = (
    <div
      class={props.embedded ? "flex h-full min-h-0 flex-col" : "fixed inset-0 z-[100] flex items-start justify-center bg-(--color-scrim) backdrop-blur-sm px-4 pb-4 pt-[min(8vh,72px)]"}
      classList={{ "pointer-events-none opacity-0": dragging() }}
      onClick={() => { if (!props.embedded) props.onClose(); }}
      role={props.embedded ? "group" : "dialog"}
      aria-modal={props.embedded ? undefined : "true"}
      aria-labelledby="instrument-library-title"
      onKeyDown={(event) => { if (!props.embedded) onKeyDown(event); }}
    >
      <div
        class={props.embedded ? "flex min-h-0 flex-1 flex-col" : "w-full max-w-[720px] max-h-[calc(100vh-min(8vh,72px)-1rem)] flex flex-col bg-(--color-surface) rounded-lg border border-(--color-border-strong) shadow-2xl overflow-hidden"}
        onClick={(e) => e.stopPropagation()}
      >
        <Show when={!props.embedded}><header class="flex items-center gap-3 px-4 py-2 border-b border-(--color-border) shrink-0">
          <span
            class="inline-block w-2 h-2 rounded-full"
            style={{ "background-color": props.trackColor }}
          />
          <h2 id="instrument-library-title" class="sr-only">Sounds</h2>
          <span class="text-sm font-medium">{props.trackName}</span>
          {/* What kind of synth is this track playing right now? Derived from
              the expression's leading call — the affordance the raw `.lace`
              doesn't give non-readers. */}
          <span
            class="text-(--color-accent-bright)"
            title={synthesisType(expression()).blurb}
          >
            <UiIcon name="wave" size={20} />
          </span>
          <span class="ml-auto" />
          <Show when={props.onAdd}>
            {(add) => (
              <button class="chip-button hover:chip-button-hover text-xs" onClick={() => { add()(draft()); props.onClose(); }}>
                Add sound
              </button>
            )}
          </Show>
          <button
            class="h-7 w-7 flex items-center justify-center rounded text-(--color-text-muted) hover:bg-(--color-panel-hi) hover:text-(--color-text)"
            onClick={() => props.onClose()}
            aria-label="Close the sounds (Esc)"
            title="Close · Esc"
          >
            <UiIcon name="close" size={16} />
          </button>
        </header></Show>

        <Show when={props.embedded !== "controls"}>
        <div class="px-4 py-2 flex items-center gap-2">
          <UiIcon name="search" size={15} class="text-(--color-text-muted)" />
          <input
            ref={(element) => { searchInput = element; queueMicrotask(() => { if (element.isConnected) element.focus({ preventScroll: true }); }); }}
            type="search"
            aria-label="Search presets"
            placeholder="Search sounds by name or character"
            class="flex-1 h-8 px-2 text-sm bg-(--color-bg) border border-(--color-border) rounded outline-none focus:border-(--color-accent)"
            value={search()}
            onInput={(e) => setSearch(e.currentTarget.value)}
            onKeyDown={onSearchKeyDown}
          />
        </div>
        </Show>

        {/* Wrap categories so each label remains visible at narrow widths. */}
        <Show when={props.embedded !== "controls"}><div class="px-5 py-2 border-b border-(--color-border) flex flex-wrap gap-1.5">
          <button
            class="toggle shrink-0 whitespace-nowrap rounded-md border border-(--color-border) px-3 py-1 text-xs font-medium"
            aria-pressed={activeCategory() === null}
            onClick={() => setActiveCategory(null)}
          >
            All
          </button>
          <For each={allCategories()}>
            {(cat) => (
              <button
                class="toggle shrink-0 whitespace-nowrap rounded-md border border-(--color-border) px-3 py-1 text-xs font-medium"
                aria-pressed={activeCategory() === cat}
                onClick={() => setActiveCategory(cat)}
              >
                {cat}
              </button>
            )}
          </For>
        </div></Show>

        <div class={props.embedded ? "min-h-0 flex-1 overflow-y-auto overscroll-contain" : "flex-1 overflow-y-auto overscroll-contain p-3"}>
          <Show when={creating() && props.embedded !== "browser"}>
            <section class="mb-3 rounded-md border border-(--color-border) bg-(--color-bg)/70 p-3" aria-label="Design your own sound">
              <button class="flex w-full items-center justify-between gap-3 rounded text-left focus-visible:outline focus-visible:outline-2 focus-visible:outline-(--color-accent)" aria-expanded={customOpen()} onClick={() => setCustomOpen((open) => !open)}>
                <span class="flex flex-col gap-0.5">
                  <span class="text-xs font-semibold text-(--color-text)">Design your own sound</span>
                  <span class="text-[11px] text-(--color-text-dim)">Start with a sine wave and shape it yourself.</span>
                </span>
                <span class="shrink-0 text-[11px] text-(--color-accent-bright)">{customOpen() ? "Hide controls" : "Show controls"}</span>
              </button>
              <Show when={customOpen()}>
                <div class="mt-3 border-t border-(--color-border) pt-3">
                  <SynthShape expression={expression()} onChange={tweak} />
                </div>
              </Show>
            </section>
          </Show>
          <Show when={props.embedded !== "browser" && !creating()}>
          <SynthShape expression={expression()} onChange={tweak} wide={props.embedded === "controls"} />
          <Show when={knobDevice()}>
            {(device) => {
              const controls = createMemo(() => paramControls(device()));
              const values = createMemo(() =>
                instrumentParamValues(expression(), device()),
              );
              return (
                <div class="mb-3 bg-(--color-bg) border border-(--color-border) rounded p-3">
                  <div class="flex items-center gap-2 mb-2">
                    <span class="text-sm font-semibold">{device().name}</span>
                  </div>
                  <div class="flex flex-col gap-1.5">
                    <For each={controls()}>
                      {(c, i) => {
                        const v = () => values()[i()] ?? c.default;
                        return (
                          <div class="flex items-center gap-2 text-[10px] font-mono text-(--color-text-muted) tabular">
                            <span class="w-24 shrink-0 truncate" title={c.name}>
                              {c.name}
                            </span>
                            <input
                              type="range"
                              min={c.min}
                              max={c.max}
                              step={c.step}
                              value={v()}
                              onInput={(e) =>
                                tweak(
                                  withInstrumentParam(expression(), device(), i(), Number(e.currentTarget.value)),
                                )
                              }
                              onDblClick={() =>
                                tweak(
                                  withInstrumentParam(expression(), device(), i(), c.default),
                                )
                              }
                              class="flex-1 h-1 accent-(--color-accent)"
                              title="drag to set · double-click to reset to default"
                            />
                            <span class="w-16 text-right shrink-0">
                              {(c.step >= 1 ? v().toFixed(0) : v().toFixed(2))}
                              {c.unit ? ` ${c.unit}` : ""}
                            </span>
                          </div>
                        );
                      }}
                    </For>
                  </div>
                </div>
              );
            }}
          </Show>
          </Show>
          <Show when={props.embedded !== "controls"}>
          <div class="mb-3 flex flex-wrap items-baseline justify-between gap-x-4 gap-y-1 px-0.5 text-[11px] text-(--color-text-muted)">
            <span role="status">
              {filtered().length} {filtered().length === 1 ? "sound" : "sounds"}
              <Show when={filtered().length === 1}> · Enter to choose</Show>
            </span>
            <Show when={props.onAudition}>
              <span>{props.auditionSource
                ? `Hear with ${props.auditionSource} before choosing`
                : "Hear a sound before choosing it"}</span>
            </Show>
          </div>
          <Show
            when={filtered().length > 0}
            fallback={
              <div class="text-center text-(--color-text-muted) py-8 text-sm">
                No sounds match your search or category.
              </div>
            }
          >
            <div ref={presetResults} class="space-y-5">
              <For each={presetGroups()}>{(group) => (
                <section aria-label={`${group.category} sounds`}>
                  <h3 aria-label={`${group.category}, ${group.presets.length} sounds`} class="mb-2 flex items-baseline gap-2 px-0.5 text-[11px] font-semibold uppercase tracking-wider text-(--color-text-dim)">
                    {group.category}
                    <span class="font-normal tracking-normal text-(--color-text-muted)">{group.presets.length}</span>
                  </h3>
                  <ul class="grid grid-cols-1 gap-2 sm:grid-cols-2">
                    <For each={group.presets}>
                      {(preset) => {
                        const isActive = preset.expression === expression();
                        const icon = presetTileIcon(preset.expression);
                        const family = synthesisType(preset.expression);
                        return (
                          <li class="flex min-w-0 rounded-md border border-(--color-border) bg-(--color-bg) transition-colors hover:border-(--color-border-strong) hover:bg-(--color-panel)/55 focus-within:border-(--color-accent)">
                            <button
                              data-preset-choice
                              aria-label={preset.name}
                              aria-description={preset.description}
                              class="group flex min-h-[76px] min-w-0 flex-1 items-start gap-3 rounded-l-md px-3 py-3 text-left focus-visible:outline focus-visible:outline-2 focus-visible:outline-(--color-accent)"
                              classList={{
                                "bg-(--color-accent)/10": isActive,
                                "cursor-grab active:cursor-grabbing": !!props.onDropPresetAt,
                              }}
                              onClick={() => selectPreset(preset)}
                              onKeyDown={(event) => onPresetKeyDown(event, preset)}
                              style={{ "touch-action": props.onDropPresetAt ? "none" : undefined }}
                              onPointerDown={(event) => startPresetPointer(event, preset)}
                              draggable={!props.onDropPresetAt}
                              onDragStart={(event) => startPresetDrag(event, preset.expression, preset.name)}
                              onDragEnd={endPresetDrag}
                            >
                              <span class="grid h-9 w-9 shrink-0 place-items-center rounded-md border border-(--color-accent)/20 bg-(--color-accent)/10 font-mono text-[11px] font-semibold text-(--color-accent-bright)" aria-hidden="true">
                                {icon.kind === "wave"
                                  ? <svg width="28" height="20" viewBox="0 0 28 20" fill="none"><path d={waveformPath(icon.wave, 28, 20, 2)} stroke="currentColor" stroke-width="1.5" /></svg>
                                  : icon.kind === "drum"
                                    ? <UiIcon name="drums" size={20} />
                                    : icon.text}
                              </span>
                              <span class="flex min-w-0 flex-1 flex-col gap-1">
                                <span class="truncate text-xs font-semibold text-(--color-text)">{preset.name}</span>
                                <span class="line-clamp-2 text-[11px] leading-snug text-(--color-text-dim)">{preset.description}</span>
                                <Show when={family.id !== "subtractive" && family.label !== preset.category}>
                                  <span class="text-[10px] text-(--color-text-muted)">{family.label} synthesis</span>
                                </Show>
                              </span>
                            </button>
                            <Show when={props.onAudition}>
                              <button
                                class="my-2 mr-2 grid h-8 w-8 shrink-0 place-items-center self-start rounded-md border border-(--color-border-strong) text-(--color-text-dim) hover:border-(--color-accent) hover:text-(--color-accent-bright) focus-visible:outline focus-visible:outline-2 focus-visible:outline-(--color-accent)"
                                aria-label={`Hear ${preset.name}`}
                                title={`Hear ${preset.name}`}
                                onPointerDown={(event) => event.stopPropagation()}
                                onClick={() => props.onAudition?.(preset.expression, preset.name)}
                              >
                                <UiIcon name="play" size={13} />
                              </button>
                            </Show>
                          </li>
                        );
                      }}
                    </For>
                  </ul>
                </section>
              )}</For>
            </div>
          </Show>
          </Show>
        </div>

      </div>
    </div>
  );
  // As a dialog, the picker covers the window. Inside a pane it would be cut
  // off when the piano roll or another panel shrinks that pane.
  return <Show when={props.embedded} fallback={<Portal>{picker}</Portal>}>{picker}</Show>;
}
