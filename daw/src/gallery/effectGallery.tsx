import { For, createSignal, onCleanup } from "solid-js";
import { render } from "solid-js/web";
import ContextMenuHost from "../components/ContextMenuHost";
import { EffectControls } from "../components/EffectRow";
import { createDefaultEffect, effectLabel, withEffectParam } from "../effects";
import { BANDS, EQUALIZER_KIND, bandParams } from "../equalizer";
import { modAmountUnit, modRange, type FollowChoices } from "../modulators";
import type { EffectSpec } from "../types";
import "../styles.css";

/** An EQ with the values `changes` sets, by band name. */
function eq(changes: [band: string, value: "freq" | "level" | "shape" | "on", to: number][]): EffectSpec {
  const effect = createDefaultEffect(EQUALIZER_KIND);
  for (const [name, value, to] of changes) effect.params[bandParams(BANDS.findIndex((b) => b.name === name))[value]] = to;
  return effect;
}

/** Settings to show, a few per kind. The free delay times are note lengths
 *  at 124 BPM, as in the demo song. `?kind=delay` shows one kind only, and
 *  `?width=288` sets the width of each sample, as the Track panel's. */
const SAMPLES: EffectSpec[] = ([
  createDefaultEffect(EQUALIZER_KIND),
  eq([["low_cut", "on", 1], ["bell1", "freq", 350], ["bell1", "level", -3], ["bell1", "shape", 0.8]]),
  eq([
    ["low_cut", "on", 1], ["low_cut", "freq", 80], ["low_cut", "shape", 48], ["low_shelf", "level", 4],
    ["bell1", "freq", 300], ["bell1", "level", -6], ["bell1", "shape", 2], ["bell2", "freq", 1200], ["bell2", "level", 5],
    ["bell3", "freq", 5000], ["bell3", "level", -8], ["bell3", "shape", 6], ["high_shelf", "level", 3],
    ["high_cut", "on", 1], ["high_cut", "freq", 14000], ["high_cut", "level", 0.5], ["high_cut", "shape", 12],
  ]),
  { ...eq([["bell2", "level", 9], ["bell2", "on", 0], ["high_shelf", "level", -6]]),
    param_automation: { [bandParams(5).level]: [{ beat: 0, value: -6 }, { beat: 4, value: 2 }] } as EffectSpec["param_automation"] },
  { kind: "lpf", params: [2000, 0.4, 12] },
  { kind: "lpf", params: [800, 0.8, 24] },
  { kind: "hpf", params: [150, 0.3, 48] },
  { kind: "bpf", params: [1000, 0.5] },
  { kind: "bpf", params: [2000, 10] },
  { kind: "ladder", params: [1200, 0.5] },
  { kind: "ladder", params: [400, 0.95] },
  { kind: "eq", params: [120, 6, 8000, -4] },
  { kind: "eq_peak", params: [1000, 6, 1] },
  { kind: "eq_peak", params: [250, -9, 4], param_automation: { 1: [{ beat: 0, value: -9 }, { beat: 4, value: 3 }] } as EffectSpec["param_automation"] },
  { kind: "tilt", params: [6, 1200, 1] },
  { kind: "mono_below", params: [120] },
  { kind: "multiband", params: [120, 1000, 6000, -20, -20, -22, -26, 1.5, 0.02, 0.2, 0, 6] },
  { kind: "compress", params: [-20, 4, 0.01, 0.1, 0, 6, 0, 0, 1] },
  { kind: "compress", params: [-30, 10, 0.001, 0.2, 6, 0, 0, 0, 0.5] },
  { kind: "gate", params: [-36, 0.004, 0.08] },
  { kind: "clip", params: [-6, 0.6] },
  { kind: "limit", params: [-1, 0.05] },
  { kind: "delay", params: [0.3629, 0.35, 0.3, 0.75] },
  { kind: "delay", params: [0.1, 0.5, 0.4, 1 / 3] },
  { kind: "delay", params: [0.3629, 0.35, 0.3] },
  { kind: "delay", params: [0.25, 0.7, 0.5] },
  { kind: "reverb", params: [0.6, 0.5, 0.3] },
  { kind: "reverb", params: [1, 0.9, 0.4] },
  { kind: "chorus", params: [0.8, 3, 0.35] },
  { kind: "lpf", params: [900, 0.5, 24], modulators: [
    { source: { kind: "lfo", rate: { beats: 1 }, shape: "triangle", phase: 0, free: false }, targets: [{ param: 0, amount: 1.5 }, { param: 1, amount: -20 }] },
  ] },
  { kind: "ladder", params: [700, 0.6], modulators: [
    { source: { kind: "steps", rate: { beats: 0.25 }, values: [1, 0.25, -0.5, 0, 0.75, -1, 0.5, -0.25] }, targets: [{ param: 0, amount: 2 }] },
  ] },
  { kind: "hpf", params: [120, 0.2, 12], modulators: [
    { source: { kind: "follow", track: 1, attack_ms: 10, release_ms: 150 }, targets: [{ param: 0, amount: 2 }] },
  ] },
  { kind: "tremolo", params: [4, 0.5, 1], modulators: [
    { source: { kind: "random", rate: { hz: 3 }, smooth_ms: 40, seed: 1 }, targets: [{ param: 1, amount: 30 }] },
  ] },
] satisfies EffectSpec[]).map((effect): EffectSpec => ({ enabled: true, ...effect }))
  .filter((effect) => [effect.kind, null].includes(new URLSearchParams(location.search).get("kind")));

