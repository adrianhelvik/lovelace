import { For, Show, createMemo, createSignal, onMount, type JSX } from "solid-js";
import type { EffectSpec, Track } from "../types";
import { FAV_CATEGORY, INSTRUMENT_PRESETS, PRESET_CATEGORIES, USER_CATEGORY } from "../presets";
import type { InstrumentPreset } from "../presets";
import { EFFECT_CATALOG } from "../effects";
import type { UserEffectChain } from "../effects";

type Tab = "instruments" | "effects" | "patterns";

interface Props {
  tracks: Track[];
  /** Which track receives the next click; the user picks via selection or the
   *  in-panel dropdown. `null` deliberately means no destination. */
  targetTrackId: number | null;
  onChangeTarget: (trackId: number | null) => void;
  /** Apply a preset's Lovelace expression to the target track (Instruments). */
  onApplyPreset: (trackId: number, expression: string) => void;
  /** Append an effect (with its default params) to the target track's chain
   *  (Effects tab). */
  onAddEffect: (trackId: number, effect: EffectSpec) => void;
  /** User-saved presets (loaded from localStorage by App). */
  userPresets: InstrumentPreset[];
  /** Remove a user preset by name (the trash button next to each User row). */
  onRemoveUserPreset: (name: string) => void;
  /** User-saved effect chains. */
  userEffectChains: UserEffectChain[];
  /** Append the chain to the target track's effects. */
  onAppendEffectChain: (trackId: number, chain: import("../types").EffectSpec[]) => void;
  onRemoveUserEffectChain: (name: string) => void;
  /** Favourite preset names (by preset.name). */
  favorites: ReadonlySet<string>;
  /** Toggle a preset's favourite status. */
  onToggleFavorite: (name: string) => void;
  /** User-saved MIDI patterns (newest-first). */
  userPatterns: import("../patterns").UserPattern[];
  /** Apply a pattern to the *current* clip selection (App resolves "current"
   *  and shows the resize confirmation). */
  onApplyPattern: (pattern: import("../patterns").UserPattern) => void;
  /** Remove a saved pattern by name. */
  onRemoveUserPattern: (name: string) => void;
  /** Open the standalone Pattern Manager modal — full rename / delete UI. */
  onOpenPatternManager: () => void;
  onClose: () => void;
  /** Current sidebar width in px (persisted by App). */
  width: number;
  /** Live width update during drag; App debounces persistence. */
  onResize: (width: number) => void;
}

const MIN_BROWSER_WIDTH = 200;
const MAX_BROWSER_WIDTH = 520;

/** Persistent left-side panel listing the instrument presets by category and
 *  the effect catalog, with a text filter over both. Lightweight cousin of
 *  `<InstrumentLibrary>` — no inline expression preview, just one click to
 *  apply to whichever track the user picked in the header dropdown. */
