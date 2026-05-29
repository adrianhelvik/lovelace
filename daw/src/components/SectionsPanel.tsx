import { For, Show, createSignal, onCleanup, onMount, type JSX } from "solid-js";
import type { Section, SectionTransforms, Session, Track } from "../types";

interface Props {
  session: Session;
  /** Persist the whole section list (App sorts + commits one undo step). */
  onChange: (sections: Section[]) => void;
  /** Jump the transport / arrangement to a bar (clicking a section). */
  onSeekBar?: (bar: number) => void;
  onClose: () => void;
}

/** The four per-section override fields, with their range + default reader. */
const FIELDS: ReadonlyArray<{
  key: keyof SectionTransforms;
  label: string;
  min: number;
  max: number;
  step: number;
  def: (t: Track, s: Session) => number;
  fmt: (v: number) => string;
}> = [
  { key: "volume", label: "Vol", min: 0, max: 1.5, step: 0.01, def: (t) => t.volume ?? 1, fmt: (v) => v.toFixed(2) },
  { key: "pan", label: "Pan", min: -1, max: 1, step: 0.01, def: (t) => t.pan ?? 0, fmt: (v) => (Math.abs(v) < 1e-3 ? "C" : (v < 0 ? "L" : "R") + Math.round(Math.abs(v) * 100)) },
  { key: "transpose", label: "Transp", min: -48, max: 48, step: 1, def: (t) => t.transpose ?? 0, fmt: (v) => `${v > 0 ? "+" : ""}${v}` },
  { key: "swing", label: "Swing", min: 0, max: 1, step: 0.01, def: (t, s) => t.swing ?? s.swing ?? 0, fmt: (v) => `${Math.round(v * 100)}%` },
];

