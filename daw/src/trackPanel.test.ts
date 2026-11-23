import { describe, expect, it } from "vitest";
import { createDefaultEffect } from "./effects";
import { readSoundExpressionEffects, writeSoundExpressionEffects } from "./soundExpressionEffects";
import {
  MULTI_SOUND_REFUSAL,
  SOUND_CAPTION,
  planBypass,
  planInsert,
  planMove,
  planParam,
  planRemove,
  planReset,
  trackPanelView,
  type PanelContext,
  type PanelEdit,
  type PanelSound,
  type PanelSubject,
} from "./trackPanel";
import type { EffectSpec, Session, Track } from "./types";

const SOURCE = "saw(@pitch) -> adsr(0.01, 0.1, 0.8, 0.2)";
const withSoundFx = (...kinds: string[]) => writeSoundExpressionEffects(SOURCE, kinds.map(createDefaultEffect));
const fx = (kind: string, extra: Partial<EffectSpec> = {}): EffectSpec => ({ ...createDefaultEffect(kind), enabled: true, ...extra });
const track = (id: number, name: string, extra: Partial<Track> = {}): Track => ({ id, name, instrument: SOURCE, clips: [], ...extra });
const kinds = (effects: readonly EffectSpec[] | undefined) => (effects ?? []).map((e) => e.kind);
const TRACK: PanelSubject = { kind: "track", trackId: 1 };

function session(lead: Partial<Track> = {}): Session {
  return {
    bpm: 120, time_signature: [4, 4],
    tracks: [track(1, "Lead", { effects: [fx("lpf"), fx("compress")], ...lead }), track(2, "Pad")],
    buses: [{ id: 1, name: "verb", inputs: [], effects: [fx("reverb")] }],
    master_effects: [fx("limit")],
  };
}

/** The track's own sound, as the panel receives it. */
const soundOf = (s: Session, id = 1): PanelSound => ({ name: "Lead", expression: s.tracks.find((t) => t.id === id)!.instrument });
const ctxOf = (s: Session, subject: PanelSubject = TRACK, sound: PanelSound | undefined = soundOf(s)): PanelContext => ({ session: s, subject, sound });

function applied(ctx: PanelContext, edit: PanelEdit): Session {
  if (edit.kind !== "session") throw new Error(`expected a session edit, got ${edit.kind}`);
  return edit.update(ctx.session);
}

describe("the effect list of a track", () => {
  it("lists the sound's effects first and the track's after them, under two captions", () => {
    const s = session({ instrument: withSoundFx("reverb") });
    const view = trackPanelView(s, TRACK, soundOf(s));
    expect(view.parts).toEqual(["sound", "effects", "output"]);
    expect(view.soundRows.map((row) => row.label)).toEqual(["Reverb"]);
    expect(view.ownRows.map((row) => row.effect.kind)).toEqual(["lpf", "compress"]);
    expect(view.soundCaption).toBe(SOUND_CAPTION);
    expect(view.ownCaption).toBe("On this track");
  });

  it("shows one plain list when the sound has no effects, and offers a box below it to drop into the sound", () => {
    const s = session();
    expect(trackPanelView(s, TRACK, soundOf(s)).soundCaption).toBeNull();
    expect(trackPanelView(s, TRACK, soundOf(s)).ownCaption).toBeNull();
    expect(trackPanelView(s, TRACK, soundOf(s)).soundDropBox).toBe(true);
    expect(trackPanelView(s, { kind: "master" }, undefined).soundDropBox).toBe(false);
  });

  it("gives each row its telling values", () => {
    const s = session();
    const [lpf, compress] = trackPanelView(s, TRACK, soundOf(s)).ownRows;
    expect(lpf!.summary).toBe("2 kHz · resonance 0.4");
    expect(compress!.summary).toMatch(/^−\d+(\.\d)? dB · \d+(\.\d)?:1$/);
  });

  it("has no switch for an effect inside the sound, and draws its curves on the track", () => {
    const s = session({ instrument: withSoundFx("reverb") });
    const view = trackPanelView(s, TRACK, soundOf(s));
    expect(view.soundRows[0]).toMatchObject({ canSwitch: false, canAutomate: true, on: true });
    expect(view.ownRows[0]).toMatchObject({ canSwitch: true, canAutomate: true });
  });

  it("offers each row the move into the other group", () => {
    const s = session({ instrument: withSoundFx("reverb") });
    const view = trackPanelView(s, TRACK, soundOf(s));
    expect(view.soundRows[0]!.crossMove).toMatchObject({ label: "Move onto this track", refusal: null });
    expect(view.ownRows[0]!.crossMove).toMatchObject({ label: "Move into the sound", refusal: null, to: { group: "sound", index: 1 } });
  });

  it("says why a switched-off effect cannot move into the sound", () => {
    const s = session({ effects: [fx("lpf", { enabled: false })] });
    expect(trackPanelView(s, TRACK, soundOf(s)).ownRows[0]!.crossMove!.refusal).toBe("It is switched off. Every effect in a sound plays.");
  });

  it("shows a shared chain with the number of tracks that use it", () => {
    const shared = [fx("lpf")];
    const s: Session = { ...session({ effect_chain_id: 7, effects: shared }), effect_chains: [{ id: 7, effects: shared }] };
    s.tracks[1] = { ...s.tracks[1]!, effect_chain_id: 7, effects: shared };
    const view = trackPanelView(s, TRACK, soundOf(s));
    expect(view.sharedChain).toEqual({ count: 2 });
    expect(view.canShareChain).toBe(false);
    expect(trackPanelView(session(), TRACK, soundOf(session())).canShareChain).toBe(true);
  });
});

