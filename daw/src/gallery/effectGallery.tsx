import { For, createSignal, onCleanup } from "solid-js";
import { render } from "solid-js/web";
import { EffectControls } from "../components/EffectRow";
import { effectLabel, withEffectParam } from "../effects";
import type { EffectSpec } from "../types";
import "../styles.css";

/** Settings to show, a few per kind. The free delay times are note lengths
 *  at 124 BPM, as in the demo song. `?kind=delay` shows one kind only. */
const SAMPLES: EffectSpec[] = [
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
].map((effect) => ({ enabled: true, ...effect }))
  .filter((effect) => [effect.kind, null].includes(new URLSearchParams(location.search).get("kind")));

function Gallery() {
  const [time, setTime] = createSignal(0);
  const timer = setInterval(() => setTime((t) => t + 0.05), 50);
  onCleanup(() => clearInterval(timer));
  // A fake reduction that swells and falls, with a peak that holds.
  const fake = (seed: number) => (band = 0) => Math.max(0, 6 * Math.sin(time() * 1.7 + seed + band) + 2 + band);
  const peak = (seed: number) => (band = 0) => 8 + band + seed % 3;
  return (
    <main class="grid gap-4 p-4" style={{ "grid-template-columns": "repeat(auto-fill, 300px)" }}>
      <For each={SAMPLES}>
        {(sample, i) => {
          const [effect, setEffect] = createSignal<EffectSpec>(sample);
          return (
            <section class="rounded-md border border-(--color-border-strong) bg-(--color-surface) p-2" data-sample={sample.kind}>
              <h2 class="mb-1 text-xs font-medium text-(--color-text)">{effectLabel(sample.kind)}</h2>
              <EffectControls effect={effect()} bpm={124} beatsPerBar={4}
                meter={{ reduction: fake(i()), peak: peak(i()) }}
                onParam={(param, value) => setEffect((e) => withEffectParam(e, param, value))}
                onAutomate={() => {}} onReplace={() => {}} onReset={() => setEffect(sample)} onRemove={() => {}} />
            </section>
          );
        }}
      </For>
    </main>
  );
}

render(() => <Gallery />, document.getElementById("root")!);
