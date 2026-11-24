// Copying effects between tracks, buses and the master.
//
// A copy is a new set of effects with the same values and switches. It has
// no link to the effects it came from, so a later change on one side leaves
// the other alone. Curves stay behind: a curve belongs to the timeline of the
// track it was drawn on, and a bus has no curves at all.

import type { EffectOwner } from "./patchGraph";
import { ownerEffects } from "./patchGraph";
import { insertEffects } from "./patchEdits";
import type { EffectSpec, Session } from "./types";
import { omit } from "./omit";

const COPIED_KEY = "lovelace-daw:clipboard:effects:v1";

function readCopied(): EffectSpec[] | null {
  try {
    const raw = window.localStorage?.getItem(COPIED_KEY);
    if (!raw) return null;
    const parsed = JSON.parse(raw) as unknown;
    return Array.isArray(parsed) && parsed.length > 0 ? (parsed as EffectSpec[]) : null;
  } catch {
    return null;
  }
}

let copied: EffectSpec[] | null = typeof window === "undefined" ? null : readCopied();

/** One effect as a copy: the same kind, values and switch, without curves. */
export function effectCopy(effect: EffectSpec): EffectSpec {
  return omit(structuredClone(effect), "param_automation");
}

/** Keep `effects` to paste later. The copy outlives the panel and a reload. */
export function copyEffects(effects: readonly EffectSpec[]): void {
  if (effects.length === 0) return;
  copied = effects.map(effectCopy);
  try {
    window.localStorage?.setItem(COPIED_KEY, JSON.stringify(copied));
  } catch {
    // Without storage the copy still lasts until the app closes.
  }
}

/** A fresh copy of the effects copied last, or null when nothing is copied. */
export function copiedEffects(): EffectSpec[] | null {
  return copied ? copied.map(effectCopy) : null;
}

/** Forget the copied effects. Tests start from an empty clipboard with it. */
export function clearCopiedEffects(): void {
  copied = null;
  try {
    window.localStorage?.removeItem(COPIED_KEY);
  } catch {
    // Nothing to forget.
  }
}

/** A place effects can be copied to, with the words a menu shows for it. */
export interface EffectDestination { label: string; owner: EffectOwner }

const sameOwner = (a: EffectOwner, b: EffectOwner | null) =>
  !!b && a.kind === b.kind
  && (a.kind !== "track" || (b.kind === "track" && a.trackId === b.trackId))
  && (a.kind !== "bus" || (b.kind === "bus" && a.busId === b.busId));

/** Every track, bus and the master, in mixer order, except `from`. */
export function effectDestinations(session: Session, from: EffectOwner | null): EffectDestination[] {
  const all: EffectDestination[] = [
    ...session.tracks.map((t): EffectDestination => ({ label: t.name, owner: { kind: "track", trackId: t.id } })),
    ...(session.buses ?? []).map((b): EffectDestination => ({ label: `Bus ${b.name}`, owner: { kind: "bus", busId: b.id } })),
    { label: "Master", owner: { kind: "master" } },
  ];
  return all.filter((d) => !sameOwner(d.owner, from));
}

/** The words for `owner` in a notice, such as "Bass" or "Bus Reverb". */
export function destinationLabel(session: Session, owner: EffectOwner): string {
  switch (owner.kind) {
    case "track":
    case "sound": return session.tracks.find((t) => t.id === owner.trackId)?.name ?? "the track";
    case "bus": return `Bus ${session.buses?.find((b) => b.id === owner.busId)?.name ?? ""}`.trim();
    case "master": return "Master";
  }
}

/** The session with copies of `effects` added after the effects `owner`
 *  already has. */
export function pasteEffects(session: Session, owner: EffectOwner, effects: readonly EffectSpec[]): Session {
  if (effects.length === 0) return session;
  return insertEffects(session, { owner, index: ownerEffects(session, owner).length }, effects.map(effectCopy));
}

/** The notice after a paste or a copy to another place. */
export function pastedNotice(count: number, where: string): string {
  return `Added ${count === 1 ? "1 effect" : `${count} effects`} to ${where}.`;
}

/** The question "Link effects with" asks before it links two tracks. Linked
 *  tracks play one set of effects, so the words say that a change spreads. */
export function linkEffectsQuestion(from: string, to: string): { title: string; message: string; confirmLabel: string } {
  return {
    title: `Link the effects of ${from} and ${to}?`,
    message: `${to} gets the effects of ${from}, and its own effects go away. `
      + `After that, a change on either track changes both. `
      + `To give ${to} a copy it can change on its own, use "Copy effects to" instead.`,
    confirmLabel: "Link",
  };
}

/** The notice after tracks were linked: "Lead and Kick now share …". */
export function linkedNotice(names: readonly string[]): string {
  const list = names.length <= 1 ? names.join("") : `${names.slice(0, -1).join(", ")} and ${names[names.length - 1]}`;
  return `${list} now share one set of effects. A change on one changes all of them.`;
}
