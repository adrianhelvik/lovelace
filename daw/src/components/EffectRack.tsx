import { Index, Show, createSignal, onCleanup, onMount, type JSX } from "solid-js";
import type { EffectSpec } from "../types";
import { createDefaultEffect, effectDef, effectParamScale, replacedEffect } from "../effects";
import EffectPicker from "./EffectPicker";
import { closeOnEscape } from "../escapeDismiss";
import ParameterControl from "./ParameterControl";
import UiIcon from "./UiIcon";

interface Props {
  /** The owner shown after the title, such as the track name. Leave it out
   *  when `scopeLabel` already says whose effects these are. */
  trackName?: string;
  trackColor: string;
  effects: EffectSpec[];
  /** Param tweak — coalesces in undo history. */
  onChangeParams: (effects: EffectSpec[]) => void;
  /** Add / remove / reorder — its own undo step. */
  onChangeChain: (effects: EffectSpec[]) => void;
  /** Automate effect `effectIdx`'s param `paramIdx` — seeds a curve, opens the
   *  automation overlay on the track lane, and closes this rack. Without it the
   *  rack shows no Automate buttons, for a chain that has no curve editor. */
  onAutomateParam?: (effectIdx: number, paramIdx: number) => void;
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
  /** Heading for the rack's ownership scope, e.g. "Track effects". */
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
  // The rack is not modal: clicks outside it reach their target and leave it
  // open. Escape closes the picker first, then the rack.
  closeOnEscape(() => props.onClose());
  closeOnEscape(() => setPicking(null), () => picking() != null);
  onMount(() => {
    priorFocus = document.activeElement as HTMLElement | null;
    panel.focus({ preventScroll: true });
    onCleanup(() => {
      if (panel.contains(panel.ownerDocument.activeElement) && priorFocus?.isConnected) priorFocus.focus({ preventScroll: true });
    });
  });

