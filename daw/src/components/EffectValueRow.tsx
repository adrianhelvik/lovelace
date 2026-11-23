import { Index, Show, createEffect, createSignal, on, type JSX } from "solid-js";
import { menuItem, menuSeparator, openContextMenu } from "../contextMenu";
import { effectParamScale, paramAutomated, type EffectParam } from "../effects";
import { addModulator, canModulate, modRange, modulatorsOn } from "../modulators";
import type { EffectSpec, Modulator } from "../types";
import ModulatorPanel, { type FollowChoices } from "./ModulatorPanel";
import ParameterControl from "./ParameterControl";
import UiIcon from "./UiIcon";

/** What a value row needs to show and edit the modulators of its effect.
 *  An effect inside a sound has none. */
export interface ValueModulation {
  onModulators: (next: Modulator[]) => void;
  followable?: FollowChoices;
  /** The song's tempo, for a rate as a note length. */
  bpm: number;
  /** The value the effect plays at while the song plays, or null. */
  live?: (param: number) => number | null;
}

/** One value of an effect: its slider and number, a curve button, a
 *  modulator button, and the settings of its modulators under it. A right
 *  click on the row opens a menu with the same actions. */
export default function EffectValueRow(props: {
  effect: EffectSpec;
  param: number;
  spec: EffectParam | undefined;
  /** The value's name in the row, such as "cutoff" or "Frequency". */
  label: string;
  /** The value's name in a button's name, such as "Band 1 frequency". */
  subject?: string;
  value: number;
  onParam: (value: number) => void;
  /** Without it there is no curve button. */
  onAutomate?: () => void;
  modulation?: ValueModulation;
}): JSX.Element {
  const [open, setOpen] = createSignal(false);
  // A row that shows another value closes its settings.
  createEffect(on(() => props.param, () => setOpen(false), { defer: true }));
  const subject = () => props.subject ?? props.label;
  const automated = () => paramAutomated(props.effect, props.param);
  const modulatable = () => !!props.modulation && canModulate(props.effect, props.param);
  const modulators = () => modulatorsOn(props.effect, props.param);
  const modulated = () => modulators().length > 0;
  const reset = () => { const fallback = props.spec?.default; if (fallback != null) props.onParam(fallback); };
  const add = () => {
    const next = addModulator(props.effect, props.param);
    if (next === props.effect) return;
    props.modulation!.onModulators(next.modulators ?? []);
    setOpen(true);
  };
  const toggle = () => (modulated() ? setOpen((shown) => !shown) : add());
  const menu = (event: MouseEvent) => {
    // A number field keeps the browser's menu, for copy and paste.
    if (event.target instanceof HTMLInputElement && event.target.type !== "range") return;
    openContextMenu(event, [
      modulatable() && menuItem("Add modulator", add),
      modulated() && menuItem(open() ? "Hide modulators" : "Show modulators", () => setOpen((shown) => !shown)),
      menuSeparator,
      props.onAutomate && menuItem(automated() ? "Show curve" : "Draw a curve", () => props.onAutomate!()),
      props.spec?.default != null && menuItem("Reset to default", reset, { disabled: automated() }),
    ]);
  };
  return (
    <div class="flex flex-col gap-1" data-value-row={props.label} onContextMenu={menu}>
      <div class="flex items-center gap-1.5">
        <div class="min-w-0 flex-1" classList={{ "opacity-40": automated() }} title={automated() ? "A curve sets this value" : undefined}>
          <ParameterControl label={props.label} value={props.value} min={props.spec?.min ?? 0} max={props.spec?.max ?? 1} step={props.spec?.step ?? 0.01}
            unit={props.spec?.unit} scale={effectParamScale(props.spec)} choices={props.spec?.choices}
            range={modulatable() ? modRange(props.effect, props.param) : null}
            live={modulated() ? props.modulation?.live?.(props.param) : null}
            onInput={(next) => props.onParam(next)} onReset={reset} />
        </div>
        {/* A value that cannot take a modulator keeps the button's room, so
            the curve buttons of all values line up. */}
        <Show when={modulatable()} fallback={<Show when={props.modulation}><span class="h-6 w-6 shrink-0" aria-hidden="true" /></Show>}>
          <button class="grid h-6 w-6 shrink-0 place-items-center rounded transition-colors"
            classList={{
              "bg-(--color-accent) text-(--color-on-accent)": modulated(),
              "text-(--color-text-muted) hover:bg-(--color-panel-hi) hover:text-(--color-text)": !modulated(),
            }}
            aria-label={modulated() ? `${open() ? "Hide" : "Show"} modulators of ${subject()}` : `Add modulator to ${subject()}`}
            aria-expanded={modulated() ? open() : undefined}
            title={modulated() ? "A modulator moves this value. Click to show its settings." : "Move this value with an LFO, random values, steps or the level of another track"}
            onClick={toggle}>
            <UiIcon name="modulator" size={12} />
          </button>
        </Show>
        <Show when={props.onAutomate}>
          <button class="grid h-6 w-6 shrink-0 place-items-center rounded transition-colors"
            classList={{
              "bg-(--color-accent) text-(--color-on-accent)": automated(),
              "text-(--color-text-muted) hover:bg-(--color-panel-hi) hover:text-(--color-text)": !automated(),
            }}
            aria-label={automated() ? `Show ${subject()} curve` : `Automate ${subject()}`}
            title={automated() ? "Show this value's curve on the track" : "Draw a curve for this value on the track"}
            onClick={() => props.onAutomate!()}>
            <UiIcon name="automation" size={12} />
          </button>
        </Show>
      </div>
      <Show when={open() && modulated() && props.modulation}>
        {(modulation) => (
          <div class="flex flex-col gap-1.5 pl-2" data-modulators-of={props.label}>
            {/* Index, not For: each edit makes new entries, and a For would
                then rebuild the slider under the pointer and end the drag. */}
            <Index each={modulators()}>
              {(entry) => <ModulatorPanel effect={props.effect} index={entry().index} bpm={modulation().bpm} followable={modulation().followable}
                onChange={(next) => modulation().onModulators(next.modulators ?? [])} />}
            </Index>
            <button class="chip-button hover:chip-button-hover flex items-center gap-1 self-start text-[11px]" onClick={add}
              title="Move this value with one more source. The swings add up.">
              <UiIcon name="plus" size={11} /> Add modulator
            </button>
          </div>
        )}
      </Show>
    </div>
  );
}
