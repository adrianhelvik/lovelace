import { For, Show, createSignal, type JSX } from "solid-js";
import { closeOnEscape } from "../escapeDismiss";
import type { Macro, MacroMapping, Track } from "../types";
import { effectDef } from "../effects";
import { readSoundExpressionEffects } from "../soundExpressionEffects";
import {
  availableSynthTargets,
  clampMapping,
  describeMapping,
  emptyMacro,
  MAX_MACROS,
  mappingParamRange,
  macroCurveKey,
  synthParamDef,
} from "../macros";
import DecimalInput from "./DecimalInput";

interface Props {
  track: Track;
  trackColor: string;
  /** Replace the whole macro list (add / remove / rename / remap). Its own
   *  undo step. */
  onChangeMacros: (macros: Macro[]) => void;
  /** Turn a macro knob — resolves every mapping into the track's effect params
   *  + instrument, coalescing in undo history like a slider drag. */
  onTurnMacro: (macroIndex: number, position: number) => void;
  /** Draw a curve for the macro at `macroIndex` on the track's lane. */
  onAutomateMacro?: (macroIndex: number) => void;
  /** Whether this panel's track is the armed track — only its bound macros
   *  respond to incoming MIDI CC (sprint 573 target-track convention). */
  armed: boolean;
  /** The macro index currently listening for the next CC, or null. */
  learningIndex: number | null;
  /** Toggle CC-learn listening on the macro at `macroIndex`. */
  onLearnCc: (macroIndex: number) => void;
  /** Clear the CC binding on the macro at `macroIndex`. */
  onUnbindCc: (macroIndex: number) => void;
  onClose: () => void;
}

/** Per-track macro knobs (sprint 571): each knob sweeps a set of underlying
 *  params — effect-rack params or synth sculpt params — from one 0..1 position.
 *  A DAW-layer construct that resolves to concrete values written straight into
 *  the track's effects / instrument, so the underlying sliders move and the
 *  preview re-voices exactly as a manual edit would. */
