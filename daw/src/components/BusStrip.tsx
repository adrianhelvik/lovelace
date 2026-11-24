import { For, Show, createSignal, type JSX } from "solid-js";
import { menuItem, menuSeparator, openContextMenu } from "../contextMenu";
import { activeEffectCount, busFaderGain, busLevelFromFaderGain, ducksFrom, ducksOn, effectList, tracksFeeding } from "../busRouting";
import { duckEndLabel } from "../trackDucks";
import type { Bus, Duck, Track } from "../types";
import { formatDb, formatGainDb, parseVolumeText } from "../units";
import MixValueField from "./MixValueField";
import InlineEdit from "./InlineEdit";
import { MeterBarV } from "./Meter";
import VFader, { VOL_MAX } from "./VFader";

/** A mixer strip for one bus: its name, its effects, the tracks that feed
 *  it, its ducks in words and a fader for its level in the master mix. */
export default function BusStrip(props: {
  bus: Bus;
  tracks: readonly Track[];
  ducks: readonly Duck[];
  /** The bus level in the master mix, in dB. */
  levelDb: number;
  /** The playback peak of the bus after its effects and its level in the
   *  master mix, linear. 0 while stopped. */
  peak: number;
  onOpenEffects: () => void;
  /** Set the bus level in the master mix. Without it the level is read only. */
  onChangeLevel?: (gainDb: number) => void;
  /** Rename the bus. Without it the name is read only. */
  onRename?: (name: string) => void;
  /** Remove the bus. Its right-click menu offers it. */
  onRemove?: () => void;
}): JSX.Element {
  const [renameRequest, setRenameRequest] = createSignal(0);
  const effectCount = () => activeEffectCount(props.bus.effects);
  const feeders = () => tracksFeeding(props.bus, props.tracks);
  const ducking = () => ducksFrom(props.bus.name, props.ducks);
  const duckedBy = () => ducksOn(props.bus.name, props.ducks);
  return (
    <div
      class="w-[108px] shrink-0 flex flex-col items-stretch gap-2 px-2 py-2 rounded bg-(--color-bus-tint) border border-(--color-border)"
      style={{ "box-shadow": "inset 0 3px 0 var(--color-bus)" }}
      role="group"
      aria-label={`Bus ${props.bus.name}`}
      data-bus-strip={props.bus.name}
      onContextMenu={(event) => {
        if ((event.target as HTMLElement).closest("input, textarea")) return;
        // The menu stays open a moment. Its rows act on the handlers it opened with.
        const openEffects = props.onOpenEffects;
        const remove = props.onRemove;
        openContextMenu(event, [
          menuItem("Rename…", () => setRenameRequest((n) => n + 1), props.onRename ? undefined : { disabled: true }),
          menuItem("Open effects", () => openEffects()),
          menuSeparator,
          menuItem("Remove bus", () => remove?.(), { danger: true, disabled: !remove }),
        ]);
      }}
    >
      <div class="flex flex-col min-w-0">
        <span class="text-[10px] uppercase tracking-wider text-(--color-bus)">bus</span>
        <Show
          when={props.onRename}
          fallback={
            <span class="min-w-0 truncate text-[10px] font-semibold text-(--color-text)" title={props.bus.name}>
              {props.bus.name}
            </span>
          }
        >
          <InlineEdit
            value={props.bus.name}
            onCommit={(next) => props.onRename!(next)}
            editRequest={renameRequest()}
            class="text-[10px] font-semibold text-(--color-text)"
            fullWidth
          />
        </Show>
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

      <div class="flex-1 min-h-[96px] py-1 flex items-stretch justify-center gap-2">
        <Show when={props.onChangeLevel}>
          <div class="h-full flex">
            <VFader
              value={busFaderGain(props.levelDb)}
              max={VOL_MAX}
              unity={1.0}
              color="var(--color-bus)"
              label={`${props.bus.name} level`}
              onChange={(gain) => props.onChangeLevel!(busLevelFromFaderGain(gain))}
            />
          </div>
        </Show>
        <MeterBarV level={props.peak} label={`${props.bus.name} playback level`} />
      </div>
      <MixValueField label={`${props.bus.name} level value`} value={busFaderGain(props.levelDb)} format={formatGainDb}
        parse={(text) => { const v = parseVolumeText(text); return v == null ? null : Math.min(VOL_MAX, v); }}
        onCommit={(gain) => props.onChangeLevel?.(busLevelFromFaderGain(gain))}
        disabled={!props.onChangeLevel}
        title="Bus level in the master mix. Type a value and press Enter."
        class="w-[4.5rem] self-center text-center leading-tight text-(--color-text-dim)" />
      <span class="text-[10px] font-mono text-center text-(--color-text-muted) tabular leading-tight" title="Peak level">
        {formatGainDb(props.peak)}
      </span>
    </div>
  );
}