export default function SectionsPanel(props: Props): JSX.Element {
  const sections = () => props.session.sections ?? [];
  // Non-group tracks are the only ones with their own mix transforms.
  const tracks = () => props.session.tracks.filter((t) => !t.is_group);

  const [selected, setSelected] = createSignal(0);
  const sel = () => sections()[selected()] ?? null;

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

  /** Replace section `i` with `next` (immutably) and persist. */
  function updateSection(i: number, next: Section) {
    props.onChange(sections().map((s, j) => (j === i ? next : s)));
  }

  function addSection() {
    const existing = sections();
    // Default span: one 4-bar block after the last section (or at bar 0).
    const startBar = existing.length ? Math.max(...existing.map((s) => s.start_bar + s.length_bars)) : 0;
    const name = `Section ${existing.length + 1}`;
    props.onChange([...existing, { name, start_bar: startBar, length_bars: 4, track_overrides: {} }]);
    setSelected(existing.length);
  }

  function removeSection(i: number) {
    props.onChange(sections().filter((_, j) => j !== i));
    setSelected((cur) => Math.max(0, Math.min(cur, sections().length - 2)));
  }

  /** Set / clear one track's override of one field within the selected section. */
  function setOverride(track: Track, key: keyof SectionTransforms, value: number | undefined) {
    const i = selected();
    const s = sel();
    if (!s) return;
    const overrides = { ...(s.track_overrides ?? {}) };
    const cur: SectionTransforms = { ...(overrides[String(track.id)] ?? {}) };
    if (value === undefined) delete (cur as Record<string, number | undefined>)[key];
    else (cur as Record<string, number>)[key] = value;
    // Drop an all-empty override entry so the section stays sparse.
    if (cur.pan == null && cur.volume == null && cur.transpose == null && cur.swing == null) {
      delete overrides[String(track.id)];
    } else {
      overrides[String(track.id)] = cur;
    }
    updateSection(i, { ...s, track_overrides: overrides });
  }

  const overrideOf = (track: Track, key: keyof SectionTransforms): number | undefined =>
    sel()?.track_overrides?.[String(track.id)]?.[key];

  return (
    <div
      class="absolute inset-0 z-50 flex items-center justify-center bg-black/50 backdrop-blur-sm p-4"
      onClick={props.onClose}
      role="dialog"
      aria-modal="true"
      aria-label="Sections"
    >
      <div
        class="w-full max-w-[860px] max-h-[90vh] flex flex-col bg-(--color-surface) rounded-lg border border-(--color-border-strong) shadow-2xl overflow-hidden"
        onClick={(e) => e.stopPropagation()}
      >
        <header class="flex items-center gap-3 px-5 py-3 border-b border-(--color-border)">
          <h2 class="text-sm font-semibold text-(--color-text)">Sections</h2>
          <span class="text-[11px] text-(--color-text-muted)">per-section mix overrides — verse / chorus levels, pans, transpose, swing</span>
          <button class="ml-auto chip-button hover:chip-button-hover px-2" onClick={addSection}>+ Add section</button>
          <button
            class="text-(--color-text-muted) hover:text-(--color-text) w-6 h-6 rounded hover:bg-(--color-panel-hi)"
            onClick={props.onClose}
            title="close (Esc)"
          >
            ✕
          </button>
        </header>

        <div class="flex-1 min-h-0 flex">
          {/* Section list */}
          <div class="w-56 shrink-0 border-r border-(--color-border) overflow-auto">
            <Show
              when={sections().length > 0}
              fallback={<div class="p-4 text-[11px] text-(--color-text-muted)">No sections yet. Add one to record per-section mix moves.</div>}
            >
              <For each={sections()}>
                {(s, i) => (
                  <div
                    class="px-3 py-2 border-b border-(--color-border) cursor-pointer text-xs"
                    classList={{
                      "bg-(--color-panel-hi)": selected() === i(),
                      "hover:bg-(--color-panel)": selected() !== i(),
                    }}
                    onClick={() => {
                      setSelected(i());
                      props.onSeekBar?.(s.start_bar);
                    }}
                  >
                    <input
                      class="bg-transparent text-(--color-text) font-semibold w-full outline-none focus:bg-(--color-panel) rounded px-1 -ml-1"
                      value={s.name}
                      onClick={(e) => e.stopPropagation()}
                      onChange={(e) => updateSection(i(), { ...s, name: e.currentTarget.value })}
                    />
                    <div class="flex items-center gap-1 mt-1 text-[10px] font-mono text-(--color-text-muted) tabular">
                      <span title="start bar (1-based)">bar
                        <input
                          type="number"
                          min="0"
                          class="w-12 mx-1 bg-(--color-panel) border border-(--color-border) rounded px-1 text-right"
                          value={s.start_bar + 1}
                          onClick={(e) => e.stopPropagation()}
                          onChange={(e) => {
                            const b = Math.max(0, Math.floor(Number(e.currentTarget.value)) - 1);
                            if (Number.isFinite(b)) updateSection(i(), { ...s, start_bar: b });
                          }}
                        />
                      </span>
                      <span title="length in bars">×
                        <input
                          type="number"
                          min="1"
                          class="w-10 mx-1 bg-(--color-panel) border border-(--color-border) rounded px-1 text-right"
                          value={s.length_bars}
                          onClick={(e) => e.stopPropagation()}
                          onChange={(e) => {
                            const l = Math.max(1, Math.floor(Number(e.currentTarget.value)));
                            if (Number.isFinite(l)) updateSection(i(), { ...s, length_bars: l });
                          }}
                        />
                        b
                      </span>
                      <button
                        class="ml-auto text-(--color-text-muted) hover:text-red-300"
                        title="delete section"
                        onClick={(e) => {
                          e.stopPropagation();
                          removeSection(i());
                        }}
                      >
                        ×
                      </button>
                    </div>
                  </div>
                )}
              </For>
            </Show>
          </div>

          {/* Per-track override grid for the selected section */}
          <div class="flex-1 min-w-0 overflow-auto">
            <Show
              when={sel()}
              fallback={<div class="p-4 text-[11px] text-(--color-text-muted)">Select a section to edit its per-track overrides.</div>}
            >
              <table class="w-full text-xs border-collapse">
                <thead class="sticky top-0 bg-(--color-surface)">
                  <tr class="text-(--color-text-muted) text-[10px] uppercase tracking-wide">
                    <th class="text-left px-3 py-2 font-medium">Track</th>
                    <For each={FIELDS}>{(f) => <th class="px-2 py-2 font-medium text-center">{f.label}</th>}</For>
                  </tr>
                </thead>
                <tbody>
                  <For each={tracks()}>
                    {(t) => (
                      <tr class="border-t border-(--color-border)">
                        <td class="px-3 py-1.5 text-(--color-text) truncate max-w-[160px]" title={t.name}>{t.name}</td>
                        <For each={FIELDS}>
                          {(f) => {
                            const ov = () => overrideOf(t, f.key);
                            const eff = () => ov() ?? f.def(t, props.session);
                            return (
                              <td class="px-2 py-1.5 text-center">
                                <div class="flex items-center justify-center gap-1">
                                  <input
                                    type="number"
                                    min={f.min}
                                    max={f.max}
                                    step={f.step}
                                    value={eff()}
                                    classList={{
                                      "text-(--color-text)": ov() != null,
                                      "text-(--color-text-muted) opacity-60": ov() == null,
                                    }}
                                    class="w-16 bg-(--color-panel) border rounded px-1 text-right tabular"
                                    style={{ "border-color": ov() != null ? "var(--color-accent)" : "var(--color-border)" }}
                                    title={ov() != null ? `override: ${f.fmt(eff())} (click ↺ to inherit ${f.fmt(f.def(t, props.session))})` : `inheriting track default ${f.fmt(f.def(t, props.session))}`}
                                    onChange={(e) => {
                                      const v = Number(e.currentTarget.value);
                                      if (!Number.isFinite(v)) return;
                                      const clamped = Math.max(f.min, Math.min(f.max, f.key === "transpose" ? Math.round(v) : v));
                                      setOverride(t, f.key, clamped);
                                    }}
                                  />
                                  <button
                                    class="w-3.5 text-[10px] leading-none"
                                    classList={{
                                      "text-(--color-text-muted) hover:text-(--color-text)": ov() != null,
                                      "invisible": ov() == null,
                                    }}
                                    title="clear override (inherit track default)"
                                    onClick={() => setOverride(t, f.key, undefined)}
                                  >
                                    ↺
                                  </button>
                                </div>
                              </td>
                            );
                          }}
                        </For>
                      </tr>
                    )}
                  </For>
                </tbody>
              </table>
            </Show>
          </div>
        </div>
      </div>
    </div>
  );
}
