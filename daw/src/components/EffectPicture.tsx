import { Match, Show, Switch, type JSX } from "solid-js";
import { FREQUENCY_PICTURE_KINDS } from "../frequencyPicture";
import { LEVEL_PICTURE_KINDS } from "../levelPicture";
import type { EffectSpec } from "../types";
import { EQUALIZER_KIND } from "../equalizer";
import EqualizerPicture from "./EqualizerPicture";
import type { ValueModulation } from "./EffectValueRow";
import FrequencyPicture from "./FrequencyPicture";
import LevelPicture from "./LevelPicture";
import { DelayPicture, ReverbPicture } from "./TimePictures";

/** The live gain reduction of one effect, in dB. `band` picks a band of a
 *  multiband compressor. */
export interface EffectMeter {
  reduction: (band?: number) => number;
  peak: (band?: number) => number;
}

/** A picture of what an effect does to the sound, for the kinds that have
 *  one. Every other kind shows nothing. The sliders below stay the way to set
 *  a value from the keyboard, so the picture takes no focus. */
export default function EffectPicture(props: {
  effect: EffectSpec;
  onParam: (param: number, value: number) => void;
  meter?: EffectMeter;
  bpm?: number;
  beatsPerBar?: number;
  /** For the EQ, whose picture holds the controls of its values. */
  onAutomate?: (param: number) => void;
  modulation?: ValueModulation;
  /** True when the effect does not play: it is switched off, or the whole
   *  list is bypassed. The picture then shows faded and grey. */
  off?: boolean;
}): JSX.Element {
  const hasPicture = () => props.effect.kind === EQUALIZER_KIND || FREQUENCY_PICTURE_KINDS.has(props.effect.kind)
    || LEVEL_PICTURE_KINDS.has(props.effect.kind) || props.effect.kind === "delay" || props.effect.kind === "reverb";
  return (
    <Show when={hasPicture()}>
      <div class="relative transition-[opacity,filter]" data-picture-frame data-off={props.off ? "true" : undefined}
        classList={{ "opacity-35 grayscale": props.off }}>
        <Pictures {...props} />
      </div>
      <Show when={props.off}>
        <p class="-mt-1 text-[10px] text-(--color-text-muted)">Off. This effect does not play.</p>
      </Show>
    </Show>
  );
}

function Pictures(props: {
  effect: EffectSpec;
  onParam: (param: number, value: number) => void;
  meter?: EffectMeter;
  bpm?: number;
  beatsPerBar?: number;
  onAutomate?: (param: number) => void;
  modulation?: ValueModulation;
}): JSX.Element {
  return (
    <Switch>
      <Match when={props.effect.kind === EQUALIZER_KIND}>
        <EqualizerPicture effect={props.effect} onParam={props.onParam} onAutomate={props.onAutomate} modulation={props.modulation} />
      </Match>
      <Match when={FREQUENCY_PICTURE_KINDS.has(props.effect.kind)}>
        <FrequencyPicture effect={props.effect} onParam={props.onParam} meter={props.effect.kind === "multiband" ? props.meter : undefined} />
      </Match>
      <Match when={LEVEL_PICTURE_KINDS.has(props.effect.kind)}>
        <LevelPicture effect={props.effect} onParam={props.onParam} meter={props.meter} />
      </Match>
      <Match when={props.effect.kind === "delay"}>
        <DelayPicture effect={props.effect} onParam={props.onParam} bpm={props.bpm} beatsPerBar={props.beatsPerBar} />
      </Match>
      <Match when={props.effect.kind === "reverb"}>
        <ReverbPicture effect={props.effect} />
      </Match>
    </Switch>
  );
}
