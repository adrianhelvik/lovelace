import { For, Show, createMemo, createSignal, onCleanup, onMount, type JSX } from "solid-js";
import { INSTRUMENT_PRESETS, PRESET_CATEGORIES, synthesisType } from "../presets";
import SynthShape from "./SynthShape";
import UiIcon from "./UiIcon";
import {
  instrumentDevice,
  instrumentParamValues,
  paramControls,
  pluginInstrumentPresets,
  withInstrumentParam,
} from "../plugins";

interface Props {
  currentExpression: string;
  trackName: string;
  trackColor: string;
  /** Discrete change (picking a preset) — its own undo step. */
  onSelect: (expr: string) => void;
  /** Live change (plugin param knob drag) — coalesces in undo history. */
  onTweakInstrument: (expr: string) => void;
  onClose: () => void;
  /** Return true when the pointer drop was accepted and the library should close. */
  onDropPresetAt?: (expression: string, clientX: number, clientY: number) => boolean | void;
  /** Reuse the library's real instrument UI inside another panel. Controls
   * shows sculpt/plugin parameters; browser shows search + preset cards. */
  embedded?: "controls" | "browser";
}

export default function InstrumentLibrary(props: Props): JSX.Element {
  const [search, setSearch] = createSignal("");
  const [activeCategory, setActiveCategory] = createSignal<string | null>(null);
  const [dragging, setDragging] = createSignal(false);
  let dragFrame: number | undefined;

  let cancelPointerDrag: (() => void) | undefined;
  let clearDragClick: (() => void) | undefined;

  function startPresetPointer(event: PointerEvent, expression: string) {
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
        const accepted = props.onDropPresetAt?.(expression, next.clientX, next.clientY);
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
  const allPresets = createMemo(() => [...pluginInstrumentPresets(), ...INSTRUMENT_PRESETS]);
  const allCategories = createMemo(() => {
    const cats = [...PRESET_CATEGORIES];
    if (pluginInstrumentPresets().length > 0) cats.unshift("Plugins");
    return cats;
  });

  const filtered = createMemo(() => {
    const q = search().trim().toLowerCase();
    return allPresets().filter((p) => {
      if (activeCategory() && p.category !== activeCategory()) return false;
      if (!q) return true;
      return (
        p.name.toLowerCase().includes(q) ||
        p.description.toLowerCase().includes(q) ||
        p.expression.toLowerCase().includes(q)
      );
    });
  });

  // When the track's current instrument is a knobbable plugin instrument, the
  // params panel shows real sliders for it (reactive to both the catalog
  // loading and the expression changing as knobs move).
  const knobDevice = createMemo(() => instrumentDevice(props.currentExpression));

  function onKeyDown(e: KeyboardEvent) {
    if (e.key === "Escape") {
      e.stopPropagation();
      props.onClose();
    }
  }

  onMount(() => {
    if (props.embedded) return;
    window.addEventListener("keydown", onKeyDown);
    onCleanup(() => window.removeEventListener("keydown", onKeyDown));
  });

  return (
    <div
      class={props.embedded ? "min-h-0" : "absolute inset-0 z-40 flex items-center justify-center bg-black/50 backdrop-blur-sm p-4"}
      classList={{ "pointer-events-none opacity-0": dragging() }}
      onClick={props.embedded ? undefined : props.onClose}
      role={props.embedded ? "group" : "dialog"}
      aria-modal={props.embedded ? undefined : "true"}
      aria-labelledby="instrument-library-title"
    >
      <div
        class={props.embedded ? "flex min-h-0 flex-col" : "w-full max-w-[720px] max-h-[90vh] flex flex-col bg-(--color-surface) rounded-lg border border-(--color-border-strong) shadow-2xl overflow-hidden"}
        onClick={(e) => e.stopPropagation()}
      >
        <Show when={!props.embedded}><header class="flex items-center gap-3 px-4 py-2 border-b border-(--color-border) shrink-0">
          <span
            class="inline-block w-2 h-2 rounded-full"
            style={{ "background-color": props.trackColor }}
          />
          <h2 id="instrument-library-title" class="sr-only">Instrument Library</h2>
          <span class="text-sm font-medium">{props.trackName}</span>
          {/* What kind of synth is this track playing right now? Derived from
              the expression's leading call — the affordance the raw `.lace`
              doesn't give non-readers. */}
          <span
            class="text-(--color-accent-bright)"
            title={synthesisType(props.currentExpression).blurb}
          >
            <UiIcon name="wave" size={20} />
          </span>
          <button
            class="ml-auto h-7 w-7 flex items-center justify-center rounded text-(--color-text-muted) hover:bg-(--color-panel-hi) hover:text-(--color-text)"
            onClick={props.onClose}
            aria-label="close instrument library (Esc)"
            title="Close · Esc"
          >
            <UiIcon name="close" size={16} />
          </button>
        </header></Show>

        <Show when={props.embedded !== "controls"}>
        <div class="px-4 py-2 flex items-center gap-2">
          <UiIcon name="search" size={15} class="text-(--color-text-muted)" />
          <input
            type="search"
            aria-label="Search presets"
            placeholder="Search"
            class="flex-1 h-8 px-2 text-sm bg-(--color-bg) border border-(--color-border) rounded outline-none focus:border-(--color-accent)"
            value={search()}
            onInput={(e) => setSearch(e.currentTarget.value)}
            autofocus
          />
        </div>
        </Show>

        {/* Category chips scroll horizontally — they must never shrink or
            wrap their labels, or the row collapses into a word-soup. */}
        <Show when={props.embedded !== "controls"}><div class="px-5 py-2 border-b border-(--color-border) flex gap-1.5 overflow-x-auto">
          <button
            class="chip-button text-xs whitespace-nowrap shrink-0"
            classList={{ "chip-button-hover": activeCategory() === null }}
            onClick={() => setActiveCategory(null)}
          >
            All
          </button>
          <For each={allCategories()}>
            {(cat) => (
              <button
                class="chip-button text-xs whitespace-nowrap shrink-0"
                classList={{ "chip-button-hover": activeCategory() === cat }}
                onClick={() => setActiveCategory(cat)}
              >
                {cat}
              </button>
            )}
          </For>
        </div></Show>

        <div class={props.embedded ? "min-h-0 flex-1 overflow-y-auto" : "flex-1 overflow-y-auto p-3"}>
          <Show when={props.embedded !== "browser"}>
          <SynthShape expression={props.currentExpression} onChange={props.onTweakInstrument} />
          <Show when={knobDevice()}>
            {(device) => {
              const controls = createMemo(() => paramControls(device()));
              const values = createMemo(() =>
                instrumentParamValues(props.currentExpression, device()),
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
                                props.onTweakInstrument(
                                  withInstrumentParam(props.currentExpression, device(), i(), Number(e.currentTarget.value)),
                                )
                              }
                              onDblClick={() =>
                                props.onTweakInstrument(
                                  withInstrumentParam(props.currentExpression, device(), i(), c.default),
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
          <Show
            when={filtered().length > 0}
            fallback={
              <div class="text-center text-(--color-text-muted) py-8 text-sm">
                no presets match
              </div>
            }
          >
            <ul class="grid grid-cols-2 gap-2">
              <For each={filtered()}>
                {(preset) => {
                  const isActive = preset.expression === props.currentExpression;
                  return (
                    <li>
                      <button
                        class="w-full h-11 flex items-center gap-2.5 text-left px-3 bg-(--color-bg) hover:bg-(--color-panel) border border-(--color-border) hover:border-(--color-border-strong) rounded transition-colors group cursor-grab active:cursor-grabbing"
                        classList={{
                          "border-(--color-accent)! bg-(--color-panel)!":
                            isActive,
                        }}
                        onClick={() => {
                          props.onSelect(preset.expression);
                          props.onClose();
                        }}
                        title={preset.description}
                        style={{ "touch-action": props.onDropPresetAt ? "none" : undefined }}
                        onPointerDown={(event) => startPresetPointer(event, preset.expression)}
                        draggable={!props.onDropPresetAt}
                        onDragStart={(event) => startPresetDrag(event, preset.expression, preset.name)}
                        onDragEnd={endPresetDrag}
                      >
                        <UiIcon name="wave" size={26} class="shrink-0 text-(--color-accent-bright)/70" />
                        <span class="text-xs font-medium truncate flex-1 text-(--color-text)">{preset.name}</span>
                        <UiIcon name="grip" size={14} class="text-(--color-text-muted)/45 group-hover:text-(--color-text-muted)" />
                      </button>
                    </li>
                  );
                }}
              </For>
            </ul>
          </Show>
          </Show>
        </div>

      </div>
    </div>
  );
}
