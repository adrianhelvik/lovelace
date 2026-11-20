import { Index, type JSX } from "solid-js";
import { menuItem, menuSeparator, openContextMenu } from "../contextMenu";
import type { Bus, Send, Track } from "../types";
import { parseDecimal } from "../units";
import DecimalInput from "./DecimalInput";

/** The sends of one track on its mixer strip: one row per send with the bus
 *  and the send level, and a "+ send" control that lists the buses and
 *  offers a new bus. */
export default function TrackSends(props: {
  track: Track;
  buses: readonly Bus[];
  /** Replace the track's sends. One undo step. */
  onChangeSends: (sends: Send[]) => void;
  /** Add a new bus and a send to it, in one undo step. */
  onSendToNewBus: () => void;
  /** Open a bus's effect rack. */
  onOpenBus?: (busId: number) => void;
}): JSX.Element {
  const sends = () => props.track.sends ?? [];
  const busOf = (name: string) => props.buses.find((bus) => bus.name === name);
  const change = (index: number, patch: Partial<Send>) =>
    props.onChangeSends(sends().map((send, at) => (at === index ? { ...send, ...patch, modified: true } : send)));
  const remove = (index: number) => props.onChangeSends(sends().filter((_, at) => at !== index));

  function openAddMenu(event: MouseEvent) {
    const used = new Set(sends().map((send) => send.bus));
    openContextMenu(event, [
      ...props.buses.map((bus) => used.has(bus.name)
        ? menuItem(bus.name, () => {}, { disabled: true, hint: "Already" })
        : (bus.inputs ?? []).includes(props.track.id)
          ? menuItem(bus.name, () => {}, { disabled: true, hint: "Plays through it" })
          : menuItem(bus.name, () => props.onChangeSends([...sends(), { bus: bus.name, gain_db: 0, modified: true }]))),
      menuSeparator,
      menuItem("New bus", () => props.onSendToNewBus()),
    ]);
  }

  return (
    <div class="flex flex-col gap-0.5" role="group" aria-label={`${props.track.name} sends`}>
      <Index each={sends()}>
        {(send, index) => (
          <div class="flex flex-col rounded bg-(--color-bus-tint) px-1 py-0.5 font-mono text-[10px] leading-none text-(--color-bus)">
            <button
              type="button"
              class="min-w-0 truncate text-left leading-[14px] hover:text-(--color-text) disabled:hover:text-(--color-bus)"
              aria-label={`Open ${send().bus} effects`}
              title={`${props.track.name} keeps its own path and sends a copy to ${send().bus}. Click to open its effects.`}
              disabled={!busOf(send().bus)}
              onClick={() => { const bus = busOf(send().bus); if (bus) props.onOpenBus?.(bus.id); }}
            >
              → {send().bus}
            </button>
            <div class="flex items-center gap-0.5 text-(--color-text-dim)">
              <DecimalInput
                step="0.5"
                class="w-9 min-w-0 rounded bg-(--color-panel) px-0.5 text-right tabular text-(--color-text) outline-none focus:outline focus:outline-1 focus:outline-(--color-accent)"
                aria-label={`Send level from ${props.track.name} to ${send().bus}, in dB`}
                title={`Send level to ${send().bus}, in dB`}
                value={send().gain_db ?? 0}
                onChange={(event) => {
                  const value = parseDecimal(event.currentTarget.value);
                  if (Number.isFinite(value)) change(index, { gain_db: value });
                }}
              />
              <span>dB</span>
              <button
                type="button"
                class="ml-auto shrink-0 px-0.5 text-(--color-text-muted) hover:text-(--color-danger)"
                aria-label={`Remove the send from ${props.track.name} to ${send().bus}`}
                title="Remove send"
                onClick={() => remove(index)}
              >
                ×
              </button>
            </div>
          </div>
        )}
      </Index>
      <button
        type="button"
        class="h-4 rounded text-[10px] font-mono leading-none text-(--color-text-muted) transition-colors hover:bg-(--color-panel-hi) hover:text-(--color-text)"
        aria-label={`Add a send from ${props.track.name}`}
        aria-haspopup="menu"
        title="Send a copy of this track to a bus"
        onClick={openAddMenu}
      >
        + send
      </button>
    </div>
  );
}