export default function BrowserSidebar(props: Props): JSX.Element {
  const [tab, setTab] = createSignal<Tab>("instruments");
  const [openCats, setOpenCats] = createSignal<ReadonlySet<string>>(
    // Open Favourites + User by default (when populated) and the first three
    // built-in categories.
    new Set([FAV_CATEGORY, USER_CATEGORY, ...PRESET_CATEGORIES.slice(0, 3)]),
  );
  const [query, setQuery] = createSignal("");
  let searchInput: HTMLInputElement | undefined;
  onMount(() => queueMicrotask(() => searchInput?.focus()));
  const q = () => query().trim().toLowerCase();
  const searching = () => q() !== "";
  const hit = (...fields: string[]) =>
    !searching() || fields.some((f) => f.toLowerCase().includes(q()));

  // Favourites pinned above User, which pins above the built-in categories.
  const allCategories = createMemo(() => {
    const cats: string[] = [];
    if (props.favorites.size > 0) cats.push(FAV_CATEGORY);
    if (props.userPresets.length > 0) cats.push(USER_CATEGORY);
    return [...cats, ...PRESET_CATEGORIES];
  });
  const allPresets = createMemo<InstrumentPreset[]>(() => [
    ...props.userPresets,
    ...INSTRUMENT_PRESETS,
  ]);
  /** Instrument presets in `cat` matching the current filter. The synthetic
   *  Favorites category collects favourited presets from anywhere. */
  const presetsIn = (cat: string) => {
    if (cat === FAV_CATEGORY) {
      return allPresets().filter((p) => props.favorites.has(p.name) && hit(p.name, p.description, p.category));
    }
    return allPresets().filter((p) => p.category === cat && hit(p.name, p.description, p.category));
  };
  const filteredEffects = createMemo(() =>
    EFFECT_CATALOG.filter((d) => hit(d.label, d.description, d.kind)),
  );
  /** Open while searching (so matches are visible) or when expanded manually. */
  const catOpen = (cat: string) => searching() || openCats().has(cat);

  function toggleCat(cat: string) {
    setOpenCats((s) => {
      const n = new Set(s);
      n.has(cat) ? n.delete(cat) : n.add(cat);
      return n;
    });
  }

  /** Resolve only an explicit, still-existing target. Browsing must never
   * silently rewrite the first track because selection context was lost. */
  const effectiveTargetId = createMemo<number | null>(() => {
    const explicit = props.targetTrackId;
    if (explicit != null && props.tracks.some((t) => t.id === explicit))
      return explicit;
    return null;
  });

  function applyInstrument(expression: string) {
    const id = effectiveTargetId();
    if (id != null) props.onApplyPreset(id, expression);
  }

  function addEffect(kind: string) {
    const id = effectiveTargetId();
    if (id == null) return;
    const def = EFFECT_CATALOG.find((d) => d.kind === kind);
    if (!def) return;
    props.onAddEffect(id, {
      kind: def.kind,
      params: def.params.map((p) => p.default),
    });
  }

  // Drag-and-drop: each tile sets a custom MIME type so a track header can
  // accept it as a drop and apply / append directly. We set both the custom
  // type (carries the payload) and `text/plain` (fallback so the browser
  // shows a drag image and other tracks-of-thought drop targets see *some*
  // text).
  const INSTR_MIME = "application/x-lovelace-instrument";
  const FX_MIME = "application/x-lovelace-effect";
  function onInstrumentDragStart(e: DragEvent, expression: string, label: string) {
    if (!e.dataTransfer) return;
    e.dataTransfer.setData(INSTR_MIME, expression);
    e.dataTransfer.setData("text/plain", label);
    e.dataTransfer.effectAllowed = "copy";
  }
  function onEffectDragStart(e: DragEvent, kind: string, label: string) {
    if (!e.dataTransfer) return;
    e.dataTransfer.setData(FX_MIME, kind);
    e.dataTransfer.setData("text/plain", label);
    e.dataTransfer.effectAllowed = "copy";
  }
  const FX_CHAIN_MIME = "application/x-lovelace-effect-chain";
  function onEffectChainDragStart(e: DragEvent, chain: import("../types").EffectSpec[], label: string) {
    if (!e.dataTransfer) return;
    e.dataTransfer.setData(FX_CHAIN_MIME, JSON.stringify(chain));
    e.dataTransfer.setData("text/plain", label);
    e.dataTransfer.effectAllowed = "copy";
  }
  const PATTERN_MIME = "application/x-lovelace-pattern";
  function onPatternDragStart(e: DragEvent, pattern: import("../patterns").UserPattern) {
    if (!e.dataTransfer) return;
    e.dataTransfer.setData(PATTERN_MIME, JSON.stringify(pattern));
    e.dataTransfer.setData("text/plain", pattern.name);
    e.dataTransfer.effectAllowed = "copy";
  }

  const instrumentHasAnyMatch = () => allCategories().some((c) => presetsIn(c).length > 0);

  function onResizePointerDown(e: PointerEvent) {
    e.preventDefault();
    const startX = e.clientX;
    const startW = props.width;
    const move = (ev: PointerEvent) => {
      const next = Math.max(MIN_BROWSER_WIDTH, Math.min(MAX_BROWSER_WIDTH, startW + (ev.clientX - startX)));
      props.onResize(next);
    };
    const up = () => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
    };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
  }

  return (
    <aside
      class="shrink-0 relative flex flex-col bg-(--color-surface) border-r border-(--color-border) overflow-hidden"
      style={{ width: `${props.width}px` }}
    >
      <header class="shrink-0 flex items-center px-3 py-2 border-b border-(--color-border)">
        <h2 class="text-[11px] font-semibold tracking-wider uppercase text-(--color-text-muted)">
          Browser
        </h2>
        <button
          class="ml-auto w-5 h-5 rounded text-xs text-(--color-text-muted) hover:bg-(--color-panel-hi) hover:text-(--color-text)"
          onClick={props.onClose}
          title="hide browser (Shift-B)"
          aria-label="hide browser sidebar"
        >
          ✕
        </button>
      </header>
      {/* drag-to-resize handle sits over the right border. 6px hit-area
          centred on the border so the cursor lands on it without precision. */}
      <div
        class="absolute top-0 right-[-3px] bottom-0 w-1.5 cursor-col-resize z-10 group"
        onPointerDown={onResizePointerDown}
        title="drag to resize the browser"
        role="separator"
        aria-orientation="vertical"
        aria-label="resize browser sidebar"
      >
        <div class="absolute inset-y-0 left-[3px] w-px bg-transparent group-hover:bg-(--color-accent)/60 transition-colors" />
      </div>

      <div class="shrink-0 flex border-b border-(--color-border)">
        <button
          class="flex-1 py-1.5 text-[11px] uppercase tracking-wider transition-colors"
          classList={{
            "text-(--color-text) bg-(--color-panel-hi) border-b-2 border-(--color-accent)":
              tab() === "instruments",
            "text-(--color-text-muted) hover:text-(--color-text) hover:bg-(--color-panel-hi)/50":
              tab() !== "instruments",
          }}
          onClick={() => setTab("instruments")}
        >
          Instruments
        </button>
        <button
          class="flex-1 py-1.5 text-[11px] uppercase tracking-wider transition-colors"
          classList={{
            "text-(--color-text) bg-(--color-panel-hi) border-b-2 border-(--color-accent)":
              tab() === "effects",
            "text-(--color-text-muted) hover:text-(--color-text) hover:bg-(--color-panel-hi)/50":
              tab() !== "effects",
          }}
          onClick={() => setTab("effects")}
        >
          Effects
        </button>
        <button
          class="flex-1 py-1.5 text-[11px] uppercase tracking-wider transition-colors"
          classList={{
            "text-(--color-text) bg-(--color-panel-hi) border-b-2 border-(--color-accent)":
              tab() === "patterns",
            "text-(--color-text-muted) hover:text-(--color-text) hover:bg-(--color-panel-hi)/50":
              tab() !== "patterns",
          }}
          onClick={() => setTab("patterns")}
          title="user-saved MIDI patterns (save a clip's notes from its context menu)"
        >
          Patterns
        </button>
      </div>

      {/* Search */}
      <div class="shrink-0 px-3 py-2 border-b border-(--color-border)">
        <div class="relative">
          <input
            ref={searchInput}
            type="text"
            value={query()}
            onInput={(e) => setQuery(e.currentTarget.value)}
            placeholder={tab() === "instruments" ? "Filter instruments…" : "Filter effects…"}
            class="w-full bg-(--color-bg) border border-(--color-border) rounded px-2 py-1 pr-6 text-xs text-(--color-text) outline-none focus:border-(--color-accent) placeholder:text-(--color-text-muted)"
          />
          <Show when={query() !== ""}>
            <button
              class="absolute right-1 top-1/2 -translate-y-1/2 w-4 h-4 rounded text-[10px] text-(--color-text-muted) hover:text-(--color-text) hover:bg-(--color-panel-hi)"
              onClick={() => setQuery("")}
              title="clear"
            >
              ✕
            </button>
          </Show>
        </div>
      </div>

      <div class="shrink-0 px-3 py-2 border-b border-(--color-border) flex items-center gap-2">
        <span class="text-[10px] uppercase tracking-wider text-(--color-text-muted) shrink-0">
          Apply to
        </span>
        <select
          aria-label="Apply to track"
          class="flex-1 min-w-0 bg-(--color-bg) border border-(--color-border) rounded px-1.5 py-0.5 text-xs text-(--color-text) outline-none focus:border-(--color-accent)"
          value={effectiveTargetId() ?? ""}
          onChange={(e) => {
            const v = e.currentTarget.value;
            props.onChangeTarget(v === "" ? null : Number(v));
          }}
          disabled={props.tracks.length === 0}
        >
          <option value="">Select a track…</option>
          <For each={props.tracks}>
            {(t) => <option value={t.id}>{t.name}</option>}
          </For>
        </select>
      </div>

      <div class="flex-1 min-h-0 overflow-y-auto">
        <Show when={tab() === "instruments"}>
          <For each={allCategories()}>
            {(cat) => {
              const presets = () => presetsIn(cat);
              return (
                <Show when={presets().length > 0}>
                  <section>
                    <button
                      class="w-full flex items-center gap-2 px-3 py-1.5 text-left text-xs font-semibold text-(--color-text-dim) hover:bg-(--color-panel-hi) hover:text-(--color-text) border-b border-(--color-border)/50"
                      onClick={() => toggleCat(cat)}
                    >
                      <span class="text-[8px]">{catOpen(cat) ? "▼" : "▶"}</span>
                      <span class="flex-1">{cat}</span>
                      <span class="text-[10px] text-(--color-text-muted) tabular">
                        {presets().length}
                      </span>
                    </button>
                    <Show when={catOpen(cat)}>
                      <ul class="py-0.5">
                        <For each={presets()}>
                          {(p) => (
                            <li class="relative group/preset">
                              <button
                                class="w-full flex flex-col items-start px-4 py-1 pr-8 text-left hover:bg-(--color-panel-hi) text-(--color-text-dim) hover:text-(--color-text) transition-colors cursor-grab active:cursor-grabbing disabled:opacity-40 disabled:cursor-not-allowed"
                                onClick={() => applyInstrument(p.expression)}
                                title={`${p.description}\n\nClick to apply to “Apply to” track, or drag onto a track header.`}
                                disabled={effectiveTargetId() == null}
                                draggable={true}
                                onDragStart={(e) => onInstrumentDragStart(e, p.expression, p.name)}
                              >
                                <span class="text-xs leading-tight">{p.name}</span>
                                <span class="text-[10px] text-(--color-text-muted) truncate w-full leading-tight">
                                  {p.description}
                                </span>
                              </button>
                              {/* ★ favourite toggle — visible always when set, on hover otherwise. */}
                              <button
                                class="absolute right-1 top-1 w-4 h-4 rounded text-[12px] leading-none transition-opacity"
                                classList={{
                                  "text-(--color-accent-bright) opacity-100": props.favorites.has(p.name),
                                  "text-(--color-text-muted) hover:text-(--color-text) opacity-0 group-hover/preset:opacity-100":
                                    !props.favorites.has(p.name),
                                }}
                                onClick={(e) => {
                                  e.stopPropagation();
                                  props.onToggleFavorite(p.name);
                                }}
                                title={props.favorites.has(p.name) ? "Unfavourite" : "Favourite"}
                              >
                                ★
                              </button>
                              <Show when={p.category === USER_CATEGORY}>
                                <button
                                  class="absolute right-5 top-1 w-4 h-4 rounded text-[10px] text-(--color-text-muted) hover:text-red-300 hover:bg-(--color-panel) opacity-0 group-hover/preset:opacity-100"
                                  onClick={(e) => {
                                    e.stopPropagation();
                                    if (confirm(`Remove preset "${p.name}"?`)) {
                                      props.onRemoveUserPreset(p.name);
                                    }
                                  }}
                                  title="remove user preset"
                                >
                                  ✕
                                </button>
                              </Show>
                            </li>
                          )}
                        </For>
                      </ul>
                    </Show>
                  </section>
                </Show>
              );
            }}
          </For>
          <Show when={!instrumentHasAnyMatch()}>
            <p class="px-4 py-3 text-xs text-(--color-text-muted)">No instruments match “{query()}”.</p>
          </Show>
        </Show>

        <Show when={tab() === "effects"}>
          <Show when={props.userEffectChains.length > 0 && hit(USER_CATEGORY)}>
            <section>
              <div class="px-3 py-1.5 text-xs font-semibold text-(--color-text-dim) border-b border-(--color-border)/50">
                User chains
              </div>
              <ul class="py-0.5">
                <For each={props.userEffectChains.filter((c) => hit(c.name, c.description))}>
                  {(chain) => (
                    <li class="relative group/chain">
                      <button
                        class="w-full flex flex-col items-start px-4 py-1 text-left hover:bg-(--color-panel-hi) text-(--color-text-dim) hover:text-(--color-text) transition-colors cursor-grab active:cursor-grabbing disabled:opacity-40 disabled:cursor-not-allowed"
                        onClick={() => {
                          const id = effectiveTargetId();
                          if (id != null) props.onAppendEffectChain(id, chain.chain);
                        }}
                        title={`${chain.description}\n\nClick to append, or drag onto a track header.`}
                        disabled={effectiveTargetId() == null}
                        draggable={true}
                        onDragStart={(e) => onEffectChainDragStart(e, chain.chain, chain.name)}
                      >
                        <span class="text-xs leading-tight">{chain.name}</span>
                        <span class="text-[10px] text-(--color-text-muted) truncate w-full leading-tight">
                          {chain.description}
                        </span>
                      </button>
                      <button
                        class="absolute right-1 top-1 w-4 h-4 rounded text-[10px] text-(--color-text-muted) hover:text-red-300 hover:bg-(--color-panel) opacity-0 group-hover/chain:opacity-100"
                        onClick={(e) => {
                          e.stopPropagation();
                          if (confirm(`Remove effect chain "${chain.name}"?`)) {
                            props.onRemoveUserEffectChain(chain.name);
                          }
                        }}
                        title="remove user chain"
                      >
                        ✕
                      </button>
                    </li>
                  )}
                </For>
              </ul>
            </section>
          </Show>
          <ul class="py-1">
            <For each={filteredEffects()}>
              {(def) => (
                <li>
                  <button
                    class="w-full flex flex-col items-start px-3 py-1.5 text-left hover:bg-(--color-panel-hi) text-(--color-text-dim) hover:text-(--color-text) transition-colors cursor-grab active:cursor-grabbing disabled:opacity-40 disabled:cursor-not-allowed"
                    onClick={() => addEffect(def.kind)}
                    title={`${def.description}\n\nClick to append to “Apply to” track, or drag onto a track header.`}
                    disabled={effectiveTargetId() == null}
                    draggable={true}
                    onDragStart={(e) => onEffectDragStart(e, def.kind, def.label)}
                  >
                    <span class="text-xs leading-tight">{def.label}</span>
                    <span class="text-[10px] text-(--color-text-muted) truncate w-full leading-tight">
                      {def.description}
                    </span>
                  </button>
                </li>
              )}
            </For>
          </ul>
          <Show when={filteredEffects().length === 0}>
            <p class="px-4 py-3 text-xs text-(--color-text-muted)">No effects match “{query()}”.</p>
          </Show>
        </Show>

        <Show when={tab() === "patterns"}>
          <Show
            when={props.userPatterns.length > 0}
            fallback={
              <div class="px-4 py-3 text-xs text-(--color-text-muted)">
                No saved patterns yet. Right-click a clip → "Save notes as
                pattern…" to add one.
              </div>
            }
          >
            <ul class="py-1">
              <For
                each={props.userPatterns.filter((p) =>
                  searching() ? p.name.toLowerCase().includes(q()) : true,
                )}
              >
                {(p) => (
                  <li class="relative group/pattern">
                    <button
                      class="w-full flex flex-col items-start px-3 py-1.5 pr-7 text-left hover:bg-(--color-panel-hi) text-(--color-text-dim) hover:text-(--color-text) transition-colors cursor-grab active:cursor-grabbing"
                      onClick={() => props.onApplyPattern(p)}
                      title="click to apply to the current clip selection, or drag onto a clip in the arrangement"
                      draggable={true}
                      onDragStart={(e) => onPatternDragStart(e, p)}
                    >
                      <span class="text-xs leading-tight">{p.name}</span>
                      <span class="text-[10px] text-(--color-text-muted) tabular">
                        {p.length_bars} bar{p.length_bars === 1 ? "" : "s"} · {p.notes.length} note{p.notes.length === 1 ? "" : "s"}
                      </span>
                    </button>
                    <button
                      class="absolute right-1 top-1 w-4 h-4 rounded text-[10px] text-(--color-text-muted) hover:text-red-300 hover:bg-(--color-panel) opacity-0 group-hover/pattern:opacity-100"
                      onClick={(e) => {
                        e.stopPropagation();
                        if (confirm(`Remove pattern "${p.name}"?`)) props.onRemoveUserPattern(p.name);
                      }}
                      title="remove user pattern"
                    >
                      ✕
                    </button>
                  </li>
                )}
              </For>
            </ul>
            <div class="px-3 py-2 border-t border-(--color-border)">
              <button
                class="w-full chip-button hover:chip-button-hover text-[11px]"
                onClick={() => props.onOpenPatternManager()}
              >
                Manage patterns…
              </button>
            </div>
          </Show>
        </Show>
      </div>
    </aside>
  );
}
