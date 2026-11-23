import { Show, type JSX } from "solid-js";

import { cpuLabel, type CpuReading } from "../audioSettings";

interface Props {
  reading: CpuReading;
  /** Opens the Audio settings, where a larger buffer gives the audio more time. */
  onOpen?: () => void;
}

/** The CPU meter: a bar for the average share of the buffer's time the audio
 *  uses, a tick for the worst buffer, both over the last second, and a red
 *  mark when a buffer came late and the sound dropped out. */
export default function CpuMeter(props: Props): JSX.Element {
  const fraction = (share: number) => Math.min(1, Math.max(0, share));
  const busy = () => props.reading.worst >= 0.8;
  return (
    <button
      class="flex h-6 items-center gap-1 rounded px-1 font-mono text-[10px] leading-none text-(--color-text-muted) hover:bg-(--color-panel)/55"
      onClick={() => props.onOpen?.()}
      title={`${cpuLabel(props.reading)} Click for the Audio settings.`}
      aria-label={cpuLabel(props.reading)}
    >
      <span>CPU</span>
      <span class="relative h-1 w-6 rounded-sm bg-(--color-meter-track)" aria-hidden="true">
        <span
          class="absolute inset-y-0 left-0 rounded-sm"
          classList={{ "bg-(--color-meter-safe)": !busy(), "bg-(--color-meter-hot)": busy() }}
          style={{ width: `${fraction(props.reading.average) * 100}%` }}
        />
        <span class="absolute -inset-y-0.5 w-px bg-(--color-text-dim)" style={{ left: `${fraction(props.reading.worst) * 100}%` }} />
      </span>
      <span class="w-[4ch] text-right tabular">{Math.round(props.reading.average * 100)}%</span>
      <Show when={props.reading.late > 0}>
        <span class="h-1.5 w-1.5 rounded-full bg-(--color-meter-clip)" data-testid="cpu-late" />
      </Show>
    </button>
  );
}