const WIDTH = Number(new URLSearchParams(location.search).get("width")) || 300;

/** The tracks and buses of the demo song, for a modulator that follows one. */
const FOLLOWABLE: FollowChoices = { tracks: [{ id: 1, name: "Kick" }, { id: 2, name: "Bass" }, { id: 3, name: "Pad" }], buses: ["Drums"] };

/** A fake live value that sweeps over the range a modulator moves `param`. */
function sweep(effect: EffectSpec, param: number, phase: number): number | null {
  const range = modRange(effect, param);
  if (!range) return null;
  const s = (Math.sin(phase) + 1) / 2;
  return modAmountUnit(effect.kind, param) === "oct" ? range.low * (range.high / range.low) ** s : range.low + (range.high - range.low) * s;
}

function Gallery() {
  const [time, setTime] = createSignal(0);
  const timer = setInterval(() => setTime((t) => t + 0.05), 50);
  onCleanup(() => clearInterval(timer));
  // A fake reduction that swells and falls, with a peak that holds.
  const fake = (seed: number) => (band = 0) => Math.max(0, 6 * Math.sin(time() * 1.7 + seed + band) + 2 + band);
  const peak = (seed: number) => (band = 0) => 8 + band + seed % 3;
  return (
    <main class="grid gap-4 p-4" style={{ "grid-template-columns": `repeat(auto-fill, ${WIDTH}px)` }}>
      <ContextMenuHost />
      <For each={SAMPLES}>
        {(sample, i) => {
          const [effect, setEffect] = createSignal<EffectSpec>(sample);
          return (
            <section class="rounded-md border border-(--color-border-strong) bg-(--color-surface) p-2" data-sample={sample.kind}>
              <h2 class="mb-1 text-xs font-medium text-(--color-text)">{effectLabel(sample.kind)}</h2>
              <EffectControls effect={effect()} bpm={124} beatsPerBar={4}
                meter={{ reduction: fake(i()), peak: peak(i()) }}
                onParam={(param, value) => setEffect((e) => withEffectParam(e, param, value))}
                onAutomate={() => {}} onReplace={() => {}} onReset={() => setEffect(sample)} onRemove={() => {}}
                onModulators={(modulators) => setEffect((e) => ({ ...e, modulators }))} followable={FOLLOWABLE}
                liveValue={(param) => sweep(effect(), param, time() * 2 + i())} />
            </section>
          );
        }}
      </For>
    </main>
  );
}

render(() => <Gallery />, document.getElementById("root")!);
