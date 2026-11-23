// What the Track panel shows, read from the session alone.
//
// The panel shows one owner of sound in signal order: the sound, its
// effects, then the output. A track has all three parts. A bus and the
// master have no sound. A sound opened without a track in this song has no
// output.
//
// The effects form one list. Effects inside the sound come first, then the
// effects of the track, bus or master. A row knows its group and its place
// in that group, and every edit of a row goes through the edits the patch
// canvas uses, so every view stays one model.

import { createDefaultEffect, effectDef, effectLabel, replacedEffect, withEffectParam } from "./effects";
import { editableTrackSound, effectSummary, ownerEffects, type EffectOwner, type EffectSlot } from "./patchGraph";
import { insertEffects, moveEffect, moveRefusal, removeEffect, replaceEffect, setEffectEnabled, setEffectModulators, setEffectParam, soundRefusal, withOwnerEffects } from "./patchEdits";
import { readSoundExpressionEffects, writeSoundExpressionEffects } from "./soundExpressionEffects";
import type { EffectSpec, Modulator, Session } from "./types";

/** Whose sound and effects the panel shows. `sound` is a shared sound that
 *  no track in this song was opened with, such as one picked in the Sounds
 *  browser. */
export type PanelSubject =
  | { kind: "track"; trackId: number }
  | { kind: "bus"; busId: number }
  | { kind: "master" }
  | { kind: "sound" };

export type PanelPart = "sound" | "effects" | "output";

/** A request to show a part of the Track panel. Each new `seq` opens the
 *  part and scrolls to it. With `effectRow`, the effects part also opens
 *  that row and puts focus on it, or on its control with the accessible
 *  name `control`. */
export interface PanelFocus {
  part: PanelPart;
  seq: number;
  effectRow?: "first" | "last";
  control?: string;
}

/** The sound the Sound part edits. `usageCount` is the number of phrases
 *  that play a shared sound. It is absent for a sound of one track. */
export interface PanelSound { name: string; expression: string; usageCount?: number }

/** The two groups of the effect list: the effects inside the sound, and the
 *  effects of the track, bus or master. */
export type RowGroup = "sound" | "own";

/** A place in the list: before the row at `index` of `group`, or at the end
 *  of the group when `index` is its length. */
export interface RowPlace { group: RowGroup; index: number }

export interface PanelRow {
  /** Stable while the list keeps its shape, such as "own:2". */
  key: string;
  group: RowGroup;
  index: number;
  effect: EffectSpec;
  label: string;
  /** The one or two values that say most about the effect: "380 Hz",
   *  "−16 dB · 3:1". */
  summary: string;
  /** False when the effect is switched off. */
  on: boolean;
  /** An effect inside a sound always plays, so it has no switch. */
  canSwitch: boolean;
  /** An effect inside a sound and an effect on a bus have no curves. */
  canAutomate: boolean;
  /** The move into the other group, for the row's menu. */
  crossMove?: { label: string; to: RowPlace; refusal: string | null };
}

export interface TrackPanelView {
  parts: PanelPart[];
  soundRows: PanelRow[];
  ownRows: PanelRow[];
  /** The captions above the two groups. Both are null on a simple track, so
   *  that it shows one plain list. */
  soundCaption: string | null;
  ownCaption: string | null;
  /** The chain the track shares with other tracks. */
  sharedChain: { count: number } | null;
  /** True when the whole list is bypassed. */
  bypassed: boolean;
  canBypass: boolean;
  canShareChain: boolean;
  /** Where "+ Add effect" puts a new effect. */
  addGroup: RowGroup;
  /** True when a dragged row can go into a sound that has no effects yet.
   *  The panel then shows a box below the list to drop it on, so that the
   *  rows above stay where they are. */
  soundDropBox: boolean;
}

export const SOUND_CAPTION = "In the sound · goes wherever it plays";
export const MULTI_SOUND_REFUSAL = "This track plays more than one sound.";

function ownCaptionFor(subject: PanelSubject): string {
  if (subject.kind === "bus") return "On this bus";
  if (subject.kind === "master") return "On the master";
  return "On this track";
}

/** The owner of the subject's own effects. A sound alone has none. */
export function ownOwner(subject: PanelSubject): EffectOwner | null {
  switch (subject.kind) {
    case "track": return { kind: "track", trackId: subject.trackId };
    case "bus": return { kind: "bus", busId: subject.busId };
    case "master": return { kind: "master" };
    case "sound": return null;
  }
}

/** True when the panel's sound is the one sound the track plays. Only then
 *  can an effect move between the sound and the track. */
export function soundIsTrackSound(session: Session, subject: PanelSubject, sound: PanelSound | undefined): boolean {
  if (subject.kind !== "track" || !sound) return false;
  return editableTrackSound(session, subject.trackId)?.expression === sound.expression;
}

export function panelParts(subject: PanelSubject): PanelPart[] {
  switch (subject.kind) {
    case "track": return ["sound", "effects", "output"];
    case "sound": return ["sound", "effects"];
    default: return ["effects", "output"];
  }
}

