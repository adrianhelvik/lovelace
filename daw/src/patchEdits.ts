// Edits the patch canvas makes, as pure functions from a session to the next
// session. Each one goes through the same model functions the effect rack,
// the mixer and the routing panel use, so every view stays one model.

import { newBus, renameBus, routeTrackToBus, routeTrackToMaster, withBusEffects } from "./busRouting";
import { effectDef, fitsParamCount, replacedEffect, withEffectParam } from "./effects";
import { instrumentInput } from "./instrumentInput";
import { editableTrackSound, ownerEffects, sameOwner, type EffectOwner, type EffectSlot } from "./patchGraph";
import { assignPhraseInstrument, createOrReuseInstrument, createPrivateInstrumentVariation, updateInstrumentDefinition } from "./phraseWorkspace";
import { appendInstrumentTrack } from "./sessionCreate";
import { applyTrackEffects, replaceTrackEffectChain } from "./sessionEdit";
import { writeSoundExpressionEffects } from "./soundExpressionEffects";
import { withTrackDuck } from "./trackDucks";
import { newTrackName } from "./trackNames";
import type { EffectSpec, Modulator, Session } from "./types";
import { omit } from "./omit";

export { renameBus, routeTrackToBus, routeTrackToMaster };

/** The session with `owner` playing `effects`. A track goes through the
 *  effect rack's chain edit, a bus through the bus rack's. */
export function withOwnerEffects(session: Session, owner: EffectOwner, effects: EffectSpec[]): Session {
  switch (owner.kind) {
    case "sound": {
      const sound = editableTrackSound(session, owner.trackId);
      if (!sound) return session;
      return withTrackSoundExpression(session, owner.trackId, writeSoundExpressionEffects(sound.expression!, effects));
    }
    case "track": return replaceTrackEffectChain(session, owner.trackId, effects);
    case "bus": return withBusEffects(session, owner.busId, effects);
    case "master": return { ...session, master_effects: effects };
  }
}

/** The session with a track's one sound playing `expression`. A shared sound
 *  changes everywhere it plays, as the sound editor changes it. A sound of the
 *  track alone changes on the track. */
export function withTrackSoundExpression(session: Session, trackId: number, expression: string): Session {
  const sound = editableTrackSound(session, trackId);
  if (!sound || sound.expression === expression) return session;
  if (sound.instrumentId != null) return updateInstrumentDefinition(session, sound.instrumentId, { expression });
  return { ...session, tracks: session.tracks.map((t) => (t.id === trackId ? { ...t, instrument: expression } : t)) };
}

/** Why `effect` cannot become part of a sound, or null when it can. A sound
 *  writes each effect as a call with plain numbers, and every effect in it
 *  plays. */
export function soundRefusal(effect: EffectSpec): string | null {
  const def = effectDef(effect.kind);
  if (!def) return "A sound can only hold effects from the catalog.";
  const curve = Object.entries(effect.param_automation ?? {}).find(([, points]) => points.length >= 2);
  if (curve) return `A curve moves its ${def.params[Number(curve[0])]?.name ?? "value"}. A sound cannot hold a curve.`;
  const moved = effect.modulators?.find((m) => m.targets.length > 0)?.targets[0];
  if (moved) return `A modulator moves its ${def.params[moved.param]?.name ?? "value"}. A sound cannot hold a modulator.`;
  if (effect.enabled === false) return "It is switched off. Every effect in a sound plays.";
  if (effect.kind === "multiband") return "A sound cannot hold a multiband compressor. Put it on the track or the master.";
  if (!fitsParamCount(def, effect.params.length)) return `It sets ${effect.params.length} of its ${def.params.length} settings. A sound writes all of them.`;
  if (!effect.params.every(Number.isFinite)) return "A sound can only hold settings that are plain numbers.";
  return null;
}

/** Why `effects` cannot go in at `slot`, or null when they can. */
export function insertRefusal(session: Session, slot: EffectSlot, effects: EffectSpec[]): string | null {
  if (slot.owner.kind !== "sound") return null;
  if (!editableTrackSound(session, slot.owner.trackId)) return "This track plays more than one sound.";
  for (const effect of effects) {
    const reason = soundRefusal(effect);
    if (reason) return reason;
  }
  return null;
}

/** Why the effect at `from` cannot move or be copied to `to`, or null when it
 *  can. */
export function moveRefusal(session: Session, from: EffectSlot, to: EffectSlot): string | null {
  const effect = ownerEffects(session, from.owner)[from.index];
  if (!effect) return "The effect is gone.";
  return sameOwner(from.owner, to.owner) ? null : insertRefusal(session, to, [effect]);
}

