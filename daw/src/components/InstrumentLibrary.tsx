import { For, Show, createMemo, createSignal, onCleanup, onMount, type JSX } from "solid-js";
import { INSTRUMENT_PRESETS, PRESET_CATEGORIES } from "../presets";
import { pluginInstrumentPresets } from "../plugins";

interface Props {
  currentExpression: string;
  trackName: string;
  trackColor: string;
  onSelect: (expr: string) => void;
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

        <div class="px-5 py-2 border-b border-(--color-border) flex gap-1.5 overflow-x-auto">
          <button
            class="chip-button text-xs"
            classList={{ "chip-button-hover": activeCategory() === null }}
            onClick={() => setActiveCategory(null)}
          >
            All
          </button>
          <For each={allCategories()}>
            {(cat) => (
              <button
                class="chip-button text-xs"
                classList={{ "chip-button-hover": activeCategory() === cat }}
                onClick={() => setActiveCategory(cat)}
              >
                {cat}
              </button>
            )}
          </For>
        </div>

        <div class="flex-1 overflow-y-auto p-3">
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