/** The subject's own effects. */
export function ownEffects(session: Session, subject: PanelSubject): EffectSpec[] {
  const owner = ownOwner(subject);
  return owner ? ownerEffects(session, owner) : [];
}

export function soundEffects(sound: PanelSound | undefined): EffectSpec[] {
  return sound ? readSoundExpressionEffects(sound.expression).effects : [];
}

/** What the panel shows for `subject`. */
export function trackPanelView(session: Session, subject: PanelSubject, sound: PanelSound | undefined): TrackPanelView {
  const track = subject.kind === "track" ? session.tracks.find((t) => t.id === subject.trackId) : undefined;
  const linked = soundIsTrackSound(session, subject, sound);
  const inSound = soundEffects(subject.kind === "bus" || subject.kind === "master" ? undefined : sound);
  const own = ownEffects(session, subject);
  const bypassed = subject.kind === "track" ? !!track?.fx_bypass : subject.kind === "master" ? !!session.master_fx_bypass : false;

  const soundRows = inSound.map((effect, index): PanelRow => ({
    key: `sound:${index}`, group: "sound", index, effect,
    label: effectLabel(effect.kind), summary: effectSummary(effect),
    on: true, canSwitch: false, canAutomate: subject.kind === "track" && linked,
    crossMove: subject.kind === "track" ? {
      label: "Move onto this track",
      to: { group: "own", index: 0 },
      refusal: linked ? null : MULTI_SOUND_REFUSAL,
    } : undefined,
  }));
  const ownRows = own.map((effect, index): PanelRow => ({
    key: `own:${index}`, group: "own", index, effect,
    label: effectLabel(effect.kind), summary: effectSummary(effect),
    on: effect.enabled !== false, canSwitch: true,
    canAutomate: subject.kind === "track" || subject.kind === "master",
    crossMove: subject.kind === "track" && sound ? {
      label: "Move into the sound",
      to: { group: "sound", index: inSound.length },
      refusal: linked ? soundRefusal(effect) : MULTI_SOUND_REFUSAL,
    } : undefined,
  }));

  const showCaptions = (subject.kind === "track" || subject.kind === "sound") && soundRows.length > 0;
  const chainId = track?.effect_chain_id;
  const chainCount = chainId == null ? 0 : session.tracks.filter((t) => t.effect_chain_id === chainId).length;
  return {
    parts: panelParts(subject),
    soundRows, ownRows,
    soundCaption: showCaptions ? SOUND_CAPTION : null,
    ownCaption: showCaptions && subject.kind === "track" ? ownCaptionFor(subject) : null,
    sharedChain: chainCount > 1 ? { count: chainCount } : null,
    bypassed,
    canBypass: subject.kind === "track" || subject.kind === "master",
    canShareChain: subject.kind === "track" && chainCount <= 1 && own.length > 0,
    addGroup: subject.kind === "sound" ? "sound" : "own",
    soundDropBox: subject.kind === "track" && !!sound && soundRows.length === 0,
  };
}

// ── Edits ───────────────────────────────────────────────────────────────

/** One edit of the panel. An edit of the sound alone writes its expression,
 *  since the sound may be shared by phrases on other tracks. An edit that
 *  touches the track, bus or master changes the session. */
export type PanelEdit =
  | { kind: "session"; update: (session: Session) => Session }
  | { kind: "sound"; expression: string }
  | { kind: "refused"; reason: string }
  | { kind: "none" };

/** Everything an edit needs to know about the panel. */
export interface PanelContext { session: Session; subject: PanelSubject; sound: PanelSound | undefined }

function soundEdit(ctx: PanelContext, change: (effects: EffectSpec[]) => EffectSpec[]): PanelEdit {
  if (!ctx.sound) return { kind: "none" };
  const next = writeSoundExpressionEffects(ctx.sound.expression, change(soundEffects(ctx.sound)));
  return next === ctx.sound.expression ? { kind: "none" } : { kind: "sound", expression: next };
}

function ownEdit(ctx: PanelContext, update: (session: Session, owner: EffectOwner) => Session): PanelEdit {
  const owner = ownOwner(ctx.subject);
  return owner ? { kind: "session", update: (session) => update(session, owner) } : { kind: "none" };
}

const slotOf = (ctx: PanelContext, place: RowPlace): EffectSlot | null => {
  if (place.group === "own") {
    const owner = ownOwner(ctx.subject);
    return owner ? { owner, index: place.index } : null;
  }
  return ctx.subject.kind === "track" ? { owner: { kind: "sound", trackId: ctx.subject.trackId }, index: place.index } : null;
};

/** The edit that moves the row at `from` to the place `to`. `to.index`
 *  counts places in the list before the move, as the panel shows them. */