describe("the effect list of a bus, the master and a sound alone", () => {
  it("shows a bus without a sound part, captions, curves or a bypass", () => {
    const view = trackPanelView(session(), { kind: "bus", busId: 1 }, undefined);
    expect(view.parts).toEqual(["effects", "output"]);
    expect(view.soundRows).toEqual([]);
    expect(view.ownRows.map((row) => row.effect.kind)).toEqual(["reverb"]);
    expect(view.ownRows[0]).toMatchObject({ canAutomate: false, crossMove: undefined });
    expect(view.soundCaption).toBeNull();
    expect(view.canBypass).toBe(false);
  });

  it("shows the master's effects with curves and a bypass", () => {
    const view = trackPanelView({ ...session(), master_fx_bypass: true }, { kind: "master" }, undefined);
    expect(view.parts).toEqual(["effects", "output"]);
    expect(view.ownRows[0]).toMatchObject({ canAutomate: true });
    expect(view.soundCaption).toBeNull();
    expect(view.bypassed).toBe(true);
  });

  it("adds to the sound itself when the sound has no track in this song", () => {
    const sound = { name: "Keys", expression: withSoundFx("chorus"), usageCount: 3 };
    const view = trackPanelView(session(), { kind: "sound" }, sound);
    expect(view.parts).toEqual(["sound", "effects"]);
    expect(view.soundRows.map((row) => row.effect.kind)).toEqual(["chorus"]);
    expect(view.soundRows[0]!.crossMove).toBeUndefined();
    expect(view.addGroup).toBe("sound");
  });
});

