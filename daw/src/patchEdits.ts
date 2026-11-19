// Edits the patch canvas makes, as pure functions from a session to the next
// session. Each one goes through the same model functions the effect rack,
// the mixer and the routing panel use, so every view stays one model.

import { newBus, renameBus, routeTrackToBus, routeTrackToMaster, withBusEffects } from "./busRouting";
import { replacedEffect } from "./effects";
import { ownerEffects, sameOwner, type EffectOwner, type EffectSlot } from "./patchGraph";
import { applyTrackEffects, replaceTrackEffectChain } from "./sessionEdit";
import { withTrackDuck } from "./trackDucks";
import type { EffectSpec, Session } from "./types";

export { renameBus, routeTrackToBus, routeTrackToMaster };

/** The session with `owner` playing `effects`. A track goes through the
 *  effect rack's chain edit, a bus through the bus rack's. */
export function withOwnerEffects(session: Session, owner: EffectOwner, effects: EffectSpec[]): Session {
  switch (owner.kind) {
    case "track": return replaceTrackEffectChain(session, owner.trackId, effects);
    case "bus": return withBusEffects(session, owner.busId, effects);
    case "master": return { ...session, master_effects: effects };
  }
}

/** The session with `effects` put in at `slot`. */
export function insertEffects(session: Session, slot: EffectSlot, effects: EffectSpec[]): Session {
  const chain = ownerEffects(session, slot.owner);
  const at = Math.max(0, Math.min(chain.length, slot.index));
  return withOwnerEffects(session, slot.owner, [...chain.slice(0, at), ...effects, ...chain.slice(at)]);
}

/** The session without the effect at `index` of `owner`. */
export function removeEffect(session: Session, owner: EffectOwner, index: number): Session {
  const chain = ownerEffects(session, owner);
  if (index < 0 || index >= chain.length) return session;
  return withOwnerEffects(session, owner, chain.filter((_, i) => i !== index));
}

/** The session with the effect at `index` switched on or off. */
export function setEffectEnabled(session: Session, owner: EffectOwner, index: number, enabled: boolean): Session {
  const chain = ownerEffects(session, owner);
  if (!chain[index]) return session;
  return withOwnerEffects(session, owner, chain.map((fx, i) => (i === index ? { ...fx, enabled } : fx)));
}

/** The session with the effect at `index` replaced by a fresh `kind`, as the
 *  rack's Replace does. */
export function replaceEffect(session: Session, owner: EffectOwner, index: number, kind: string): Session {
  const chain = ownerEffects(session, owner);
  if (!chain[index]) return session;
  return withOwnerEffects(session, owner, chain.map((fx, i) => (i === index ? replacedEffect(fx, kind) : fx)));
}

/** The session with one setting of one effect changed. */
export function setEffectParam(session: Session, owner: EffectOwner, index: number, param: number, value: number): Session {
  const chain = ownerEffects(session, owner);
  if (!chain[index]) return session;
  const next = chain.map((fx, i) => (i === index ? { ...fx, params: fx.params.map((p, j) => (j === param ? value : p)) } : fx));
  // A setting is not a change of chain shape. A track keeps its macros and
  // its automation view, as with the rack's sliders.
  if (owner.kind === "track") return applyTrackEffects(session, owner.trackId, next);
  return withOwnerEffects(session, owner, next);
}

/** True when moving the effect at `from` to the place `to` leaves every chain
 *  as it is. */
export function moveChangesNothing(from: EffectSlot, to: EffectSlot): boolean {
  return sameOwner(from.owner, to.owner) && (to.index === from.index || to.index === from.index + 1);
}

/** The session with the effect at `from` moved to the place `to`, or copied
 *  there when `copy` is set. `to.index` counts places in the chain before the
 *  move, as the canvas shows them. */
export function moveEffect(session: Session, from: EffectSlot, to: EffectSlot, copy = false): Session {
  const source = ownerEffects(session, from.owner);
  const effect = source[from.index];
  if (!effect) return session;
  if (copy) return insertEffects(session, to, [structuredClone(effect)]);
  if (moveChangesNothing(from, to)) return session;
  if (sameOwner(from.owner, to.owner)) {
    const rest = source.filter((_, i) => i !== from.index);
    const at = to.index > from.index ? to.index - 1 : to.index;
    return withOwnerEffects(session, from.owner, [...rest.slice(0, at), effect, ...rest.slice(at)]);
  }
  return insertEffects(removeEffect(session, from.owner, from.index), to, [effect]);
}

/** The session with track `targetId` ducked while track `triggerId` plays,
 *  as "Duck when another track plays…" makes it. */
export function addTrackDuck(session: Session, triggerId: number, targetId: number): Session {
  const trigger = session.tracks.find((t) => t.id === triggerId);
  const target = session.tracks.find((t) => t.id === targetId);
  if (!trigger || !target || trigger.id === target.id) return session;
  return { ...session, ducks: withTrackDuck(session.ducks ?? [], target, trigger) };
}

/** The session with one more, empty bus. */
export function addBus(session: Session): Session {
  return { ...session, buses: [...(session.buses ?? []), newBus(session.buses ?? [])] };
}

/** The session with a track's send set to `gainDb`. An edited send is written
 *  from its fields from then on, as the mixer's send field does. */
export function setSendLevel(session: Session, trackId: number, sendIndex: number, gainDb: number): Session {
  return {
    ...session,
    tracks: session.tracks.map((t) => (t.id === trackId && t.sends?.[sendIndex]
      ? { ...t, sends: t.sends.map((send, i) => (i === sendIndex ? { ...send, gain_db: gainDb, modified: true } : send)) }
      : t)),
  };
}

/** The session without one of a track's sends. */
export function removeSend(session: Session, trackId: number, sendIndex: number): Session {
  return {
    ...session,
    tracks: session.tracks.map((t) => (t.id === trackId && t.sends?.[sendIndex]
      ? { ...t, sends: t.sends.filter((_, i) => i !== sendIndex) }
      : t)),
  };
}
