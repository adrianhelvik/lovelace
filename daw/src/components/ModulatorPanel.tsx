import { For, Index, Show, createEffect, createSignal, type JSX } from "solid-js";
import { effectDef } from "../effects";
import {
  AMOUNT_LIMIT, LFO_SHAPES, MAX_STEPS, MOD_UNIT_LABELS, RATE_NOTE_LENGTHS, SOURCE_KINDS, addModulatorTarget, canModulate,
  modAmountUnit, newModSource, noteLengthOfRate, rateInBeats, rateInHz, rateOf, removeModulator, removeModulatorTarget,
  setModulatorAmount, setModulatorSource, type FollowChoices,
} from "../modulators";
import type { EffectSpec, LfoShape, ModRate, ModSource } from "../types";
import { VALUE_GAP, valueColumnsTemplate } from "../valueRowLayout";
import ParameterControl from "./ParameterControl";
import UiIcon from "./UiIcon";
import { omit } from "../omit";

export type { FollowChoices };

const ROW_STYLE = { "grid-template-columns": valueColumnsTemplate(), "column-gap": `${VALUE_GAP}px` };

/** The step of an amount's slider, by unit. */
const AMOUNT_STEP = { oct: 0.01, db: 0.1, "%": 1 } as const;

/** A row with a name and a list to choose from, in the columns of a value row. */
function ChoiceRow(props: { label: string; value: string; onChange: (value: string) => void; children: JSX.Element }): JSX.Element {
  return (
    <div class="grid items-center font-mono text-[10px] text-(--color-text-muted)" style={ROW_STYLE}>
      <span class="truncate" title={props.label}>{props.label}</span>
      <select aria-label={props.label} class="col-span-2 min-w-0 rounded border border-(--color-border) bg-(--color-bg) px-1.5 py-1 text-(--color-text)"
        value={props.value} onChange={(event) => props.onChange(event.currentTarget.value)}>
        {props.children}
      </select>
    </div>
  );
}

/** The settings of modulator `index` of `effect`, shown in the effect's card
 *  under the value it moves: the source, its rate and shape, the amount on
 *  each value it moves, and buttons to move one more value or remove it. */
