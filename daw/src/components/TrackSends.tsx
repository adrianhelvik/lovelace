import { Index, useContext, type JSX } from "solid-js";
import { menuItem, menuSeparator, openContextMenu } from "../contextMenu";
import { NEW_SEND_DB, SEND_BUS_CHOICES, SEND_DB_RANGE, SendBusActions, formatSendDb } from "../sendBus";
import type { Bus, Send, Track } from "../types";
import ScrubValue from "./ScrubValue";

/** The sends of one track on its mixer strip: one row per send with the bus
 *  and the send level, and a "+ send" control that lists the buses and
 *  offers a new bus. */
export default function TrackSends(props: {
  track: Track;
  buses: readonly Bus[];
  /** Replace the track's sends. One undo step. */
  onChangeSends: (sends: Send[]) => void;
  /** Add a new empty bus and a send to it, in one undo step. A reverb or a
   *  delay send goes through `SendBusActions` when the app provides it. */
  onSendToNewBus: () => void;
  /** Open a bus's effect rack. */
  onOpenBus?: (busId: number) => void;
}): JSX.Element {
  const actions = useContext(SendBusActions);
  const sends = () => props.track.sends ?? [];
  const busOf = (name: string) => props.buses.find((bus) => bus.name === name);
  const change = (index: number, patch: Partial<Send>) =>
    props.onChangeSends(sends().map((send, at) => (at === index ? { ...send, ...patch, modified: true } : send)));
  const remove = (index: number) => props.onChangeSends(sends().filter((_, at) => at !== index));

  /** One undo step from a press on a slider until the pointer lifts
   *  anywhere. */
  function holdGesture() {
    if (!actions) return;
    actions.beginGesture();
    const end = () => {
      window.removeEventListener("pointerup", end, true);
      window.removeEventListener("pointercancel", end, true);
      actions.endGesture();
    };
    window.addEventListener("pointerup", end, true);
    window.addEventListener("pointercancel", end, true);
  }

  function openAddMenu(event: MouseEvent) {
    const used = new Set(sends().map((send) => send.bus));
    openContextMenu(event, [
      ...props.buses.map((bus) => used.has(bus.name)
        ? menuItem(bus.name, () => {}, { disabled: true, hint: "Already" })
        : (bus.inputs ?? []).includes(props.track.id)
          ? menuItem(bus.name, () => {}, { disabled: true, hint: "Plays through it" })
          : menuItem(bus.name, () => props.onChangeSends([...sends(), { bus: bus.name, gain_db: NEW_SEND_DB, modified: true }]))),
      menuSeparator,
      ...SEND_BUS_CHOICES.filter((choice) => actions || choice.kind === "empty").map((choice) => menuItem(choice.label, () => {
        if (actions) actions.sendToNewBus(props.track.id, choice.kind);
        else props.onSendToNewBus();
      })),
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
            <div class="flex items-center gap-1 text-(--color-text-dim)">
              <input type="range" class="h-5 min-w-0 flex-1 cursor-ew-resize accent-(--color-bus)"
                min={SEND_DB_RANGE.min} max={SEND_DB_RANGE.max} step={SEND_DB_RANGE.step} value={send().gain_db ?? 0}
                aria-label={`Send level from ${props.track.name} to ${send().bus}`} aria-valuetext={`${formatSendDb(send().gain_db ?? 0)} dB`}
                title={`Send level to ${send().bus} · drag · double-click for ${NEW_SEND_DB} dB`}
                onPointerDown={holdGesture}
                onInput={(event) => change(index, { gain_db: Number(event.currentTarget.value) })}
                onDblClick={() => change(index, { gain_db: NEW_SEND_DB })} />
              <button
                type="button"
                class="grid h-5 w-5 shrink-0 place-items-center rounded text-[12px] text-(--color-text-muted) hover:bg-(--color-danger-tint) hover:text-(--color-danger)"
                aria-label={`Remove the send from ${props.track.name} to ${send().bus}`}
                title="Remove send"
                onClick={() => remove(index)}
              >
                ×
              </button>
            </div>
            <div class="-mt-0.5 flex items-center justify-end text-(--color-text-dim)">
              <ScrubValue value={send().gain_db ?? 0} min={SEND_DB_RANGE.min} max={SEND_DB_RANGE.max} step={SEND_DB_RANGE.step}
                label={`Send level from ${props.track.name} to ${send().bus}, in dB`} format={formatSendDb}
                onBegin={() => actions?.beginGesture()} onEnd={() => actions?.endGesture()}
                onChange={(value) => change(index, { gain_db: value })} />
              <span>dB</span>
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
