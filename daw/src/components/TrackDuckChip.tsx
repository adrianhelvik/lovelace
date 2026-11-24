import { Show, createSignal, type JSX } from "solid-js";
import { anchorOf, type AnchorRect } from "../popoverPlacement";
import { duckChipLabel, duckChipTrigger, duckEndLabel, duckTargetChipLabel, duckTriggerLabel, type PadsOf } from "../trackDucks";
import type { Duck, Track } from "../types";
import { formatDb, formatDbNumber } from "../units";
import DuckPopover from "./DuckPopover";
import UiIcon from "./UiIcon";

/** A chip on a track that another track ducks: "ducked by Kick −8 dB", or
 *  "ducked by Drums · Kick −6 dB" for one pad of a kit. On the trigger's side,
 *  such as a kit's pad, it names the target instead: "ducks Bass −8 dB". A
 *  click opens a small popover to set the amount, attack and release, and to
 *  remove the duck. */
export default function TrackDuckChip(props: {
  duck: Duck;
  tracks: readonly Track[];
  /** The pads of each track's kit, to name a pad the duck listens to. */
  padsOf?: PadsOf;
  onChange: (patch: Partial<Pick<Duck, "amount_db" | "attack_ms" | "release_ms">>) => void;
  onRemove: () => void;
  /** Extra classes for the chip, such as a width limit. */
  class?: string;
  /** Let the words wrap onto a second line, for a narrow mixer strip. */
  wrap?: boolean;
  /** Let the duck icon stand for "ducked by" and drop the unit, for a track
   *  header with little room. The accessible name and the tooltip keep the
   *  words. */
  compact?: boolean;
  /** Show the duck from its trigger's side: "ducks Bass −8 dB". */
  fromTrigger?: boolean;
}): JSX.Element {
  const [anchor, setAnchor] = createSignal<AnchorRect | null>(null);
  let chipRef: HTMLButtonElement | undefined;
  const trigger = () => duckTriggerLabel(props.duck, props.tracks, props.padsOf);
  const target = () => duckEndLabel(props.duck.target, props.tracks);
  const label = () => (props.fromTrigger ? duckTargetChipLabel(props.duck, props.tracks) : duckChipLabel(props.duck, props.tracks, props.padsOf));

  const close = () => setAnchor(null);

  function toggle() {
    if (anchor()) return close();
    setAnchor(anchorOf(chipRef!));
  }

  return (
    <>
      <button
        ref={chipRef}
        type="button"
        class={`flex min-w-0 items-center rounded font-mono text-[10px] leading-none text-(--color-warning) bg-(--color-panel) transition-colors hover:bg-(--color-hover) hover:text-(--color-text) focus-visible:outline focus-visible:outline-1 focus-visible:outline-(--color-accent) ${props.class ?? ""}`}
        classList={{ "gap-x-1 px-1": !props.compact, "h-5": !props.wrap, "flex-wrap justify-center py-0.5": !!props.wrap, "gap-x-0.5 px-0.5": !!props.compact }}
        aria-label={`${label()}. Open the duck settings.`}
        aria-expanded={anchor() != null}
        aria-haspopup="dialog"
        title={`While ${trigger()} plays, ${target()} gets ${formatDb(props.duck.amount_db)} quieter. Click to change.`}
        data-track-duck={props.duck.trigger}
        onClick={(event) => {
          event.stopPropagation();
          toggle();
        }}
      >
        {/* The trigger name truncates before "ducked by" and the amount do. */}
        <span class="flex shrink-0 items-center gap-0.5" aria-hidden="true">
          <UiIcon name="duck" size={11} />
          <Show when={!props.compact}>{props.fromTrigger ? "ducks" : "ducked by"}</Show>
        </span>
        <span class="min-w-0 truncate leading-[14px] text-(--color-text-dim)" aria-hidden="true">{props.fromTrigger ? target() : duckChipTrigger(props.duck, props.tracks, props.padsOf)}</span>
        <span class="shrink-0 tabular" aria-hidden="true">{props.compact ? formatDbNumber(props.duck.amount_db) : formatDb(props.duck.amount_db)}</span>
      </button>
      <Show when={anchor()}>
        {(at) => (
          <DuckPopover duck={props.duck} tracks={props.tracks} padsOf={props.padsOf} anchor={at()}
            onChange={props.onChange} onRemove={props.onRemove} onClose={close}
            keepOpenFor={() => chipRef} />
        )}
      </Show>
    </>
  );
}