export default function ModulatorPanel(props: {
  effect: EffectSpec;
  index: number;
  /** The song's tempo, to turn a note length into Hz and back. */
  bpm: number;
  followable?: FollowChoices;
  onChange: (next: EffectSpec) => void;
}): JSX.Element {
  const modulator = () => props.effect.modulators?.[props.index];
  const nameOf = (param: number) => effectDef(props.effect.kind)?.params[param]?.name ?? `value ${param + 1}`;
  const change = (source: ModSource) => props.onChange(setModulatorSource(props.effect, props.index, source));
  const firstFollow = (): { track?: number; bus?: string } | undefined => {
    const track = props.followable?.tracks[0];
    if (track) return { track: track.id };
    const bus = props.followable?.buses[0];
    return bus != null ? { bus } : undefined;
  };
  const switchSource = (kind: ModSource["kind"]) => {
    const current = modulator()!.source;
    if (current.kind === kind) return;
    change(newModSource(kind, { rate: rateOf(current), follow: firstFollow() }));
  };
  const others = () => (props.effect.params.map((_, param) => param)
    .filter((param) => canModulate(props.effect, param) && !modulator()!.targets.some((t) => t.param === param)));

  return (
    <Show when={modulator()}>
      {(m) => {
        const source = () => m().source;
        const sourceLabel = () => SOURCE_KINDS.find((s) => s.kind === source().kind)?.label ?? source().kind;
        return (
          <div class="flex flex-col gap-1.5 rounded-md border border-(--color-accent)/40 bg-(--color-accent)/5 p-2" role="group"
            aria-label={`${sourceLabel()} on ${m().targets.map((t) => nameOf(t.param)).join(" and ")}`} data-modulator={props.index}>
            <div class="flex items-center gap-1.5 text-[11px]">
              <UiIcon name="modulator" size={12} class="shrink-0 text-(--color-accent-bright)" />
              <span class="font-medium text-(--color-text)">{sourceLabel()}</span>
              <span class="min-w-0 flex-1 truncate text-(--color-text-muted)">· moves {m().targets.map((t) => nameOf(t.param)).join(", ")}</span>
            </div>
            <ChoiceRow label="Source" value={source().kind} onChange={(kind) => switchSource(kind as ModSource["kind"])}>
              <For each={SOURCE_KINDS}>
                {(s) => <option value={s.kind} selected={s.kind === source().kind}
                  disabled={s.kind === "follow" && !firstFollow() && source().kind !== "follow"}>{s.label}</option>}
              </For>
            </ChoiceRow>
            <Show when={rateOf(source())}>
              {(rate) => <RateRows rate={rate()} bpm={props.bpm} onChange={(next) => change({ ...source(), rate: next } as ModSource)} />}
            </Show>
            <Show when={source().kind === "lfo" && source() as Extract<ModSource, { kind: "lfo" }>}>
              {(lfo) => <>
                <ChoiceRow label="Shape" value={lfo().shape} onChange={(shape) => change({ ...lfo(), shape: shape as LfoShape })}>
                  <For each={LFO_SHAPES}>{(s) => <option value={s.shape} selected={s.shape === lfo().shape}>{s.label}</option>}</For>
                </ChoiceRow>
                <ParameterControl label="Phase" value={lfo().phase} min={0} max={360} step={1} unit="°"
                  onInput={(phase) => change({ ...lfo(), phase })} onReset={() => change({ ...lfo(), phase: 0 })} />
                <div class="grid items-center font-mono text-[10px] text-(--color-text-muted)" style={ROW_STYLE}>
                  <span class="truncate" title="Free running">Free running</span>
                  <div class="col-span-2 flex items-center gap-1.5">
                    <button class="toggle h-5 w-9 shrink-0 rounded text-[10px] font-semibold leading-none" aria-pressed={lfo().free} aria-label="Free running"
                      title={lfo().free ? "The wave runs from when playback starts." : "The wave follows the song's position."}
                      onClick={() => change({ ...lfo(), free: !lfo().free })}>
                      {lfo().free ? "ON" : "OFF"}
                    </button>
                    <span class="truncate font-sans text-[10px]">{lfo().free ? "Starts with playback" : "Follows the song"}</span>
                  </div>
                </div>
              </>}
            </Show>
            <Show when={source().kind === "random" && source() as Extract<ModSource, { kind: "random" }>}>
              {(random) => <>
                <ParameterControl label="Smoothing" value={random().smooth_ms} min={0} max={2000} step={1} unit="ms"
                  onInput={(smooth_ms) => change({ ...random(), smooth_ms })} onReset={() => change({ ...random(), smooth_ms: 0 })} />
                <ParameterControl label="Seed" value={random().seed} min={0} max={9999} step={1}
                  onInput={(seed) => change({ ...random(), seed })} onReset={() => change({ ...random(), seed: 1 })} />
              </>}
            </Show>
            <Show when={source().kind === "steps" && source() as Extract<ModSource, { kind: "steps" }>}>
              {(steps) => <StepEditor values={steps().values} onChange={(values) => change({ ...steps(), values })} />}
            </Show>
            <Show when={source().kind === "follow" && source() as Extract<ModSource, { kind: "follow" }>}>
              {(follow) => <>
                <ChoiceRow label="Follows" value={follow().track != null ? `track:${follow().track}` : follow().bus != null ? `bus:${follow().bus}` : ""}
                  onChange={(value) => {
                    const [kind, rest] = [value.slice(0, value.indexOf(":")), value.slice(value.indexOf(":") + 1)];
                    const settings = omit(follow(), "track", "bus");
                    change(kind === "track" ? { ...settings, track: Number(rest) } : { ...settings, bus: rest });
                  }}>
                  <Show when={follow().track == null && follow().bus == null}><option value="" selected>Pick a track</option></Show>
                  <Show when={(props.followable?.tracks.length ?? 0) > 0}>
                    <optgroup label="Tracks">
                      <For each={props.followable!.tracks}>{(t) => <option value={`track:${t.id}`} selected={follow().track === t.id}>{t.name}</option>}</For>
                    </optgroup>
                  </Show>
                  <Show when={(props.followable?.buses.length ?? 0) > 0}>
                    <optgroup label="Buses">
                      <For each={props.followable!.buses}>{(b) => <option value={`bus:${b}`} selected={follow().track == null && follow().bus === b}>Bus {b}</option>}</For>
                    </optgroup>
                  </Show>
                </ChoiceRow>
                <ParameterControl label="Attack" value={follow().attack_ms} min={0.1} max={500} step={0.1} unit="ms" scale="log"
                  onInput={(attack_ms) => change({ ...follow(), attack_ms })} onReset={() => change({ ...follow(), attack_ms: 10 })} />
                <ParameterControl label="Release" value={follow().release_ms} min={1} max={5000} step={1} unit="ms" scale="log"
                  onInput={(release_ms) => change({ ...follow(), release_ms })} onReset={() => change({ ...follow(), release_ms: 150 })} />
              </>}
            </Show>
            <Index each={m().targets}>
              {(target) => {
                const unit = () => modAmountUnit(props.effect.kind, target().param) ?? "%";
                const label = () => (m().targets.length > 1 ? `Amount on ${nameOf(target().param)}` : "Amount");
                return (
                  <div class="flex items-center gap-1.5">
                    <div class="min-w-0 flex-1">
                      <ParameterControl label={label()} value={target().amount} min={-AMOUNT_LIMIT[unit()]} max={AMOUNT_LIMIT[unit()]} step={AMOUNT_STEP[unit()]}
                        unit={MOD_UNIT_LABELS[unit()]}
                        onInput={(amount) => props.onChange(setModulatorAmount(props.effect, props.index, target().param, amount))}
                        onReset={() => props.onChange(setModulatorAmount(props.effect, props.index, target().param, 0))} />
                    </div>
                    <Show when={m().targets.length > 1}>
                      <button class="icon-button h-6 w-6 shrink-0" aria-label={`Stop moving ${nameOf(target().param)}`}
                        title={`This modulator stops moving the ${nameOf(target().param)}`}
                        onClick={() => props.onChange(removeModulatorTarget(props.effect, props.index, target().param))}>
                        <UiIcon name="close" size={11} />
                      </button>
                    </Show>
                  </div>
                );
              }}
            </Index>
            <div class="mt-0.5 flex flex-wrap items-center gap-1.5">
              <Show when={others().length > 0}>
                <select aria-label="Also move" class="min-w-0 flex-1 rounded border border-(--color-border) bg-(--color-bg) px-1.5 py-1 font-mono text-[10px] text-(--color-text)"
                  title="Let this modulator move one more value of the effect"
                  onChange={(event) => {
                    const param = Number(event.currentTarget.value);
                    event.currentTarget.value = "";
                    if (Number.isInteger(param)) props.onChange(addModulatorTarget(props.effect, props.index, param));
                  }}>
                  <option value="" selected>Also move…</option>
                  <For each={others()}>{(param) => <option value={String(param)}>{nameOf(param)}</option>}</For>
                </select>
              </Show>
              <button class="chip-button ml-auto flex items-center gap-1 text-[11px] hover:bg-(--color-danger-tint) hover:text-(--color-danger)"
                aria-label="Remove modulator" onClick={() => props.onChange(removeModulator(props.effect, props.index))}>
                <UiIcon name="trash" size={12} /> Remove modulator
              </button>
            </div>
          </div>
        );
      }}
    </Show>
  );
}