export function planMove(ctx: PanelContext, from: RowPlace, to: RowPlace): PanelEdit {
  if (from.group === to.group) {
    if (to.index === from.index || to.index === from.index + 1) return { kind: "none" };
    if (from.group === "sound") {
      return soundEdit(ctx, (effects) => {
        const moved = effects[from.index];
        if (!moved) return effects;
        const rest = effects.filter((_, i) => i !== from.index);
        const at = to.index > from.index ? to.index - 1 : to.index;
        return [...rest.slice(0, at), moved, ...rest.slice(at)];
      });
    }
  } else if (!soundIsTrackSound(ctx.session, ctx.subject, ctx.sound)) {
    return { kind: "refused", reason: MULTI_SOUND_REFUSAL };
  }
  const fromSlot = slotOf(ctx, from), toSlot = slotOf(ctx, to);
  if (!fromSlot || !toSlot) return { kind: "none" };
  const reason = moveRefusal(ctx.session, fromSlot, toSlot);
  if (reason) return { kind: "refused", reason };
  return { kind: "session", update: (session) => moveEffect(session, fromSlot, toSlot) };
}

/** The edit that sets one value of the row at `place`. */
export function planParam(ctx: PanelContext, place: RowPlace, param: number, value: number): PanelEdit {
  if (place.group === "sound") {
    return soundEdit(ctx, (effects) => effects.map((fx, i) => (i === place.index ? withEffectParam(fx, param, value) : fx)));
  }
  return ownEdit(ctx, (session, owner) => setEffectParam(session, owner, place.index, param, value));
}

/** The edit that sets the modulators of the row at `place`. An effect
 *  inside the sound takes no modulator: the sound writes plain numbers. */
export function planModulators(ctx: PanelContext, place: RowPlace, modulators: Modulator[]): PanelEdit {
  if (place.group === "sound") return { kind: "none" };
  return ownEdit(ctx, (session, owner) => setEffectModulators(session, owner, place.index, modulators));
}

/** The edit that switches the row at `place` on or off. An effect inside the
 *  sound has no switch. */
export function planEnabled(ctx: PanelContext, place: RowPlace, enabled: boolean): PanelEdit {
  if (place.group === "sound") return { kind: "none" };
  return ownEdit(ctx, (session, owner) => setEffectEnabled(session, owner, place.index, enabled));
}

export function planRemove(ctx: PanelContext, place: RowPlace): PanelEdit {
  if (place.group === "sound") return soundEdit(ctx, (effects) => effects.filter((_, i) => i !== place.index));
  return ownEdit(ctx, (session, owner) => removeEffect(session, owner, place.index));
}

export function planReplace(ctx: PanelContext, place: RowPlace, kind: string): PanelEdit {
  if (place.group === "sound") return soundEdit(ctx, (effects) => effects.map((fx, i) => (i === place.index ? replacedEffect(fx, kind) : fx)));
  return ownEdit(ctx, (session, owner) => replaceEffect(session, owner, place.index, kind));
}

/** The effect with every value back at its default. Its switch and its
 *  curves stay. */
export function resetEffect(effect: EffectSpec): EffectSpec {
  return effectDef(effect.kind) ? { ...effect, params: createDefaultEffect(effect.kind).params } : effect;
}

export function planReset(ctx: PanelContext, place: RowPlace): PanelEdit {
  if (place.group === "sound") return soundEdit(ctx, (effects) => effects.map((fx, i) => (i === place.index ? resetEffect(fx) : fx)));
  return ownEdit(ctx, (session, owner) => withOwnerEffects(session, owner,
    ownerEffects(session, owner).map((fx, i) => (i === place.index ? resetEffect(fx) : fx))));
}

/** The edit that puts `effects` in at `place`, such as a new effect from the
 *  picker or effects dragged in from the browser. */
export function planInsert(ctx: PanelContext, place: RowPlace, effects: EffectSpec[]): PanelEdit {
  if (effects.length === 0) return { kind: "none" };
  if (place.group === "sound") {
    for (const effect of effects) {
      const reason = soundRefusal(effect);
      if (reason) return { kind: "refused", reason };
    }
    return soundEdit(ctx, (current) => [...current.slice(0, place.index), ...effects, ...current.slice(place.index)]);
  }
  const slot = slotOf(ctx, place);
  if (!slot) return { kind: "none" };
  return { kind: "session", update: (session) => insertEffects(session, slot, effects) };
}

/** The edit that switches every one of the subject's own effects on, or
 *  every one off. */
export function planAllEnabled(ctx: PanelContext, enabled: boolean): PanelEdit {
  return ownEdit(ctx, (session, owner) => withOwnerEffects(session, owner,
    ownerEffects(session, owner).map((fx) => ({ ...fx, enabled }))));
}

/** The edit that bypasses the whole list of a track or the master, or plays
 *  it again. Each effect keeps its own switch. */
export function planBypass(ctx: PanelContext, bypass: boolean): PanelEdit {
  const subject = ctx.subject;
  if (subject.kind === "track") {
    return { kind: "session", update: (session) => ({ ...session, tracks: session.tracks.map((t) => (t.id === subject.trackId ? { ...t, fx_bypass: bypass } : t)) }) };
  }
  if (subject.kind === "master") return { kind: "session", update: (session) => ({ ...session, master_fx_bypass: bypass }) };
  return { kind: "none" };
}
