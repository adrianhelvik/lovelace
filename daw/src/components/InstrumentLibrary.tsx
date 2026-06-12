import { For, Show, createMemo, createSignal, onCleanup, onMount, type JSX } from "solid-js";
import { INSTRUMENT_PRESETS, PRESET_CATEGORIES, synthesisType } from "../presets";
import SynthShape from "./SynthShape";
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
}

export default function InstrumentLibrary(props: Props): JSX.Element {
  const [search, setSearch] = createSignal("");
  const [activeCategory, setActiveCategory] = createSignal<string | null>(null);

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
    window.addEventListener("keydown", onKeyDown);
    onCleanup(() => window.removeEventListener("keydown", onKeyDown));
  });

  return (
    <div
      class="absolute inset-0 z-40 flex items-center justify-center bg-black/50 backdrop-blur-sm p-4"
      onClick={props.onClose}
      role="dialog"
      aria-modal="true"
      aria-labelledby="instrument-library-title"
    >
      <div
        class="w-full max-w-[720px] max-h-[90vh] flex flex-col bg-(--color-surface) rounded-lg border border-(--color-border-strong) shadow-2xl overflow-hidden"
        onClick={(e) => e.stopPropagation()}
      >
        <header class="flex items-center gap-3 px-5 py-3 border-b border-(--color-border) shrink-0">
          <span
            class="inline-block w-2 h-2 rounded-full"
            style={{ "background-color": props.trackColor }}
          />
          <h2 id="instrument-library-title" class="text-sm font-semibold">
            Instrument Library
            <span class="text-(--color-text-dim) font-normal">
              {" "}
              · {props.trackName}
            </span>
          </h2>
          {/* What kind of synth is this track playing right now? Derived from
              the expression's leading call — the affordance the raw `.lace`
              doesn't give non-readers. */}
          <span
            class="px-1.5 py-0.5 rounded text-[10px] uppercase tracking-wider bg-(--color-accent)/15 text-(--color-accent-bright) border border-(--color-accent)/30"
            title={synthesisType(props.currentExpression).blurb}
          >
            {synthesisType(props.currentExpression).label}
          </span>
          <button
            class="ml-auto chip-button hover:chip-button-hover"
            onClick={props.onClose}
            aria-label="close instrument library (Esc)"
          >
            Close
          </button>
        </header>

        <div class="px-5 py-3 border-b border-(--color-border) flex items-center gap-2">
          <input
            type="text"
            placeholder="search presets…"
            class="flex-1 px-3 py-1.5 text-sm bg-(--color-bg) border border-(--color-border) rounded outline-none focus:border-(--color-accent)"
            value={search()}
            onInput={(e) => setSearch(e.currentTarget.value)}
            autofocus
          />
        </div>

        {/* Category chips scroll horizontally — they must never shrink or
            wrap their labels, or the row collapses into a word-soup. */}
        <div class="px-5 py-2 border-b border-(--color-border) flex gap-1.5 overflow-x-auto">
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
        </div>

        <div class="flex-1 overflow-y-auto p-3">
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
                    <span class="px-1 py-px rounded text-[9px] uppercase tracking-wider bg-(--color-accent)/20 text-(--color-accent-bright) border border-(--color-accent)/40">
                      plugin
                    </span>
                    <span class="ml-auto text-[10px] text-(--color-text-muted) uppercase tracking-wider">
                      parameters
                    </span>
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
                        class="w-full text-left p-3 bg-(--color-bg) hover:bg-(--color-panel) border border-(--color-border) hover:border-(--color-border-strong) rounded transition-colors group"
                        classList={{
                          "border-(--color-accent)! bg-(--color-panel)!":
                            isActive,
                        }}
                        onClick={() => {
                          props.onSelect(preset.expression);
                          props.onClose();
                        }}
                      >
                        <div class="flex items-baseline gap-2 mb-1">
                          <span class="text-sm font-semibold text-(--color-text)">
                            {preset.name}
                          </span>
                          <span class="text-[10px] text-(--color-text-muted) uppercase tracking-wider">
                            {preset.category}
                          </span>
                          <span
                            class="ml-auto px-1 py-px rounded text-[9px] uppercase tracking-wider bg-(--color-panel) text-(--color-text-dim) border border-(--color-border) group-hover:text-(--color-text-muted)"
                            title={synthesisType(preset.expression).blurb}
                          >
                            {synthesisType(preset.expression).label}
                          </span>
                        </div>
                        <div class="text-xs text-(--color-text-dim) mb-2">
                          {preset.description}
                        </div>
                        <code class="text-[10px] text-(--color-text-muted) font-mono break-all block">
                          {preset.expression}
                        </code>
                      </button>
                    </li>
                  );
                }}
              </For>
            </ul>
          </Show>
        </div>

        <footer class="px-5 py-2 border-t border-(--color-border) text-[11px] text-(--color-text-muted)">
          You can also type any Lovelace expression directly in the track header.
        </footer>
      </div>
    </div>
  );
}
