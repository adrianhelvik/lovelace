import { For, type JSX } from "solid-js";

import {
  LOUDNESS_BAR_MAX,
  LOUDNESS_BAR_MIN,
  LOUDNESS_MARKS,
  loudnessBarFraction,
  useMasterLoudness,
} from "../loudness";
import { formatLufs } from "../units";

interface Props {
  /** True while the transport plays. Otherwise the readout shows "–". */
  playing: boolean;
  /** A single row with a short bar, for the transport bar. Without it the
   *  bar fills the width and the value sits below it, for the mixer strip. */
  compact?: boolean;
}

const MARKS_TEXT = "Marks at −23, −14 and −9 LUFS.";

/** The master's loudness: short-term LUFS as a number and momentary LUFS as a
 *  thin bar with marks at −23, −14 and −9 LUFS. It shows "–" while the
 *  transport is stopped or the master is silent. */
export default function LoudnessReadout(props: Props): JSX.Element {
  const reading = useMasterLoudness(() => props.playing);
  const shortTerm = () => formatLufs(reading().shortTerm);
  const momentary = () => formatLufs(reading().momentary);
  const label = () =>
    reading().shortTerm == null ? "Short-term loudness: no reading" : `Short-term loudness ${shortTerm()}`;

  return (
    <div
      class="flex"
      classList={{
        "flex-col items-stretch gap-1": !props.compact,
        "items-center gap-1.5": !!props.compact,
      }}
      role="group"
      aria-label={label()}
      title={`${label()}. Momentary loudness ${momentary()}. ${MARKS_TEXT}`}
    >
      <div
        class="relative h-1 rounded-sm bg-(--color-meter-track)"
        classList={{ "w-8 shrink-0": !!props.compact, "w-full": !props.compact }}
        role="meter"
        aria-label="Momentary loudness"
        aria-valuemin={LOUDNESS_BAR_MIN}
        aria-valuemax={LOUDNESS_BAR_MAX}
        aria-valuenow={LOUDNESS_BAR_MIN + loudnessBarFraction(reading().momentary) * (LOUDNESS_BAR_MAX - LOUDNESS_BAR_MIN)}
        aria-valuetext={reading().momentary == null ? "No reading" : momentary()}
      >
        <div
          class="absolute inset-y-0 left-0 rounded-sm bg-(--color-accent)"
          style={{ width: `${loudnessBarFraction(reading().momentary) * 100}%`, transition: "width 90ms linear" }}
        />
        <For each={LOUDNESS_MARKS}>
          {(mark) => (
            <span
              class="absolute -inset-y-0.5 w-px bg-(--color-text-muted)"
              style={{ left: `${loudnessBarFraction(mark) * 100}%` }}
              aria-hidden="true"
            />
          )}
        </For>
      </div>
      <span
        class="font-mono tabular text-[10px] leading-none text-(--color-text-muted)"
        classList={{ "w-[10ch] text-right": !!props.compact, "text-center": !props.compact }}
      >
        {shortTerm()}
      </span>
    </div>
  );
}