/** The session with `effects` put in at `slot`. */
export function insertEffects(session: Session, slot: EffectSlot, effects: EffectSpec[]): Session {
  if (insertRefusal(session, slot, effects)) return session;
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

/** The session with the effect at `index` switched on or off. A sound's own
 *  effect always plays, so it has no switch. */
export function setEffectEnabled(session: Session, owner: EffectOwner, index: number, enabled: boolean): Session {
  if (owner.kind === "sound") return session;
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
  const next = chain.map((fx, i) => (i === index ? withEffectParam(fx, param, value) : fx));
  // A setting is not a change of chain shape. A track keeps its macros and
  // its automation view, as with the rack's sliders.
  if (owner.kind === "track") return applyTrackEffects(session, owner.trackId, next);
  return withOwnerEffects(session, owner, next);
}

/** The session with the modulators of one effect set to `modulators`. An
 *  empty list takes them all away. */
export function setEffectModulators(session: Session, owner: EffectOwner, index: number, modulators: Modulator[]): Session {
  const chain = ownerEffects(session, owner);
  if (!chain[index] || owner.kind === "sound") return session;
  const next = chain.map((fx, i) => {
    if (i !== index) return fx;
    const rest = omit(fx, "modulators");
    return modulators.length > 0 ? { ...rest, modulators } : rest;
  });
  // As for a value: a track keeps its macros and its automation view.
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
  if (moveRefusal(session, from, to)) return session;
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

/** A sound from the Sounds browser or the project: a shared sound by its id,
 *  or a preset by its expression and name. */
export interface DroppedSound { instrumentId?: number; expression?: string; name?: string }

/** The shared sound `sound` stands for, made from the preset when the project
 *  has none with the same expression yet. */
function resolveSound(session: Session, sound: DroppedSound): { session: Session; instrumentId: number; expression: string } | null {
  if (sound.instrumentId != null) {
    const found = session.instruments?.find((i) => i.id === sound.instrumentId);
    return found ? { session, instrumentId: found.id, expression: found.expression } : null;
  }
  if (!sound.expression) return null;
  const made = createOrReuseInstrument(session, instrumentInput(sound.expression, sound.name));
  return { session: made.session, instrumentId: made.instrumentId, expression: sound.expression };
}

/** The session with track `trackId` playing `sound` instead of what it plays.
 *  Each of the track's phrases gets the sound, as a drop on a track header
 *  gives it. The sound the track played before stays as it is for every other
 *  phrase that plays it. A locked track and a phrase of audio keep theirs. */
export function replaceTrackSound(session: Session, trackId: number, sound: DroppedSound): Session {
  const track = session.tracks.find((t) => t.id === trackId);
  if (!track || track.locked || track.is_group) return session;
  const resolved = resolveSound(session, sound);
  if (!resolved) return session;
  let next = resolved.session;
  const phraseIds = new Set(track.clips.flatMap((clip) => (clip.pattern_id == null || clip.audio != null ? [] : [clip.pattern_id])));
  for (const phraseId of phraseIds) next = assignPhraseInstrument(next, phraseId, resolved.instrumentId).session;
  return { ...next, tracks: next.tracks.map((t) => (t.id === trackId ? { ...t, instrument: resolved.expression } : t)) };
}

/** True when a drop of a sound can replace the sound of track `trackId`. */
export function takesSound(session: Session, trackId: number): boolean {
  const track = session.tracks.find((t) => t.id === trackId);
  if (!track || track.locked || track.is_group) return false;
  return track.clips.length === 0 || track.clips.some((clip) => clip.audio == null
    && session.patterns?.find((p) => p.id === clip.pattern_id)?.audio == null);
}

/** The session with one more track that plays `sound`, as "Add sound"
 *  makes it: one empty clip at the start of the song. */
export function addTrackWithSound(session: Session, sound: DroppedSound): Session {
  const resolved = resolveSound(session, sound);
  if (!resolved) return session;
  const name = sound.name ?? resolved.session.instruments?.find((i) => i.id === resolved.instrumentId)?.name;
  const drums = resolved.expression.trimStart().startsWith("drum_kit(");
  const added = appendInstrumentTrack(resolved.session, resolved.expression, {
    name: name ? newTrackName(resolved.session.tracks, name) : undefined,
    drumView: drums, icon: drums ? "🥁" : undefined,
  });
  return added.session;
}

/** The session with track `trackId` playing a private copy of its shared
 *  sound, so an edit there leaves the other phrases as they are. The copy is
 *  made as "Make a private copy" makes it, and every phrase of the track gets
 *  it. */
export function makeTrackSoundPrivate(session: Session, trackId: number): Session {
  const track = session.tracks.find((t) => t.id === trackId);
  const sound = editableTrackSound(session, trackId);
  if (!track || sound?.instrumentId == null) return session;
  const phraseIds = [...new Set(track.clips.flatMap((clip) => (clip.pattern_id == null ? [] : [clip.pattern_id])))]
    .filter((id) => session.patterns?.find((p) => p.id === id)?.instrument_id === sound.instrumentId);
  const [first, ...rest] = phraseIds;
  if (first == null) return session;
  const copy = createPrivateInstrumentVariation(session, first);
  if (copy.instrumentId == null) return session;
  let next = copy.session;
  for (const phraseId of rest) next = assignPhraseInstrument(next, phraseId, copy.instrumentId).session;
  return next;
}