export default function MacroPanel(props: Props): JSX.Element {
  const macros = () => props.track.macros ?? [];

  // eslint-disable-next-line solid/reactivity -- the Escape press calls this later, outside any tracking scope, and reads props.onClose then
  closeOnEscape(() => props.onClose());

  function addMacro() {
    if (macros().length >= MAX_MACROS) return;
    props.onChangeMacros([...macros(), emptyMacro(macros().length)]);
  }
  function removeMacro(idx: number) {
    props.onChangeMacros(macros().filter((_, i) => i !== idx));
  }
  function renameMacro(idx: number, name: string) {
    props.onChangeMacros(macros().map((m, i) => (i === idx ? { ...m, name } : m)));
  }
  function setMappings(idx: number, mappings: MacroMapping[]) {
    props.onChangeMacros(macros().map((m, i) => (i === idx ? { ...m, mappings } : m)));
  }

  // The candidate targets for a new mapping on this track: every enabled
  // effect param, plus the sculpt params the instrument exposes.
  interface TargetOption {
    label: string;
    mapping: MacroMapping;
  }
  function targetOptions(): TargetOption[] {
    const out: TargetOption[] = [];
    (props.track.effects ?? []).forEach((fx, ei) => {
      const def = effectDef(fx.kind);
      (def?.params ?? []).forEach((p, pi) => {
        out.push({
          label: `${def?.label ?? fx.kind} · ${p.name}`,
          mapping: { kind: "effect", effect: ei, param: pi, min: p.min, max: p.max },
        });
      });
    });
    readSoundExpressionEffects(props.track.instrument).effects.forEach((fx, ei) => {
      const def = effectDef(fx.kind);
      (def?.params ?? []).forEach((p, pi) => {
        out.push({
          label: `Sound · ${def?.label ?? fx.kind} · ${p.name}`,
          mapping: { kind: "sound", effect: ei, param: pi, min: p.min, max: p.max },
        });
      });
    });
    availableSynthTargets(props.track.instrument).forEach((p) => {
      out.push({
        label: `Synth · ${p.label}`,
        mapping: { kind: "synth", synthParam: p.param, min: p.min, max: p.max },
      });
    });
    return out;
  }

  function addMapping(macroIdx: number, opt: TargetOption) {
    const macro = macros()[macroIdx];
    if (!macro) return;
    setMappings(macroIdx, [...macro.mappings, clampMapping(opt.mapping, props.track)]);
  }
  function removeMapping(macroIdx: number, mapIdx: number) {
    const macro = macros()[macroIdx];
    if (!macro) return;
    setMappings(macroIdx, macro.mappings.filter((_, i) => i !== mapIdx));
  }
  function setRange(macroIdx: number, mapIdx: number, which: "min" | "max", value: number) {
    const macro = macros()[macroIdx];
    if (!macro) return;
    const next = macro.mappings.map((m, i) =>
      i === mapIdx ? clampMapping({ ...m, [which]: value }, props.track) : m,
    );
    setMappings(macroIdx, next);
  }

  return (
    <div
      class="absolute inset-0 z-40 flex items-start justify-center bg-(--color-scrim) backdrop-blur-sm px-4 pb-4 pt-[min(8vh,72px)]"
      onClick={() => props.onClose()}
      role="dialog"
      aria-modal="true"
      aria-labelledby="macro-panel-title"
    >
      <div
        class="relative w-full max-w-[560px] max-h-[calc(100vh-min(8vh,72px)-1rem)] flex flex-col bg-(--color-surface) rounded-lg border border-(--color-border-strong) shadow-2xl overflow-hidden"
        onClick={(e) => e.stopPropagation()}
      >
        <header class="flex items-center gap-3 px-5 py-3 border-b border-(--color-border) shrink-0">
          <span class="inline-block w-2 h-2 rounded-full" style={{ "background-color": props.trackColor }} />
          <h2 id="macro-panel-title" class="text-sm font-semibold">
            Macro Knobs
            <span class="text-(--color-text-dim) font-normal"> · {props.track.name}</span>
          </h2>
          <button
            class="ml-auto chip-button hover:chip-button-hover text-[11px] disabled:opacity-30"
            disabled={macros().length >= MAX_MACROS}
            onClick={addMacro}
            title={macros().length >= MAX_MACROS ? `at most ${MAX_MACROS} macros per track` : "add a macro knob"}
          >
            + Macro
          </button>
          <button class="chip-button hover:chip-button-hover" onClick={() => props.onClose()} aria-label="close (Esc)">
            Close
          </button>
        </header>

        <div class="flex-1 overflow-y-auto p-3 flex flex-col gap-3">
          <Show
            when={macros().length > 0}
            fallback={
              <div class="text-center text-(--color-text-muted) py-6 text-sm">
                No macros yet. Add one, then map it to effect or synth params —
                one knob sweeps them all.
              </div>
            }
          >
            <For each={macros()}>
              {(macro, mi) => {
                const [adding, setAdding] = createSignal(false);
                return (
                  <div class="bg-(--color-bg) border border-(--color-border) rounded p-3">
                    <div class="flex items-center gap-2 mb-3">
                      {/* Knob rendered as a vertical slider — consistent with
                          the mixer faders / effect-rack param sliders. */}
                      <input
                        type="range"
                        min={0}
                        max={1}
                        step={0.001}
                        value={macro.value}
                        onInput={(e) => props.onTurnMacro(mi(), Number(e.currentTarget.value))}
                        onDblClick={() => props.onTurnMacro(mi(), 0)}
                        class="flex-1 h-1.5 accent-(--color-accent)"
                        title="turn this macro — sweeps every mapped param"
                      />
                      <span class="w-10 text-right shrink-0 text-[10px] font-mono text-(--color-text-muted) tabular">
                        {Math.round(macro.value * 100)}%
                      </span>
                      <input
                        type="text"
                        value={macro.name}
                        onChange={(e) => renameMacro(mi(), e.currentTarget.value)}
                        class="w-28 bg-(--color-panel) border border-(--color-border) rounded px-1.5 py-0.5 text-[11px] focus:outline-none focus:border-(--color-accent)"
                        title="macro name"
                      />
                      {/* MIDI CC learn (sprint 579): bind a hardware knob to
                          this macro. Listening pulses copper; a bound macro
                          shows "CC N" with an unbind (×). Only the armed track's
                          bound macros respond to incoming CC. */}
                      <Show
                        when={macro.cc === undefined}
                        fallback={
                          <span
                            class="flex items-center gap-0.5 text-[10px] font-mono rounded border border-(--color-accent) text-(--color-accent) px-1 py-0.5 shrink-0"
                            title={
                              props.armed
                                ? `hardware CC ${macro.cc} turns this macro`
                                : `bound to CC ${macro.cc} — arm this track for it to respond`
                            }
                          >
                            CC {macro.cc}
                            <button
                              class="hover:text-(--color-danger)"
                              onClick={() => props.onUnbindCc(mi())}
                              title="unbind this CC"
                            >
                              ✕
                            </button>
                          </span>
                        }
                      >
                        <button
                          class="toggle shrink-0 rounded-md border border-(--color-border) px-1.5 py-1 text-[10px] font-medium"
                          classList={{ "animate-pulse": props.learningIndex === mi() }}
                          aria-pressed={props.learningIndex === mi()}
                          onClick={() => props.onLearnCc(mi())}
                          title={
                            props.learningIndex === mi()
                              ? "listening — turn a hardware knob… (click to cancel)"
                              : "learn: bind the next hardware CC to this macro"
                          }
                        >
                          {props.learningIndex === mi() ? "Listening…" : "Learn"}
                        </button>
                      </Show>
                      <Show when={props.onAutomateMacro}>
                        <button
                          class="chip-button shrink-0 px-1.5 text-[10px]"
                          classList={{ "text-(--color-accent-bright)": (props.track.automation?.[macroCurveKey(mi())]?.length ?? 0) > 0 }}
                          aria-label={`Automate ${macro.name}`}
                          title="Draw a curve for this macro on the track's lane"
                          onClick={() => props.onAutomateMacro!(mi())}
                        >
                          Automate
                        </button>
                      </Show>
                      <button
                        class="chip-button text-[10px] px-1.5 hover:bg-(--color-danger-tint) hover:text-(--color-danger) shrink-0"
                        onClick={() => removeMacro(mi())}
                        title="remove this macro"
                      >
                        ✕
                      </button>
                    </div>

                    <div class="flex flex-col gap-1.5">
                      <For
                        each={macro.mappings}
                        fallback={
                          <div class="text-[11px] text-(--color-text-dim) italic">
                            No targets — add one below.
                          </div>
                        }
                      >
                        {(mapping, mj) => {
                          const range = () => mappingParamRange(mapping, props.track);
                          const unit = () => {
                            if (mapping.kind === "synth") return mapping.synthParam ? synthParamDef(mapping.synthParam)?.unit : undefined;
                            const fx = (mapping.kind === "sound" ? readSoundExpressionEffects(props.track.instrument).effects : props.track.effects ?? [])[mapping.effect ?? -1];
                            return fx ? effectDef(fx.kind)?.params[mapping.param ?? -1]?.unit : undefined;
                          };
                          const step = () => {
                            const r = range();
                            if (!r) return 0.01;
                            return (r.max - r.min) > 50 ? 1 : 0.01;
                          };
                          return (
                            <div class="flex items-center gap-2 text-[10px] font-mono text-(--color-text-muted)">
                              <span class="flex-1 truncate" title={describeMapping(mapping, props.track)}>
                                {describeMapping(mapping, props.track)}
                              </span>
                              <label class="flex items-center gap-0.5" title="param value at knob 0%">
                                <span class="text-(--color-text-dim)">min</span>
                                <DecimalInput

                                  value={mapping.min}
                                  min={range()?.min}
                                  max={range()?.max}
                                  step={step()}
                                  onChange={(e) => setRange(mi(), mj(), "min", Number(e.currentTarget.value))}
                                  class="w-16 bg-(--color-panel) border border-(--color-border) rounded px-1 py-0.5 text-right focus:outline-none focus:border-(--color-accent)"
                                />
                              </label>
                              <label class="flex items-center gap-0.5" title="param value at knob 100%">
                                <span class="text-(--color-text-dim)">max</span>
                                <DecimalInput

                                  value={mapping.max}
                                  min={range()?.min}
                                  max={range()?.max}
                                  step={step()}
                                  onChange={(e) => setRange(mi(), mj(), "max", Number(e.currentTarget.value))}
                                  class="w-16 bg-(--color-panel) border border-(--color-border) rounded px-1 py-0.5 text-right focus:outline-none focus:border-(--color-accent)"
                                />
                              </label>
                              <Show when={unit()}>
                                <span class="text-(--color-text-dim) w-6">{unit()}</span>
                              </Show>
                              <button
                                class="chip-button text-[10px] px-1 hover:bg-(--color-danger-tint) hover:text-(--color-danger)"
                                onClick={() => removeMapping(mi(), mj())}
                                title="remove this target"
                              >
                                ✕
                              </button>
                            </div>
                          );
                        }}
                      </For>
                    </div>

                    <div class="mt-2">
                      <Show
                        when={adding()}
                        fallback={
                          <button
                            class="chip-button hover:chip-button-hover text-[11px]"
                            onClick={() => setAdding(true)}
                            title="map this macro to another param"
                          >
                            + Add target
                          </button>
                        }
                      >
                        <select
                          class="w-full bg-(--color-bg) border border-(--color-border) rounded px-2 py-1 text-[11px] focus:outline-none focus:border-(--color-accent)"
                          onChange={(e) => {
                            const idx = Number(e.currentTarget.value);
                            const opt = targetOptions()[idx];
                            if (opt) addMapping(mi(), opt);
                            setAdding(false);
                          }}
                        >
                          <option value="" selected disabled>
                            Pick a target param…
                          </option>
                          <For each={targetOptions()}>
                            {(opt, oi) => <option value={oi()}>{opt.label}</option>}
                          </For>
                        </select>
                        <Show when={targetOptions().length === 0}>
                          <div class="text-[10px] text-(--color-text-dim) mt-1">
                            No mappable params — add an effect to the rack, or give
                            the instrument a filter / envelope / wavetable.
                          </div>
                        </Show>
                      </Show>
                    </div>
                  </div>
                );
              }}
            </For>
          </Show>
        </div>

        <footer class="px-5 py-2 border-t border-(--color-border) shrink-0 text-[10px] text-(--color-text-dim)">
          Turning a macro sets the values of its targets. A curve on the macro moves
          them over the song. The project keeps the macros.
        </footer>
      </div>
    </div>
  );
}