/** The rate of a source: a note length that follows the tempo, or Hz. */
function RateRows(props: { rate: ModRate; bpm: number; onChange: (rate: ModRate) => void }): JSX.Element {
  const synced = () => "beats" in props.rate;
  const beats = () => ("beats" in props.rate ? props.rate.beats : rateInBeats(props.rate, props.bpm));
  const lengths = () => (noteLengthOfRate(beats()) ? RATE_NOTE_LENGTHS : [...RATE_NOTE_LENGTHS, { label: `${beats()} beats`, beats: beats() }]);
  const toHz = () => props.onChange({ hz: Math.max(0.01, Number(rateInHz(props.rate, props.bpm).toFixed(2))) });
  const segment = (on: boolean) => ({
    "bg-(--color-panel-hi) text-(--color-text) border-(--color-border-strong)": on,
    "text-(--color-text-muted) border-(--color-border) hover:bg-(--color-panel-hi)": !on,
  });
  return <>
    <div class="grid items-center font-mono text-[10px] text-(--color-text-muted)" style={ROW_STYLE}>
      <span class="truncate">Rate in</span>
      <div class="col-span-2 flex" role="group" aria-label="Rate in">
        <button class="flex-1 rounded-l border px-1.5 py-0.5" classList={segment(synced())} aria-pressed={synced()}
          title="A note length that follows the song's tempo" onClick={() => { if (!synced()) props.onChange({ beats: beats() }); }}>
          Note length
        </button>
        <button class="flex-1 rounded-r border border-l-0 px-1.5 py-0.5" classList={segment(!synced())} aria-pressed={!synced()}
          title="Cycles per second, whatever the tempo" onClick={() => { if (synced()) toHz(); }}>
          Hz
        </button>
      </div>
    </div>
    <Show when={synced()} fallback={
      <ParameterControl label="Rate" value={"hz" in props.rate ? props.rate.hz : 1} min={0.01} max={40} step={0.01} unit="Hz" scale="log"
        onInput={(hz) => props.onChange({ hz })} onReset={() => props.onChange({ hz: 1 })} />
    }>
      <ChoiceRow label="Rate" value={String(beats())} onChange={(value) => props.onChange({ beats: Number(value) })}>
        <For each={lengths()}>{(length) => <option value={String(length.beats)} selected={Math.abs(length.beats - beats()) < 1e-6}>{length.label}</option>}</For>
      </ChoiceRow>
    </Show>
  </>;
}

