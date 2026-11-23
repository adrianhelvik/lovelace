// Sends and the buses they feed.
//
// A send plays a copy of a track into a bus. The track still reaches the
// master on its own, so a reverb or a delay on a send bus only needs to add
// the wet sound: its mix starts at 1. A new send starts well below the track,
// at the level people usually start a reverb send from.

import { createContext } from "solid-js";
import { EFFECT_MIME, createDefaultEffect, effectDef, effectsFromDrag, withEffectParam } from "./effects";
import { newBus } from "./busRouting";
import type { EffectOwner } from "./patchGraph";
import type { Bus, EffectSpec, Session } from "./types";

/** The level of a new send, in dB. */
export const NEW_SEND_DB = -12;

/** The range of the send level control, in dB. */
export const SEND_DB_RANGE = { min: -60, max: 6, step: 0.5 } as const;

/** The kinds of effect that mix their wet sound with the dry one. */
const WET_KINDS = new Set(["reverb", "delay"]);

/** True when some track sends to `bus`. */
export function busIsFedBySends(session: Session, bus: Bus): boolean {
  return session.tracks.some((track) => (track.sends ?? []).some((send) => send.bus === bus.name));
}

/** The index of the "mix" setting of `kind`, or -1. */
function mixParam(kind: string): number {
  return effectDef(kind)?.params.findIndex((param) => param.name === "mix") ?? -1;
}

/** A new effect of `kind` for a bus. On a bus fed by sends, a reverb or a
 *  delay starts fully wet, since the dry sound already reaches the master
 *  from the track. */
export function newBusEffect(kind: string, fedBySends: boolean): EffectSpec {
  const effect = createDefaultEffect(kind);
  const mix = mixParam(kind);
  return fedBySends && WET_KINDS.has(kind) && mix >= 0 ? withEffectParam(effect, mix, 1) : effect;
}

/** True when `owner` is a bus that some track sends to. */
export function ownerIsFedBySends(session: Session, owner: EffectOwner): boolean {
  if (owner.kind !== "bus") return false;
  const bus = session.buses?.find((b) => b.id === owner.busId);
  return !!bus && busIsFedBySends(session, bus);
}

/** A new effect of `kind` for `owner`, wherever it is added from. On a bus
 *  fed by sends, a reverb or a delay starts fully wet. */
export function newEffectFor(session: Session, owner: EffectOwner, kind: string): EffectSpec {
  return newBusEffect(kind, ownerIsFedBySends(session, owner));
}

/** The effects a drop from the Sounds browser adds to `owner`. One effect
 *  from the list starts as `newEffectFor` makes it. A saved chain keeps its
 *  values. Null when the drop carries no effect. */
export function droppedEffects(session: Session, owner: EffectOwner | null, data: DataTransfer | null | undefined): EffectSpec[] | null {
  const effects = effectsFromDrag(data);
  const kind = data?.getData(EFFECT_MIME);
  return effects && kind && owner ? [newEffectFor(session, owner, kind)] : effects;
}

/** The words the panel shows after a new effect starts fully wet. */
export const FULLY_WET_NOTICE = "Mix set to 1, fully wet. The dry sound already reaches the master from each track.";

/** True when `effect` was made fully wet by `newBusEffect`. */
export function startsFullyWet(kind: string, fedBySends: boolean): boolean {
  return fedBySends && WET_KINDS.has(kind) && mixParam(kind) >= 0;
}

/** A bus name from `base` that no bus has yet: "Reverb", then "Reverb2". */
export function freeBusName(buses: readonly Bus[], base: string): string {
  if (!buses.some((bus) => bus.name === base)) return base;
  let number = 2;
  while (buses.some((bus) => bus.name === `${base}${number}`)) number += 1;
  return `${base}${number}`;
}

/** What "+ send → New …" makes: a bus with a reverb, one with a delay, or an
 *  empty one. */
export type SendBusKind = "reverb" | "delay" | "empty";

/** The menu words for each kind of new send bus. */
export const SEND_BUS_CHOICES: ReadonlyArray<{ kind: SendBusKind; label: string }> = [
  { kind: "reverb", label: "New reverb send" },
  { kind: "delay", label: "New delay send" },
  { kind: "empty", label: "New empty bus" },
];

/** The session with a new bus and a send to it from `trackId` at
 *  `NEW_SEND_DB`. A reverb or delay bus is named after its effect and plays
 *  it fully wet. */
export function sendToNewBus(session: Session, trackId: number, kind: SendBusKind): Session {
  const buses = session.buses ?? [];
  const blank = newBus(buses);
  const bus: Bus = kind === "empty"
    ? blank
    : { ...blank, name: freeBusName(buses, kind === "reverb" ? "Reverb" : "Delay"), effects: [newBusEffect(kind, true)] };
  return {
    ...session,
    buses: [...buses, bus],
    tracks: session.tracks.map((track) => track.id === trackId
      ? { ...track, sends: [...(track.sends ?? []), { bus: bus.name, gain_db: NEW_SEND_DB, modified: true }] }
      : track),
  };
}

/** A send level as the control shows it: "−12.0 dB", "−∞" at the bottom. */
export function formatSendDb(db: number): string {
  if (db <= SEND_DB_RANGE.min) return "−∞";
  const text = (Math.round(db * 10) / 10).toFixed(1);
  return `${db > 0 ? "+" : ""}${text.replace("-", "−")}`;
}

/** What a send control can ask of the app beyond its own track: a new bus
 *  of a kind, and one undo step for a slider drag. The app provides it, so a
 *  send works the same in the mixer strip and in the Track panel. */
export interface SendBusActionsValue {
  sendToNewBus: (trackId: number, kind: SendBusKind) => void;
  beginGesture: () => void;
  endGesture: () => void;
}

export const SendBusActions = createContext<SendBusActionsValue>();
