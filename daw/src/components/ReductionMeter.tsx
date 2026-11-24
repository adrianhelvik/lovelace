import { For, Show, type JSX } from "solid-js";

/** The most reduction a meter shows, in dB. */
const FULL_DB = 24;

/** A gain-reduction meter: a bar that grows down from 0 dB with the newest
 *  reduction, a tick at the largest since playback started, and that largest
 *  as a number below. */
export default function ReductionMeter(props: {
  reduction: number;
  peak: number;
  /** The height of the bar in pixels. */
  height?: number;
  label?: string;
}): JSX.Element {
  const height = () => props.height ?? 96;
  const y = (db: number) => (Math.min(Math.max(db, 0), FULL_DB) / FULL_DB) * height();
  return (
    <div class="flex w-9 shrink-0 flex-col items-center gap-0.5" data-reduction-meter={props.label ?? "reduction"}
      role="meter" aria-label={`${props.label ?? "Gain"} reduction`} aria-valuemin={0} aria-valuemax={FULL_DB}
      aria-valuenow={Math.round(props.reduction * 10) / 10} title="Gain reduction while the song plays. The number is the most since playback started.">
      <Show when={props.label}><span class="text-[9px] leading-none text-(--color-text-muted)">{props.label}</span></Show>
      <svg width="14" height={height()} viewBox={`0 0 14 ${height()}`} class="block" aria-hidden="true">
        <rect x="0" y="0" width="14" height={height()} rx="2" fill="var(--color-meter-track)" />
        <For each={[6, 12, 18]}>{(db) => <line x1="0" x2="3" y1={y(db)} y2={y(db)} stroke="var(--color-border-strong)" />}</For>
        <rect x="2" y="0" width="10" height={y(props.reduction)} rx="1" fill="var(--color-accent-bright)" />
        <Show when={props.peak > 0.05}>
          <line x1="1" x2="13" y1={y(props.peak)} y2={y(props.peak)} stroke="var(--color-text)" stroke-width="1.5" />
        </Show>
      </svg>
      <span class="font-mono text-[9px] tabular leading-none" classList={{ "text-(--color-text)": props.peak > 0.05, "text-(--color-text-muted)": props.peak <= 0.05 }}>
        {props.peak > 0.05 ? `−${props.peak.toFixed(1)}` : "0.0"}
      </span>
    </div>
  );
}