/** The values of a Steps source: bars to drag, and the same values as text. */
function StepEditor(props: { values: number[]; onChange: (values: number[]) => void }): JSX.Element {
  let box: HTMLDivElement | undefined;
  let pressed = false;
  const fit = (value: number) => Math.round(Math.min(1, Math.max(-1, value)) * 100) / 100;
  const setAt = (index: number, value: number) => {
    if (props.values[index] === fit(value)) return;
    props.onChange(props.values.map((v, i) => (i === index ? fit(value) : v)));
  };
  const fromPointer = (event: PointerEvent) => {
    if (!box) return;
    const rect = box.getBoundingClientRect();
    if (rect.width <= 0 || rect.height <= 0) return;
    const index = Math.min(props.values.length - 1, Math.max(0, Math.floor(((event.clientX - rect.left) / rect.width) * props.values.length)));
    setAt(index, 1 - (2 * (event.clientY - rect.top)) / rect.height);
  };
  const [draft, setDraft] = createSignal("");
  const [typing, setTyping] = createSignal(false);
  createEffect(() => { const text = props.values.join(" "); if (!typing()) setDraft(text); });
  const commit = () => {
    const text = draft();
    setTyping(false);
    const values = text.split(/\s+|;|,\s+/).map((part) => part.trim().replace(",", ".")).filter(Boolean).map(Number);
    if (values.length === 0 || values.length > MAX_STEPS || !values.every(Number.isFinite)) { setDraft(props.values.join(" ")); return; }
    props.onChange(values.map(fit));
  };
  return (
    <div class="flex flex-col gap-1">
      <div ref={box} class="relative flex h-14 cursor-ns-resize touch-none select-none gap-px rounded border border-(--color-border) bg-(--color-meter-track) p-px"
        role="group" aria-label="Steps"
        onPointerDown={(event) => { if (event.button !== 0) return; pressed = true; box?.setPointerCapture?.(event.pointerId); fromPointer(event); }}
        onPointerMove={(event) => { if (pressed) fromPointer(event); }}
        onPointerUp={() => { pressed = false; }} onPointerCancel={() => { pressed = false; }}>
        <div class="pointer-events-none absolute inset-x-0 top-1/2 h-px bg-(--color-border-strong)" />
        <Index each={props.values}>
          {(value, i) => (
            <div class="relative h-full flex-1 rounded-sm outline-none focus-visible:ring-1 focus-visible:ring-(--color-accent-bright)"
              role="slider" tabIndex={0} aria-label={`Step ${i + 1}`} aria-valuemin={-1} aria-valuemax={1} aria-valuenow={value()}
              onKeyDown={(event) => {
                const by = event.shiftKey ? 0.01 : 0.1;
                const next = event.key === "ArrowUp" || event.key === "ArrowRight" ? value() + by
                  : event.key === "ArrowDown" || event.key === "ArrowLeft" ? value() - by
                    : event.key === "Home" ? -1 : event.key === "End" ? 1 : null;
                if (next == null) return;
                event.preventDefault();
                setAt(i, next);
              }}>
              <div class="absolute inset-x-0 rounded-sm bg-(--color-accent-bright)"
                style={{ top: `${((1 - Math.max(0, value())) / 2) * 100}%`, height: `${(Math.abs(value()) / 2) * 100}%`, opacity: 0.85 }} />
            </div>
          )}
        </Index>
      </div>
      <div class="flex items-center gap-1.5 font-mono text-[10px] text-(--color-text-muted)">
        <span class="shrink-0">{props.values.length} {props.values.length === 1 ? "step" : "steps"}</span>
        <input aria-label="Step values" class="min-w-0 flex-1 rounded border border-(--color-border) bg-(--color-bg) px-1.5 py-1 text-(--color-text) outline-none focus:border-(--color-accent)"
          title="One number from -1 to 1 per step, with spaces between" value={draft()} spellcheck={false}
          onFocus={() => setTyping(true)} onInput={(event) => setDraft(event.currentTarget.value)} onBlur={() => { if (typing()) commit(); }}
          onKeyDown={(event) => {
            if (event.key === "Enter") { event.preventDefault(); commit(); }
            else if (event.key === "Escape") { event.preventDefault(); event.stopPropagation(); setTyping(false); setDraft(props.values.join(" ")); event.currentTarget.blur(); }
          }} />
        <button class="icon-button h-6 w-6 shrink-0" aria-label="Remove a step" disabled={props.values.length <= 1}
          onClick={() => props.onChange(props.values.slice(0, -1))}>−</button>
        <button class="icon-button h-6 w-6 shrink-0" aria-label="Add a step" disabled={props.values.length >= MAX_STEPS}
          onClick={() => props.onChange([...props.values, 0])}><UiIcon name="plus" size={11} /></button>
      </div>
    </div>
  );
}
