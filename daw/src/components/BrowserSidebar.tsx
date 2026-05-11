import { For, Show, createMemo, createSignal, type JSX } from "solid-js";
import type { EffectSpec, Track } from "../types";
import { INSTRUMENT_PRESETS, PRESET_CATEGORIES } from "../presets";
import { EFFECT_CATALOG } from "../effects";

type Tab = "instruments" | "effects";

interface Props {
  tracks: Track[];
  /** Which track receives the next click; the user picks via the in-panel
   *  dropdown. `null` falls back to the first track. */
  targetTrackId: number | null;
  onChangeTarget: (trackId: number | null) => void;
  /** Apply a preset's Lovelace expression to the target track (Instruments). */
  onApplyPreset: (trackId: number, expression: string) => void;
  /** Append an effect (with its default params) to the target track's chain
   *  (Effects tab). */
  onAddEffect: (trackId: number, effect: EffectSpec) => void;
  onClose: () => void;
}

/** Persistent left-side panel listing the instrument presets by category.
 *  Lightweight cousin of `<InstrumentLibrary>` — no search, no inline
 *  expression preview, just one click to apply to whichever track the user
 *  picked in the header dropdown. Foundational for hosting effects /
 *  samples columns alongside in later sprints. */
export default function BrowserSidebar(props: Props): JSX.Element {
  const [tab, setTab] = createSignal<Tab>("instruments");
  const [openCats, setOpenCats] = createSignal<ReadonlySet<string>>(
    new Set(PRESET_CATEGORIES.slice(0, 3)), // first three open by default
  );

  function toggleCat(cat: string) {
    setOpenCats((s) => {
      const n = new Set(s);
      n.has(cat) ? n.delete(cat) : n.add(cat);
      return n;
    });
  }

  /** Resolve the effective target id (the dropdown's value, else first track,
   *  else null). */
  const effectiveTargetId = createMemo<number | null>(() => {
    const explicit = props.targetTrackId;
    if (explicit != null && props.tracks.some((t) => t.id === explicit))
      return explicit;
    return props.tracks[0]?.id ?? null;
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

  return (
    <aside class="shrink-0 w-[280px] flex flex-col bg-(--color-surface) border-r border-(--color-border) overflow-hidden">
      <header class="shrink-0 flex items-center px-3 py-2 border-b border-(--color-border)">
        <h2 class="text-[11px] font-semibold tracking-wider uppercase text-(--color-text-muted)">
          Browser
        </h2>
        <button
          class="ml-auto w-5 h-5 rounded text-xs text-(--color-text-muted) hover:bg-(--color-panel-hi) hover:text-(--color-text)"
          onClick={props.onClose}
          title="hide browser"
        >
          ✕
        </button>
      </header>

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
      </div>

      <div class="shrink-0 px-3 py-2 border-b border-(--color-border) flex items-center gap-2">
        <span class="text-[10px] uppercase tracking-wider text-(--color-text-muted) shrink-0">
          Apply to
        </span>
        <select
          class="flex-1 min-w-0 bg-(--color-bg) border border-(--color-border) rounded px-1.5 py-0.5 text-xs text-(--color-text) outline-none focus:border-(--color-accent)"
          value={effectiveTargetId() ?? ""}
          onChange={(e) => {
            const v = e.currentTarget.value;
            props.onChangeTarget(v === "" ? null : Number(v));
          }}
          disabled={props.tracks.length === 0}
        >
          <For each={props.tracks}>
            {(t) => <option value={t.id}>{t.name}</option>}
          </For>
        </select>
      </div>

      <div class="flex-1 min-h-0 overflow-y-auto">
        <Show when={tab() === "instruments"}>
          <For each={PRESET_CATEGORIES}>
            {(cat) => {
              const presets = INSTRUMENT_PRESETS.filter((p) => p.category === cat);
              const open = () => openCats().has(cat);
              return (
                <section>
                  <button
                    class="w-full flex items-center gap-2 px-3 py-1.5 text-left text-xs font-semibold text-(--color-text-dim) hover:bg-(--color-panel-hi) hover:text-(--color-text) border-b border-(--color-border)/50"
                    onClick={() => toggleCat(cat)}
                  >
                    <span class="text-[8px]">{open() ? "▼" : "▶"}</span>
                    <span class="flex-1">{cat}</span>
                    <span class="text-[10px] text-(--color-text-muted) tabular">
                      {presets.length}
                    </span>
                  </button>
                  <Show when={open()}>
                    <ul class="py-0.5">
                      <For each={presets}>
                        {(p) => (
                          <li>
                            <button
                              class="w-full flex flex-col items-start px-4 py-1 text-left hover:bg-(--color-panel-hi) text-(--color-text-dim) hover:text-(--color-text) transition-colors"
                              onClick={() => applyInstrument(p.expression)}
                              title={p.description}
                              disabled={effectiveTargetId() == null}
                            >
                              <span class="text-xs leading-tight">{p.name}</span>
                              <span class="text-[10px] text-(--color-text-muted) truncate w-full leading-tight">
                                {p.description}
                              </span>
                            </button>
                          </li>
                        )}
                      </For>
                    </ul>
                  </Show>
                </section>
              );
            }}
          </For>
        </Show>

        <Show when={tab() === "effects"}>
          <ul class="py-1">
            <For each={EFFECT_CATALOG}>
              {(def) => (
                <li>
                  <button
                    class="w-full flex flex-col items-start px-3 py-1.5 text-left hover:bg-(--color-panel-hi) text-(--color-text-dim) hover:text-(--color-text) transition-colors"
                    onClick={() => addEffect(def.kind)}
                    title={def.description}
                    disabled={effectiveTargetId() == null}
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
        </Show>
      </div>
    </aside>
  );
}