  function addEffect(kind: string) {
    const mode = picking();
    if (typeof mode === "number") {
      props.onChangeChain(props.effects.map((fx, i) => (i === mode ? replacedEffect(fx, kind) : fx)));
    } else {
      props.onChangeChain([...props.effects, createDefaultEffect(kind)]);
    }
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
      class="pointer-events-none absolute inset-0 z-40 flex items-center justify-center p-4"
      role="dialog"
      aria-labelledby="effect-rack-title"
    >
      <div
        ref={panel}
        tabIndex={-1}
        class="pointer-events-auto relative w-full max-w-[640px] max-h-[90vh] flex flex-col bg-(--color-surface) rounded-lg border border-(--color-border-strong) shadow-2xl overflow-hidden"
        classList={{ "min-h-[24rem]": picking() != null }}
        onClick={(e) => e.stopPropagation()}
        onPointerDown={(e) => e.stopPropagation()}
        onKeyDown={(e) => { if (e.code !== "Space") e.stopPropagation(); }}
      >
        <header class="flex items-center gap-3 px-5 py-3 border-b border-(--color-border) shrink-0">
          <span
            class="inline-block w-2 h-2 rounded-full"
            style={{ "background-color": props.trackColor }}
          />
          <h2 id="effect-rack-title" class="text-sm font-semibold">
            {props.scopeLabel ?? "Effect Rack"}
            <Show when={props.trackName}>
              <span class="text-(--color-text-dim) font-normal"> · {props.trackName}</span>
            </Show>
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
                  <UiIcon name="automation" size={11} class="inline align-[-1px]" /> {total()}
                </span>
              </Show>
            );
          })()}
          <Show when={props.effects.length > 0}>
            <Show when={props.onSetChainBypass != null}>
              <button
                class="toggle ml-auto rounded-md border border-(--color-border) px-3 py-1 text-[11px] font-medium"
                aria-pressed={!!props.chainBypass}
                onClick={() => props.onSetChainBypass!(!props.chainBypass)}
                title={
                  props.chainBypass
                    ? "re-enable the whole chain (its effects' enabled flags are kept)"
                    : "bypass the whole chain at emit time without disabling individual effects"
                }
              >
                Bypass chain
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
                No effects. The sound passes through unchanged. Add one below.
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
                        class="toggle text-[10px] font-semibold leading-none rounded px-1 h-4 shrink-0"
                        aria-label={`Turn ${def()?.label ?? fx().kind} on`}
                        aria-pressed={isEnabled(fx())}
                        onClick={() => toggleEnabled(idx)}
                        title={isEnabled(fx()) ? "bypass this effect" : "enable this effect"}
                      >
                        ON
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
                          aria-label={`Move ${def()?.label ?? fx().kind} up`}
                          title="move up"
                        >
                          ↑
                        </button>
                        <button
                          class="chip-button text-[10px] px-1.5 disabled:opacity-30"
                          disabled={idx === props.effects.length - 1}
                          onClick={() => moveEffect(idx, 1)}
                          aria-label={`Move ${def()?.label ?? fx().kind} down`}
                          title="move down"
                        >
                          ↓
                        </button>
                        <button
                          class="chip-button text-[10px] px-1.5"
                          onClick={() => setPicking(idx)}
                          aria-label={`Replace ${def()?.label ?? fx().kind}`}
                          title="Replace with a different effect"
                        >
                          <UiIcon name="swap" size={12} />
                        </button>
                        <button
                          class="chip-button text-[10px] px-1.5"
                          onClick={() => resetEffect(idx)}
                          aria-label={`Reset ${def()?.label ?? fx().kind}`}
                          title="Reset all settings to their defaults. Automation curves stay."
                        >
                          <UiIcon name="reset" size={12} />
                        </button>
                        <button
                          class="chip-button text-[10px] px-1.5 hover:bg-(--color-danger-tint) hover:text-(--color-danger)"
                          onClick={() => removeEffect(idx)}
                          aria-label={`Remove ${def()?.label ?? fx().kind}`}
                          title="Remove effect"
                        >
                          <UiIcon name="trash" size={12} />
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
                            <div class="flex items-center gap-2">
                              <div
                                class="min-w-0 flex-1"
                                classList={{ "opacity-40": automated() }}
                                title={automated() ? "An automation curve sets this value" : undefined}
                              >
                                <ParameterControl
                                  label={pdef()?.name ?? `arg ${pIdx + 1}`}
                                  value={value()}
                                  min={pdef()?.min ?? 0}
                                  max={pdef()?.max ?? 1}
                                  step={pdef()?.step ?? 0.01}
                                  unit={pdef()?.unit}
                                  scale={effectParamScale(pdef())}
                                  choices={pdef()?.choices}
                                  onInput={(next) => setParam(idx, pIdx, next)}
                                  onReset={() => {
                                    const p = pdef();
                                    if (p) setParam(idx, pIdx, p.default);
                                  }}
                                />
                              </div>
                              <Show when={props.onAutomateParam}>
                                <button
                                  class="grid h-6 w-6 shrink-0 place-items-center rounded transition-colors"
                                  classList={{
                                    "bg-(--color-accent) text-(--color-on-accent)": automated(),
                                    "bg-(--color-panel) text-(--color-text-muted) hover:bg-(--color-panel-hi) hover:text-(--color-text)": !automated(),
                                  }}
                                  onClick={() => props.onAutomateParam!(idx, pIdx)}
                                  aria-label={automated() ? `Show ${pdef()?.name ?? `arg ${pIdx + 1}`} curve` : `Automate ${pdef()?.name ?? `arg ${pIdx + 1}`}`}
                                  title={automated() ? "Show this setting's curve on the track" : "Automate this setting"}
                                >
                                  <UiIcon name="automation" size={12} />
                                </button>
                              </Show>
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
          <EffectPicker
            class="absolute inset-x-3 top-14 bottom-[3.75rem] z-20"
            title={typeof picking() === "number" ? `Replace slot ${(picking() as number) + 1} with…` : "Add an effect"}
            onPick={addEffect}
          />
        </Show>
      </div>
    </div>
  );
}
