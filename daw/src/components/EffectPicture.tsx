import { Match, Switch, type JSX } from "solid-js";
import { FREQUENCY_PICTURE_KINDS } from "../frequencyPicture";
import { LEVEL_PICTURE_KINDS } from "../levelPicture";
import type { EffectSpec } from "../types";
import { EQUALIZER_KIND } from "../equalizer";
import EqualizerPicture from "./EqualizerPicture";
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
}): JSX.Element {
  return (
    <Switch>
      <Match when={props.effect.kind === EQUALIZER_KIND}>
        <EqualizerPicture effect={props.effect} onParam={props.onParam} onAutomate={props.onAutomate} />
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
