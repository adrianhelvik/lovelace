import { For, Index, Show, createEffect, createSignal, onCleanup, onMount, type JSX } from "solid-js";
import type { EffectSpec } from "../types";
import { effectCatalog, createDefaultEffect, effectDef, loadFxFavorites, loadFxRecent, pushFxRecent, toggleFxFavorite, type EffectDef } from "../effects";

interface Props {
  trackName: string;
  trackColor: string;
  effects: EffectSpec[];
  /** Param tweak — coalesces in undo history. */
  onChangeParams: (effects: EffectSpec[]) => void;
  /** Add / remove / reorder — its own undo step. */
  onChangeChain: (effects: EffectSpec[]) => void;
  /** Automate effect `effectIdx`'s param `paramIdx` — seeds a curve, opens the
   *  automation overlay on the track lane, and closes this rack. */
  onAutomateParam: (effectIdx: number, paramIdx: number) => void;
  /** True when the whole chain is bypassed (per-track `fx_bypass` or
   *  session `master_fx_bypass`). When set, the rack renders a banner so
   *  it's obvious the chain you opened isn't shaping audio right now.
   *  Optional — older call sites without bypass plumbing render without
   *  the banner. */
  chainBypass?: boolean;
  /** Toggle the bypass flag from inside the rack. Optional — when absent,
   *  the banner is read-only. */
  onSetChainBypass?: (bypass: boolean) => void;
  /** Tier 1.3 — when this track is linked to a shared effect chain, the number
   *  of tracks sharing it (blast radius). `undefined` / ≤1 ⇒ not shown as
   *  shared. */
  sharedChainCount?: number;
  /** Link this track (+ selection) to a new shared chain. */
  onLinkChain?: () => void;
  /** Detach from the shared chain (keep the effects locally). */
  onUnlinkChain?: () => void;
  /** Heading for the rack's ownership scope, e.g. "Lane effects". */
  scopeLabel?: string;
  onClose: () => void;
}

/** Whether param `j` of `fx` carries an automation curve (≥2 breakpoints). */
function isParamAutomated(fx: EffectSpec, j: number): boolean {
  return (fx.param_automation?.[j]?.length ?? 0) >= 2;
}

