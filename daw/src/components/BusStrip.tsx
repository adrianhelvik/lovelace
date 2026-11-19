import { For, Show, type JSX } from "solid-js";
import { activeEffectCount, ducksFrom, ducksOn, effectList, tracksFeeding } from "../busRouting";
import { duckEndLabel } from "../trackDucks";
import type { Bus, Duck, Track } from "../types";
import { formatDb, parseDecimal } from "../units";
import DecimalInput from "./DecimalInput";

/** A mixer strip for one bus: its effects, the tracks that feed it, its
 *  level in the master mix and its ducks in words. */
export default function BusStrip(props: {
  bus: Bus;
  tracks: readonly Track[];
  ducks: readonly Duck[];
  /** The bus level in the master mix, in dB. */
  levelDb: number;
  onOpenEffects: () => void;
  /** Set the bus level in the master mix. Without it the level is read only. */
  onChangeLevel?: (gainDb: number) => void;
}): JSX.Element {
  const effectCount = () => activeEffectCount(props.bus.effects);
  const feeders = () => tracksFeeding(props.bus, props.tracks);
  const ducking = () => ducksFrom(props.bus.name, props.ducks);
  const duckedBy = () => ducksOn(props.bus.name, props.ducks);
  return (
    <div
      class="w-[88px] shrink-0 flex flex-col items-stretch gap-2 px-2 py-2 rounded bg-(--color-bus-tint) border border-(--color-border)"
      style={{ "box-shadow": "inset 0 3px 0 var(--color-bus)" }}
      role="group"
      aria-label={`Bus ${props.bus.name}`}
      data-bus-strip={props.bus.name}
    >
      <div class="flex flex-col min-w-0">
        <span class="text-[10px] uppercase tracking-wider text-(--color-bus)">bus</span>
        <span class="min-w-0 truncate text-[10px] font-semibold text-(--color-text)" title={props.bus.name}>
          {props.bus.name}
        </span>
      </div>

      <button
        type="button"
        class="text-[10px] font-mono text-center rounded px-1 py-0.5 transition-colors"
        classList={{
          "bg-(--color-panel) text-(--color-text-muted) hover:bg-(--color-panel-hi) hover:text-(--color-text)": effectCount() === 0,
          "bg-(--color-accent)/20 text-(--color-accent-bright) hover:bg-(--color-accent)/30": effectCount() > 0,
        }}
        aria-label={`Open ${props.bus.name} effects`}
        title={(props.bus.effects?.length ?? 0) > 0 ? `Effects on ${props.bus.name}: ${effectList(props.bus.effects)}` : `${props.bus.name} has no effects. Click to add one.`}
        onClick={() => props.onOpenEffects()}
      >
        fx {effectCount()}
      </button>

      <div class="flex flex-col gap-1 text-[10px] leading-tight text-(--color-text-dim)">
        <Show
          when={feeders().length > 0}
          fallback={<span class="text-(--color-text-muted)">No tracks feed this bus</span>}
        >
          <span>from {feeders().map((track) => track.name).join(", ")}</span>
        </Show>
        <For each={ducking()}>
          {(duck) => (
            <span class="text-(--color-warning)" title={`When ${props.bus.name} plays, ${duckEndLabel(duck.target, props.tracks)} gets ${formatDb(duck.amount_db)} quieter.`}>
              ducks {duckEndLabel(duck.target, props.tracks)} {formatDb(duck.amount_db)}
            </span>
          )}
        </For>
        <For each={duckedBy()}>
          {(duck) => (
            <span class="text-(--color-warning)" title={`When ${duckEndLabel(duck.trigger, props.tracks)} plays, ${props.bus.name} gets ${formatDb(duck.amount_db)} quieter.`}>
              ducked by {duckEndLabel(duck.trigger, props.tracks)} {formatDb(duck.amount_db)}
            </span>
          )}
        </For>
      </div>

      <div class="flex-1" />

      <label class="flex items-center justify-center gap-1 text-[10px] font-mono text-(--color-text-dim)" title="Bus level in the master mix">
        <Show when={props.onChangeLevel} fallback={<span class="tabular">{formatDb(props.levelDb)}</span>}>
          <DecimalInput
            step="0.5"
            class="w-12 bg-(--color-panel) border border-(--color-border) rounded px-1 text-right tabular text-(--color-text)"
            aria-label={`${props.bus.name} level in dB`}
            value={props.levelDb}
            onChange={(event) => {
              const value = parseDecimal(event.currentTarget.value);
              if (Number.isFinite(value)) props.onChangeLevel!(value);
            }}
          />
          <span>dB</span>
        </Show>
      </label>
    </div>
  );
}