describe("moving a row", () => {
  it("moves a track effect into the sound, after the sound's own effects", () => {
    const s = session({ instrument: withSoundFx("reverb") });
    const ctx = ctxOf(s);
    const next = applied(ctx, planMove(ctx, { group: "own", index: 0 }, { group: "sound", index: 1 }));
    expect(kinds(next.tracks[0]!.effects)).toEqual(["compress"]);
    expect(kinds(readSoundExpressionEffects(next.tracks[0]!.instrument).effects)).toEqual(["reverb", "lpf"]);
  });

  it("moves a sound effect onto the track, before the track's first effect", () => {
    const s = session({ instrument: withSoundFx("reverb") });
    const ctx = ctxOf(s);
    const next = applied(ctx, planMove(ctx, { group: "sound", index: 0 }, { group: "own", index: 0 }));
    expect(kinds(next.tracks[0]!.effects)).toEqual(["reverb", "lpf", "compress"]);
    expect(readSoundExpressionEffects(next.tracks[0]!.instrument).effects).toEqual([]);
  });

  it("refuses to move a switched-off effect into the sound, and says why", () => {
    const s = session({ effects: [fx("lpf", { enabled: false })] });
    const ctx = ctxOf(s);
    expect(planMove(ctx, { group: "own", index: 0 }, { group: "sound", index: 0 }))
      .toEqual({ kind: "refused", reason: "It is switched off. Every effect in a sound plays." });
  });

  it("refuses a move between the sound and the track when the track plays more than one sound", () => {
    const s: Session = {
      ...session(),
      instruments: [
        { id: 1, name: "Keys", expression: withSoundFx("chorus"), kind: "melodic" },
        { id: 2, name: "Bass", expression: SOURCE, kind: "melodic" },
      ],
      patterns: [{ id: 1, notes: [], length_beats: 4, instrument_id: 1 }, { id: 2, notes: [], length_beats: 4, instrument_id: 2 }],
    };
    s.tracks[0] = { ...s.tracks[0]!, clips: [
      { id: 1, start_bars: 0, length_bars: 1, notes: [], pattern_id: 1 },
      { id: 2, start_bars: 1, length_bars: 1, notes: [], pattern_id: 2 },
    ] };
    const ctx = ctxOf(s, TRACK, { name: "Keys", expression: withSoundFx("chorus"), usageCount: 1 });
    expect(planMove(ctx, { group: "sound", index: 0 }, { group: "own", index: 0 })).toEqual({ kind: "refused", reason: MULTI_SOUND_REFUSAL });
    expect(trackPanelView(s, TRACK, ctx.sound).ownRows[0]!.crossMove!.refusal).toBe(MULTI_SOUND_REFUSAL);
  });

  it("reorders the sound's effects by writing the sound", () => {
    const s = session({ instrument: withSoundFx("reverb", "chorus") });
    const edit = planMove(ctxOf(s), { group: "sound", index: 1 }, { group: "sound", index: 0 });
    expect(edit.kind).toBe("sound");
    expect(kinds(readSoundExpressionEffects((edit as { expression: string }).expression).effects)).toEqual(["chorus", "reverb"]);
  });

  it("reorders the track's effects", () => {
    const ctx = ctxOf(session());
    expect(kinds(applied(ctx, planMove(ctx, { group: "own", index: 0 }, { group: "own", index: 2 })).tracks[0]!.effects)).toEqual(["compress", "lpf"]);
  });

  it("changes nothing when a row is dropped on its own place", () => {
    const ctx = ctxOf(session());
    expect(planMove(ctx, { group: "own", index: 0 }, { group: "own", index: 1 })).toEqual({ kind: "none" });
  });
});

describe("editing a row", () => {
  it("writes a value of a sound effect into the sound, and of a track effect into the track", () => {
    const s = session({ instrument: withSoundFx("reverb") });
    const ctx = ctxOf(s);
    const sound = planParam(ctx, { group: "sound", index: 0 }, 0, 0.9);
    expect(readSoundExpressionEffects((sound as { expression: string }).expression).effects[0]!.params[0]).toBe(0.9);
    expect(applied(ctx, planParam(ctx, { group: "own", index: 0 }, 0, 380)).tracks[0]!.effects![0]!.params[0]).toBe(380);
  });

  it("removes and resets a row in its own group", () => {
    const s = session({ effects: [fx("lpf", { params: [380, 0.1, 12] })] });
    const ctx = ctxOf(s);
    expect(applied(ctx, planReset(ctx, { group: "own", index: 0 })).tracks[0]!.effects![0]!.params).toEqual(createDefaultEffect("lpf").params);
    expect(applied(ctx, planRemove(ctx, { group: "own", index: 0 })).tracks[0]!.effects).toEqual([]);
  });

  it("refuses to drop a multiband compressor into a sound alone", () => {
    const ctx = ctxOf(session(), { kind: "sound" }, { name: "Keys", expression: SOURCE });
    expect(planInsert(ctx, { group: "sound", index: 0 }, [createDefaultEffect("multiband")]).kind).toBe("refused");
  });

  it("bypasses the whole list of a track and of the master", () => {
    const ctx = ctxOf(session());
    expect(applied(ctx, planBypass(ctx, true)).tracks[0]!.fx_bypass).toBe(true);
    const master = ctxOf(session(), { kind: "master" }, undefined);
    expect(applied(master, planBypass(master, true)).master_fx_bypass).toBe(true);
  });
});