export default function EffectRack(props: Props): JSX.Element {
  let panel!: HTMLDivElement;
  let priorFocus: HTMLElement | null = null;
  /** `null` = the picker is closed. A number = the picker is open in
   *  *replace* mode for that slot (the chosen effect kind replaces the one
   *  at this index instead of appending). `"append"` = classic append mode. */
  const [picking, setPicking] = createSignal<null | "append" | number>(null);
  /** Search query for the picker's effect list — narrows the catalog by
   *  matching the effect's kind / label / description (case-insensitive,
   *  substring). Reset whenever the picker opens or closes so a fresh
   *  open always starts from the full catalog. */
  const [pickerQuery, setPickerQuery] = createSignal("");
  /** Highlighted row in the picker — bumped by ↑/↓ on the search input,
   *  reset to 0 whenever the query changes (the new first match becomes
   *  the highlight). Enter commits the highlighted row, not blindly the
   *  first match. Clamped to the current `filteredCatalog().length`. */
  const [pickerHighlight, setPickerHighlight] = createSignal(0);
  /** Starred favorite effect kinds, persisted to localStorage. When no
   *  filter is active these float to the top of the picker so the user's
   *  3-4 most-reached-for effects are one-click away. */
  const [fxFavorites, setFxFavorites] = createSignal<ReadonlySet<string>>(loadFxFavorites());
  /** Most-recently-added effect kinds (capped at 8). Pushed on every
   *  `addEffect`; floats just below favorites in the no-filter picker so
   *  the previous effect is one click away. */
  const [fxRecent, setFxRecent] = createSignal<ReadonlyArray<string>>(loadFxRecent());
  /** Catalog matches for the current `pickerQuery()`. Empty query →
   *  favorites first, then recently-added (de-duped vs favorites), then
   *  the rest of the catalog in curated order. Filtered queries keep the
   *  catalog order strict so the user can read positionally. */
  const filteredCatalog = () => {
    const catalog = effectCatalog();
    const q = pickerQuery().trim().toLowerCase();
    if (q === "") {
      const favs = fxFavorites();
      const recentKinds = fxRecent().filter((k) => !favs.has(k));
      const recentDefs = recentKinds
        .map((k) => catalog.find((d) => d.kind === k))
        .filter((d): d is EffectDef => d != null);
      const recentSet = new Set(recentKinds);
      return [
        ...catalog.filter((def) => favs.has(def.kind)),
        ...recentDefs,
        ...catalog.filter((def) => !favs.has(def.kind) && !recentSet.has(def.kind)),
      ];
    }
    return catalog.filter(
      (def) =>
        def.kind.toLowerCase().includes(q) ||
        def.label.toLowerCase().includes(q) ||
        (def.description?.toLowerCase().includes(q) ?? false),
    );
  };
  /** The picker's rows: the flat `filteredCatalog()` interleaved with section
   *  headers (Favorites / Recent / the catalog's categories) when no filter
   *  is active. `flatIdx` indexes back into the flat list so the keyboard
   *  highlight is untouched by the headers. Filtered queries stay flat. */
  type PickerRow = { header: string } | { def: EffectDef; flatIdx: number };
  const pickerRows = (): PickerRow[] => {
    const list = filteredCatalog();
    if (pickerQuery().trim() !== "") {
      return list.map((def, i) => ({ def, flatIdx: i }));
    }
    const favs = fxFavorites();
    const recent = new Set(fxRecent().filter((k) => !favs.has(k)));
    const rows: PickerRow[] = [];
    let lastHeader: string | null = null;
    list.forEach((def, i) => {
      const header = favs.has(def.kind)
        ? "★ Favorites"
        : recent.has(def.kind)
          ? "Recent"
          : (def.category ?? (def.isPlugin ? "Plugins" : "Other"));
      if (header !== lastHeader) {
        rows.push({ header });
        lastHeader = header;
      }
      rows.push({ def, flatIdx: i });
    });
    return rows;
  };

  function onKeyDown(e: KeyboardEvent) {
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopImmediatePropagation();
      if (picking() != null) setPicking(null);
      else props.onClose();
    }
  }
  onMount(() => {
    priorFocus = document.activeElement as HTMLElement | null;
    panel.focus({ preventScroll: true });
    const owner = panel.ownerDocument.defaultView ?? window;
    const outside = (event: PointerEvent) => {
      if (event.composedPath().includes(panel)) return;
      event.preventDefault(); event.stopImmediatePropagation();
      const swallow = (click: MouseEvent) => { click.preventDefault(); click.stopImmediatePropagation(); clear(); };
      const clear = () => { owner.removeEventListener("click", swallow, true); owner.clearTimeout(timer); };
      const timer = owner.setTimeout(clear, 400);
      owner.addEventListener("click", swallow, true);
      props.onClose();
    };
    owner.addEventListener("pointerdown", outside, true);
    owner.addEventListener("keydown", onKeyDown, true);
    onCleanup(() => {
      owner.removeEventListener("pointerdown", outside, true);
      owner.removeEventListener("keydown", onKeyDown, true);
      if (panel.contains(panel.ownerDocument.activeElement) && priorFocus?.isConnected) priorFocus.focus({ preventScroll: true });
    });
  });

  // Reset the search query whenever the picker opens or closes — a fresh
  // open always starts from the full catalog rather than the previous
  // session's leftover query.
  createEffect(() => {
    picking();
    setPickerQuery("");
    setPickerHighlight(0);
  });
  // Reset the highlight when the query changes so the new first match
  // becomes the next Enter target.
  createEffect(() => {
    pickerQuery();
    setPickerHighlight(0);
  });

  function addEffect(kind: string) {
    const mode = picking();
    if (typeof mode === "number") {
      // Replace mode: swap the effect at this slot, keep the enabled flag and
      // automation curves only if the new kind has the same number of params
      // (params count tied to the effect; cross-kind automation would be
      // semantically wrong).
      const old = props.effects[mode];
      const fresh = createDefaultEffect(kind);
      const replacement: EffectSpec =
        old && fresh.params.length === old.params.length
          ? { ...fresh, enabled: old.enabled, param_automation: old.param_automation }
          : fresh;
      const next = props.effects.map((fx, i) => (i === mode ? replacement : fx));
      props.onChangeChain(next);
    } else {
      props.onChangeChain([...props.effects, createDefaultEffect(kind)]);
    }
    // Record this kind in the most-recently-added list so the next picker
    // open floats it near the top (below favorites). Sprint 368.
    setFxRecent((cur) => pushFxRecent(cur, kind));
    setPicking(null);
  }

  function removeEffect(idx: number) {
    props.onChangeChain(props.effects.filter((_, i) => i !== idx));
  }

  /** Reset every param on the effect at `idx` back to the factory defaults
   *  from the catalog (a fresh `createDefaultEffect(kind)`). The effect's
   *  `enabled` flag and `param_automation` curves are preserved — only the
   *  static slider values change. Matches the per-param double-click reset
   *  but in one shot for the whole effect. Routed through `onChangeChain`
   *  so it's its own undo step (the chain didn't change shape but the
   *  param vector did, and treating it like a chain change keeps the undo
   *  granularity readable). */
  function resetEffect(idx: number) {
    const old = props.effects[idx];
    if (!old) return;
    const fresh = createDefaultEffect(old.kind);
    if (fresh.params.length !== old.params.length) return;
    const next = props.effects.map((fx, i) =>
      i === idx ? { ...fx, params: fresh.params } : fx,
    );
    props.onChangeChain(next);
  }

  const isEnabled = (fx: EffectSpec) => fx.enabled !== false;

  function toggleEnabled(idx: number) {
    const next = props.effects.map((fx, i) =>
      i === idx ? { ...fx, enabled: !isEnabled(fx) } : fx,
    );
    props.onChangeChain(next);
  }

  function moveEffect(idx: number, delta: number) {
    const next = [...props.effects];
    const j = idx + delta;
    if (j < 0 || j >= next.length) return;
    [next[idx], next[j]] = [next[j], next[idx]];
    props.onChangeChain(next);
  }

  function setAllEnabled(enabled: boolean) {
    if (props.effects.length === 0) return;
    const next = props.effects.map((fx) => ({ ...fx, enabled }));
    props.onChangeChain(next);
  }

  const anyEnabled = () => props.effects.some((fx) => fx.enabled !== false);
  const allEnabled = () => props.effects.every((fx) => fx.enabled !== false);

  function setParam(effectIdx: number, paramIdx: number, value: number) {
    const next = props.effects.map((fx, i) =>
      i === effectIdx
        ? { ...fx, params: fx.params.map((p, j) => (j === paramIdx ? value : p)) }
        : fx,
    );
    props.onChangeParams(next);
  }

  return (
    <div
      class="absolute inset-0 z-40 flex items-center justify-center bg-black/50 backdrop-blur-sm p-4"
      role="dialog"
      aria-modal="true"
      aria-labelledby="effect-rack-title"
    >
      <div
        ref={panel}
        tabIndex={-1}
        class="relative w-full max-w-[640px] max-h-[90vh] flex flex-col bg-(--color-surface) rounded-lg border border-(--color-border-strong) shadow-2xl overflow-hidden"
        classList={{ "min-h-[24rem]": picking() != null }}
        onClick={(e) => e.stopPropagation()}
        onPointerDown={(e) => e.stopPropagation()}
        onKeyDown={(e) => e.stopPropagation()}
      >
        <header class="flex items-center gap-3 px-5 py-3 border-b border-(--color-border) shrink-0">
          <span
            class="inline-block w-2 h-2 rounded-full"
            style={{ "background-color": props.trackColor }}
          />
          <h2 id="effect-rack-title" class="text-sm font-semibold">
            {props.scopeLabel ?? "Effect Rack"}
            <span class="text-(--color-text-dim) font-normal"> · {props.trackName}</span>
            <Show when={props.chainBypass}>
              <span
                class="ml-2 text-(--color-text-muted) font-normal text-[10px] uppercase tracking-wider"
                title="the whole chain is bypassed at emit time — audio currently runs dry through this rack"
              >
                · bypassed
              </span>
            </Show>
          </h2>
          {/* Tier 1.3 — shared effect chain: when linked, editing this rack
              updates every track sharing the chain. The badge makes the blast
              radius visible; the chip links / detaches. */}
          <Show when={(props.sharedChainCount ?? 0) > 1}>
            <span
              class="px-1.5 py-0.5 rounded text-[10px] font-mono bg-(--color-accent)/20 text-(--color-accent-bright) border border-(--color-accent)/40"
              title={`shared effect chain — edits here update all ${props.sharedChainCount} linked tracks`}
            >
              🔗 {props.sharedChainCount} tracks
            </span>
          </Show>
          <Show when={(props.sharedChainCount ?? 0) > 1 && props.onUnlinkChain}>
            <button class="chip-button hover:chip-button-hover text-[11px]" onClick={() => props.onUnlinkChain!()} title="detach this track from the shared chain (keeps its effects locally)">
              Make unique
            </button>
          </Show>
          <Show when={(props.sharedChainCount ?? 0) <= 1 && props.onLinkChain && props.effects.length > 0}>
            <button class="chip-button hover:chip-button-hover text-[11px]" onClick={() => props.onLinkChain!()} title="share this chain — link the selected tracks so editing one updates all">
              Share chain
            </button>
          </Show>
          {/* Inline automation-count badge — sums every param across every
              effect in the chain that carries a ≥2-point curve. Quick read-out
              of "how much automation lives here" without scrolling. */}
          {(() => {
            const total = () => props.effects.reduce((m, fx) =>
              m + Object.values(fx.param_automation ?? {}).filter((pts) => pts.length >= 2).length, 0);
            return (
              <Show when={total() > 0}>
                <span
                  class="px-1.5 py-0.5 rounded text-[10px] font-mono bg-(--color-accent)/20 text-(--color-accent-bright) border border-(--color-accent)/40"
                  title={`${total()} param${total() === 1 ? "" : "s"} automated across this rack`}
                >
                  ⌇ {total()}
                </span>
              </Show>
            );
          })()}
          <Show when={props.effects.length > 0}>
            <Show when={props.onSetChainBypass != null}>
              <button
                class="ml-auto chip-button hover:chip-button-hover text-[11px]"
                classList={{ "bg-(--color-panel-hi)": !!props.chainBypass }}
                onClick={() => props.onSetChainBypass!(!props.chainBypass)}
                title={
                  props.chainBypass
                    ? "re-enable the whole chain (its effects' enabled flags are kept)"
                    : "bypass the whole chain at emit time without disabling individual effects"
                }
              >
                {props.chainBypass ? "Re-enable chain" : "Bypass chain"}
              </button>
            </Show>
            <button
              class="chip-button hover:chip-button-hover text-[11px]"
              classList={{ "ml-auto": props.onSetChainBypass == null }}
              onClick={() => setAllEnabled(!anyEnabled())}
              title={anyEnabled() ? "bypass every effect in this rack" : "re-enable every effect in this rack"}
            >
              {allEnabled() ? "Disable all" : anyEnabled() ? "Disable all" : "Enable all"}
            </button>
          </Show>
          <button
            class="chip-button hover:chip-button-hover"
            classList={{ "ml-auto": props.effects.length === 0 }}
            onClick={props.onClose}
            aria-label="close effect rack (Esc)"
          >
            Close
          </button>
        </header>

        <div class="flex-1 overflow-y-auto p-3 flex flex-col gap-2">
          <Show
            when={props.effects.length > 0}
            fallback={
              <div class="text-center text-(--color-text-muted) py-6 text-sm">
                No effects. The instrument runs dry — add one below.
              </div>
            }
          >
            {/* Index, not For: every param tweak replaces the edited EffectSpec
                object (and the param number), so a value-keyed For would
                destroy and recreate the slider's DOM node mid-drag — the
                pointer loses the input after its first event and the drag
                dies. Index keys rows by position; the nodes stay put and only
                the values update. */}
            <Index each={props.effects}>
              {(fx, idx) => {
                const def = () => effectDef(fx().kind);
                return (
                  <div
                    class="bg-(--color-bg) border rounded p-3 transition-opacity"
                    classList={{
                      "border-(--color-border)": isEnabled(fx()),
                      "border-(--color-border)/50 opacity-60": !isEnabled(fx()),
                    }}
                  >
                    <div class="flex items-center gap-2 mb-2">
                      <button
                        class="text-[9px] font-semibold leading-none rounded px-1 h-4 border transition-colors shrink-0"
                        classList={{
                          "bg-(--color-accent) text-[#18130a] border-(--color-accent-bright)":
                            isEnabled(fx()),
                          "bg-(--color-panel) text-(--color-text-muted) border-(--color-border) hover:text-(--color-text)":
                            !isEnabled(fx()),
                        }}
                        onClick={() => toggleEnabled(idx)}
                        title={isEnabled(fx()) ? "bypass this effect" : "enable this effect"}
                      >
                        {isEnabled(fx()) ? "ON" : "BYP"}
                      </button>
                      <span class="text-[10px] text-(--color-text-muted) font-mono w-4 text-right">
                        {idx + 1}
                      </span>
                      <span
                        class="text-sm font-semibold"
                        classList={{ "line-through": !isEnabled(fx()) }}
                      >
                        {def()?.label ?? fx().kind}
                      </span>
                      <code class="text-[10px] text-(--color-text-muted) font-mono">{fx().kind}</code>
                      <span class="ml-auto flex items-center gap-0.5">
                        <button
                          class="chip-button text-[10px] px-1.5 disabled:opacity-30"
                          disabled={idx === 0}
                          onClick={() => moveEffect(idx, -1)}
                          title="move up"
                        >
                          ↑
                        </button>
                        <button
                          class="chip-button text-[10px] px-1.5 disabled:opacity-30"
                          disabled={idx === props.effects.length - 1}
                          onClick={() => moveEffect(idx, 1)}
                          title="move down"
                        >
                          ↓
                        </button>
                        <button
                          class="chip-button text-[10px] px-1.5"
                          onClick={() => setPicking(idx)}
                          title="replace this effect with a different kind"
                        >
                          ⇄
                        </button>
                        <button
                          class="chip-button text-[10px] px-1.5"
                          onClick={() => resetEffect(idx)}
                          title="reset all params to factory defaults (keeps automation curves)"
                        >
                          ↺
                        </button>
                        <button
                          class="chip-button text-[10px] px-1.5 hover:bg-red-900/50 hover:text-red-200"
                          onClick={() => removeEffect(idx)}
                          title="remove effect"
                        >
                          ✕
                        </button>
                      </span>
                    </div>
                    <Show when={def()?.description}>
                      <div class="text-[11px] text-(--color-text-dim) mb-2 ml-12">{def()!.description}</div>
                    </Show>
                    <div class="flex flex-col gap-1.5 ml-12">
                      <Index each={fx().params}>
                        {(value, pIdx) => {
                          const pdef = () => def()?.params[pIdx];
                          const automated = () => isParamAutomated(fx(), pIdx);
                          return (
                            <div class="flex items-center gap-2 text-[10px] font-mono text-(--color-text-muted) tabular">
                              <span class="w-20 shrink-0 truncate">{pdef()?.name ?? `arg ${pIdx + 1}`}</span>
                              <input
                                type="range"
                                min={pdef()?.min ?? 0}
                                max={pdef()?.max ?? 1}
                                step={pdef()?.step ?? 0.01}
                                value={value()}
                                onInput={(e) => setParam(idx, pIdx, Number(e.currentTarget.value))}
                                onDblClick={() => {
                                  const p = pdef();
                                  if (p) setParam(idx, pIdx, p.default);
                                }}
                                class="flex-1 h-1 accent-(--color-accent)"
                                classList={{ "opacity-40": automated() }}
                                title={automated() ? "an automation curve overrides this param" : undefined}
                              />
                              <span class="w-14 text-right shrink-0" classList={{ "text-(--color-accent-bright)": automated() }}>
                                {automated()
                                  ? "auto"
                                  : `${(pdef()?.step ?? 0.01) >= 1 ? value().toFixed(0) : value().toFixed(2)}${pdef()?.unit ? ` ${pdef()!.unit}` : ""}`}
                              </span>
                              <button
                                class="shrink-0 w-4 h-3.5 leading-none rounded text-[9px] transition-colors"
                                classList={{
                                  "bg-(--color-accent) text-[#18130a]": automated(),
                                  "bg-(--color-panel) text-(--color-text-muted) hover:bg-(--color-panel-hi) hover:text-(--color-text)": !automated(),
                                }}
                                onClick={() => props.onAutomateParam(idx, pIdx)}
                                title={automated() ? "show this param's automation lane" : "automate this param"}
                              >
                                ⌇
                              </button>
                            </div>
                          );
                        }}
                      </Index>
                    </div>
                  </div>
                );
              }}
            </Index>
          </Show>
        </div>

        <footer class="px-3 py-3 border-t border-(--color-border) shrink-0">
          <button
            class="chip-button hover:chip-button-hover w-full"
            onClick={() => setPicking((p) => (p == null ? "append" : null))}
          >
            {picking() != null ? "Cancel" : "+ Add effect"}
          </button>
        </footer>

        {/* Effect picker — an overlay panel bounded by the modal (so it never
            gets clipped by the modal's rounded/overflow-hidden frame). */}
        <Show when={picking() != null}>
          <div class="absolute inset-x-3 top-14 bottom-[3.75rem] z-20 flex flex-col bg-(--color-surface) border border-(--color-border-strong) rounded shadow-2xl overflow-hidden">
            <div class="px-3 py-2 border-b border-(--color-border) text-[11px] uppercase tracking-wider text-(--color-text-muted) shrink-0 flex items-center gap-2">
              <span>
                {typeof picking() === "number"
                  ? `Replace slot ${(picking() as number) + 1} with…`
                  : "Add an effect"}
              </span>
              {/* Match-count chip — only shown when the user is actively
                  filtering. Gives a quick read on "did my query narrow
                  enough to find what I want" before reading the list. */}
              <Show when={pickerQuery().trim() !== ""}>
                <span
                  class="text-(--color-text-dim) normal-case tracking-normal text-[10px]"
                  title={`${filteredCatalog().length} match${filteredCatalog().length === 1 ? "" : "es"} of ${effectCatalog().length}`}
                >
                  {filteredCatalog().length}/{effectCatalog().length}
                </span>
              </Show>
              <input
                type="text"
                value={pickerQuery()}
                placeholder="Filter…"
                autofocus
                onInput={(e) => setPickerQuery(e.currentTarget.value)}
                onKeyDown={(e) => {
                  const list = filteredCatalog();
                  if (e.key === "Enter") {
                    // Enter commits the highlighted row (defaults to the
                    // first match when no arrows pressed yet).
                    const target = list[pickerHighlight()] ?? list[0];
                    if (target) {
                      e.preventDefault();
                      addEffect(target.kind);
                    }
                  } else if (e.key === "ArrowDown") {
                    e.preventDefault();
                    if (list.length > 0) setPickerHighlight((i) => Math.min(list.length - 1, i + 1));
                  } else if (e.key === "ArrowUp") {
                    e.preventDefault();
                    if (list.length > 0) setPickerHighlight((i) => Math.max(0, i - 1));
                  }
                }}
                class="ml-auto bg-(--color-bg) border border-(--color-border) rounded px-2 py-0.5 text-[11px] normal-case tracking-normal w-32 focus:outline-none focus:border-(--color-accent)"
              />
            </div>
            <div class="flex-1 overflow-y-auto">
              <For
                each={pickerRows()}
                fallback={
                  <div class="px-3 py-6 text-center text-[12px] text-(--color-text-muted)">
                    No effects match "{pickerQuery()}".
                  </div>
                }
              >
                {(row) => {
                  if ("header" in row) {
                    return (
                      <div class="px-3 pt-2 pb-1 text-[9px] uppercase tracking-widest text-(--color-text-muted) bg-(--color-bg)/60 border-b border-(--color-border) sticky top-0">
                        {row.header}
                      </div>
                    );
                  }
                  const { def, flatIdx } = row;
                  let btnEl: HTMLButtonElement | undefined;
                  // Pull the highlighted row into view when arrow keys
                  // push it out of the picker's scroll window. Mouse
                  // hover also nudges the highlight, but `scrollIntoView`
                  // is a no-op when the row is already visible, so this
                  // doesn't tug the view around on hover.
                  createEffect(() => {
                    if (flatIdx === pickerHighlight() && btnEl) {
                      btnEl.scrollIntoView({ block: "nearest" });
                    }
                  });
                  const isFav = () => fxFavorites().has(def.kind);
                  return (
                    <button
                      ref={(el) => (btnEl = el)}
                      class="w-full text-left px-3 py-2 border-b border-(--color-border) last:border-b-0 flex items-center gap-2"
                      classList={{
                        "bg-(--color-accent)/15": flatIdx === pickerHighlight(),
                        "hover:bg-(--color-panel-hi)": flatIdx !== pickerHighlight(),
                      }}
                      onMouseEnter={() => setPickerHighlight(flatIdx)}
                      onClick={() => addEffect(def.kind)}
                    >
                      <span
                        role="button"
                        tabindex={-1}
                        class="shrink-0 text-[14px] leading-none w-4 text-center cursor-pointer"
                        classList={{
                          "text-(--color-accent-bright)": isFav(),
                          "text-(--color-text-muted) hover:text-(--color-accent)": !isFav(),
                        }}
                        title={isFav() ? "unstar — remove from favorites" : "star — pin to the top of the picker"}
                        onClick={(e) => {
                          e.stopPropagation();
                          setFxFavorites((cur) => toggleFxFavorite(cur, def.kind));
                        }}
                      >
                        {isFav() ? "★" : "☆"}
                      </span>
                      <div class="flex-1 min-w-0">
                        <div class="text-sm font-semibold flex items-center gap-1.5">
                          {def.label}
                          <Show when={def.isPlugin}>
                            <span class="px-1 py-px rounded text-[9px] uppercase tracking-wider bg-(--color-accent)/20 text-(--color-accent-bright) border border-(--color-accent)/40">
                              plugin
                            </span>
                          </Show>
                        </div>
                        <div class="text-[11px] text-(--color-text-dim)">{def.description}</div>
                      </div>
                    </button>
                  );
                }}
              </For>
            </div>
          </div>
        </Show>
      </div>
    </div>
  );
}
