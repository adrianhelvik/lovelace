import { Show, type JSX } from "solid-js";
import { activeEffectCount, busRouteDescription, ducksOn } from "../busRouting";
import { duckEndLabel } from "../trackDucks";
import type { Bus, Duck, Track } from "../types";
import { formatDb } from "../units";
import UiIcon from "./UiIcon";

/** A chip on a track that says which bus the track plays through. It shows
 *  the bus's effect count and a duck mark when another signal lowers the bus.
 *  A click opens the bus's effect rack. */
export default function BusRouteChip(props: {
  bus: Bus;
  ducks: readonly Duck[];
  /** The song's tracks, to say a duck from a track by the track's name. */
  tracks?: readonly Track[];
  onOpen: () => void;
  /** Extra classes for the button, such as a width limit. */
  class?: string;
  /** Let the effect count and the duck mark wrap under the bus name, for a
   *  narrow mixer strip. */
  wrap?: boolean;
  /** Show the effect count as the effects icon and a number, for a track
   *  header with little room. */
  compact?: boolean;
  /** The track only sends a copy to the bus, and is not one of its inputs. */
  viaSend?: boolean;
}): JSX.Element {
  const effectCount = () => activeEffectCount(props.bus.effects);
  const duckedBy = () => ducksOn(props.bus.name, props.ducks);
  return (
    <button
      type="button"
      class={`flex min-w-0 items-center gap-0.5 rounded px-1 font-mono text-[10px] leading-none text-(--color-bus) bg-(--color-bus-tint) transition-colors hover:bg-(--color-hover) hover:text-(--color-text) focus-visible:outline focus-visible:outline-1 focus-visible:outline-(--color-accent) ${props.class ?? ""}`}
      classList={{ "h-5": !props.wrap, "flex-wrap justify-center py-0.5": !!props.wrap }}
      data-bus-route={props.bus.name}
      aria-label={`Open ${props.bus.name} effects`}
      title={busRouteDescription(props.bus, props.ducks, props.tracks, props.viaSend)}
      onClick={(event) => {
        event.stopPropagation();
        props.onOpen();
      }}
    >
      <span class="shrink-0" aria-hidden="true">→</span>
      {/* The line box is taller than the font so the underscore in a bus
          name such as "pad_bus" is not cut off by the truncation. */}
      <span class="min-w-0 truncate leading-[14px]">{props.bus.name}</span>
      <Show when={effectCount() > 0}>
        <Show
          when={props.compact}
          fallback={<span class="shrink-0 text-(--color-text-dim)">{props.wrap ? "" : "· "}{effectCount()} fx</span>}
        >
          <span class="shrink-0 flex items-center text-(--color-text-dim)" role="img" aria-label={`${effectCount()} effects`}>
            <UiIcon name="effects" size={10} />{effectCount()}
          </span>
        </Show>
      </Show>
      <Show when={duckedBy().length > 0}>
        <span
          class="shrink-0 text-(--color-warning)"
          role="img"
          aria-label={`Ducked by ${duckedBy().map((duck) => `${duckEndLabel(duck.trigger, props.tracks ?? [])} ${formatDb(duck.amount_db)}`).join(", ")}`}
        >
          <UiIcon name="duck" size={11} />
        </span>
      </Show>
    </button>
  );
}
