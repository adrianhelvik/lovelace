import { describe, expect, it } from "vitest";
import {
  addBus,
  addTrackDuck,
  addTrackWithSound,
  insertEffects,
  makeTrackSoundPrivate,
  moveEffect,
  moveRefusal,
  replaceTrackSound,
  removeEffect,
  removeSend,
  renameBus,
  replaceEffect,
  routeTrackToBus,
  routeTrackToMaster,
  setEffectEnabled,
  setEffectParam,
  setSendLevel,
} from "./patchEdits";
import type { EffectOwner } from "./patchGraph";
import type { EffectSpec, Session, Track } from "./types";

const fx = (kind: string, params: number[] = [1]): EffectSpec => ({ kind, params, enabled: true });
const track = (id: number, name: string, extra: Partial<Track> = {}): Track => ({ id, name, instrument: "saw(@pitch)", clips: [], ...extra });
const kinds = (effects: EffectSpec[] | undefined) => (effects ?? []).map((e) => e.kind);
const A: EffectOwner = { kind: "track", trackId: 1 };
const B: EffectOwner = { kind: "track", trackId: 2 };
const BUS: EffectOwner = { kind: "bus", busId: 1 };
const MASTER: EffectOwner = { kind: "master" };

function base(): Session {
  return {
    bpm: 120, time_signature: [4, 4],
    tracks: [
      track(1, "Lead", { effects: [fx("lpf"), fx("drive"), fx("reverb")] }),
      track(2, "Pad", { effects: [fx("chorus")], sends: [{ bus: "verb", gain_db: -6, source: "send(t_2, verb, -6db)" }] }),
    ],
    buses: [
      { id: 1, name: "verb", inputs: [], effects: [fx("reverb")], source: "bus verb { inputs: [] -> reverb(1) }" },
      { id: 2, name: "drums", inputs: [1] },
    ],
    master_mix: [{ bus: "verb", gain_db: -3 }],
    master_effects: [fx("limit")],
    ducks: [{ trigger: "drums", target: "verb", amount_db: -4 }],
  };
}

describe("effect edits", () => {
  it("inserts an effect into a track, a bus and the master at the given place", () => {
    let s = insertEffects(base(), { owner: A, index: 1 }, [fx("eq")]);
    expect(kinds(s.tracks[0]!.effects)).toEqual(["lpf", "eq", "drive", "reverb"]);
    s = insertEffects(s, { owner: BUS, index: 0 }, [fx("hpf")]);
    expect(kinds(s.buses![0]!.effects)).toEqual(["hpf", "reverb"]);
    expect(s.buses![0]!.modified).toBe(true);
    s = insertEffects(s, { owner: MASTER, index: 0 }, [fx("compress")]);
    expect(kinds(s.master_effects)).toEqual(["compress", "limit"]);
  });

  it("reorders within a chain, both forward and back", () => {
    expect(kinds(moveEffect(base(), { owner: A, index: 0 }, { owner: A, index: 3 }).tracks[0]!.effects)).toEqual(["drive", "reverb", "lpf"]);
    expect(kinds(moveEffect(base(), { owner: A, index: 2 }, { owner: A, index: 0 }).tracks[0]!.effects)).toEqual(["reverb", "lpf", "drive"]);
  });

  it("returns the same session when a move lands where the effect already is", () => {
    const s = base();
    expect(moveEffect(s, { owner: A, index: 1 }, { owner: A, index: 1 })).toBe(s);
    expect(moveEffect(s, { owner: A, index: 1 }, { owner: A, index: 2 })).toBe(s);
  });

  it("moves an effect from a track to a bus, so it leaves the track", () => {
    const s = moveEffect(base(), { owner: A, index: 1 }, { owner: BUS, index: 1 });
    expect(kinds(s.tracks[0]!.effects)).toEqual(["lpf", "reverb"]);
    expect(kinds(s.buses![0]!.effects)).toEqual(["reverb", "drive"]);
    expect(s.buses![0]!.modified).toBe(true);
  });

  it("copies an effect to another track and keeps the original", () => {
    const s = moveEffect(base(), { owner: A, index: 0 }, { owner: B, index: 0 }, true);
    expect(kinds(s.tracks[0]!.effects)).toEqual(["lpf", "drive", "reverb"]);
    expect(kinds(s.tracks[1]!.effects)).toEqual(["lpf", "chorus"]);
    expect(s.tracks[1]!.effects![0]).not.toBe(s.tracks[0]!.effects![0]);
  });

  it("drops a macro mapping whose effect moved off the track and shifts the later ones", () => {
    const s0 = base();
    s0.tracks[0]!.macros = [{ name: "M", value: 0, mappings: [
      { kind: "effect", effect: 0, param: 0, min: 0, max: 1 },
      { kind: "effect", effect: 2, param: 0, min: 0, max: 1 },
    ] }];
    const s = moveEffect(s0, { owner: A, index: 0 }, { owner: MASTER, index: 0 });
    expect(s.tracks[0]!.macros![0]!.mappings).toEqual([{ kind: "effect", effect: 1, param: 0, min: 0, max: 1 }]);
  });

  it("removes, switches off, replaces and sets an effect", () => {
    expect(kinds(removeEffect(base(), A, 1).tracks[0]!.effects)).toEqual(["lpf", "reverb"]);
    expect(setEffectEnabled(base(), A, 0, false).tracks[0]!.effects![0]!.enabled).toBe(false);
    const replaced = replaceEffect(base(), A, 0, "hpf").tracks[0]!.effects![0]!;
    expect(replaced.kind).toBe("hpf");
    expect(setEffectParam(base(), BUS, 0, 0, 0.4).buses![0]!.effects![0]!.params).toEqual([0.4]);
  });

  it("keeps a track's macros and automation view when only a setting changes", () => {
    const s0 = base();
    s0.tracks[0]!.automation_view = "fx:0:0";
    expect(setEffectParam(s0, A, 0, 0, 5).tracks[0]!.automation_view).toBe("fx:0:0");
  });

  it("writes into a shared chain and every track that uses it", () => {
    const s0 = base();
    s0.effect_chains = [{ id: 7, effects: [fx("drive")] }];
    s0.tracks[0]!.effect_chain_id = 7;
    s0.tracks[1]!.effect_chain_id = 7;
    const s = insertEffects(s0, { owner: A, index: 1 }, [fx("eq")]);
    expect(kinds(s.effect_chains![0]!.effects)).toEqual(["drive", "eq"]);
    expect(kinds(s.tracks[1]!.effects)).toEqual(["drive", "eq"]);
  });
});

describe("routing edits", () => {
  it("routes a track through one bus and out of every other bus input", () => {
    const s = routeTrackToBus(base(), 1, 1);
    expect(s.buses!.map((b) => b.inputs)).toEqual([[1], []]);
    expect(s.buses!.every((b) => b.modified)).toBe(true);
  });

  it("drops a send to the bus a track now plays through", () => {
    const s = routeTrackToBus(base(), 2, 1);
    expect(s.tracks[1]!.sends).toEqual([]);
    expect(s.buses![0]!.inputs).toEqual([2]);
  });

  it("routes a track back to the master by taking it out of its buses", () => {
    expect(routeTrackToMaster(base(), 1).buses![1]!.inputs).toEqual([]);
    const s = base();
    expect(routeTrackToMaster(s, 2)).toBe(s);
  });

  it("adds a bus with a free name and id", () => {
    expect(addBus(base()).buses![2]).toEqual({ id: 3, name: "Bus3", inputs: [], effects: [], modified: true });
  });

  it("renames a bus and every reference to it", () => {
    const s = renameBus(base(), 1, "space");
    expect(s.buses![0]!.name).toBe("space");
    expect(s.master_mix).toEqual([{ bus: "space", gain_db: -3 }]);
    expect(s.tracks[1]!.sends![0]).toMatchObject({ bus: "space", modified: true });
    expect(s.ducks![0]).toMatchObject({ trigger: "drums", target: "space", modified: true });
  });

  it("refuses a bus name that another bus has", () => {
    const s = base();
    expect(renameBus(s, 1, "drums")).toBe(s);
  });

  it("sets and removes a send", () => {
    expect(setSendLevel(base(), 2, 0, -12).tracks[1]!.sends![0]).toMatchObject({ gain_db: -12, modified: true });
    expect(removeSend(base(), 2, 0).tracks[1]!.sends).toEqual([]);
  });

  it("makes a duck between two tracks once", () => {
    const s = addTrackDuck(base(), 1, 2);
    expect(s.ducks![1]).toMatchObject({ trigger: "t_1", target: "t_2", amount_db: -8 });
    expect(addTrackDuck(s, 1, 2).ducks).toHaveLength(2);
    expect(addTrackDuck(base(), 1, 1).ducks).toHaveLength(1);
  });
});

describe("edits of a track's sound", () => {
  const PAD = "saw(@pitch) -> adsr(0.01, 0.2, 0.5, 0.3) -> chorus(0.3, 5, 0.3)";
  const SOUND: EffectOwner = { kind: "sound", trackId: 1 };
  /** Track 1 and track 2 each play a phrase with the shared sound "Pad". */
  function shared(): Session {
    return {
      bpm: 120, time_signature: [4, 4],
      tracks: [
        track(1, "Pad", { instrument: PAD, effects: [fx("drive", [0.3, 1])], clips: [{ id: 1, start_bars: 0, length_bars: 1, notes: [], pattern_id: 1 }] }),
        track(2, "Keys", { instrument: PAD, clips: [{ id: 2, start_bars: 0, length_bars: 1, notes: [], pattern_id: 2 }] }),
      ],
      patterns: [{ id: 1, notes: [], length_beats: 4, instrument_id: 1 }, { id: 2, notes: [], length_beats: 4, instrument_id: 1 }],
      instruments: [{ id: 1, name: "Pad", expression: PAD, kind: "melodic" }],
    };
  }

  it("gives each phrase of the track the new sound and leaves the old shared sound to the other phrases", () => {
    const next = replaceTrackSound(shared(), 1, { expression: "sine(@pitch)", name: "Sub Sine" });
    expect(next.instruments).toEqual([
      { id: 1, name: "Pad", expression: PAD, kind: "melodic" },
      { id: 2, name: "Sub Sine", expression: "sine(@pitch)", kind: "melodic" },
    ]);
    expect(next.patterns!.map((p) => p.instrument_id)).toEqual([2, 1]);
    expect(next.tracks[0]!.instrument).toBe("sine(@pitch)");
  });

  it("gives the track a sound of its own even when another reads the same, and leaves a locked track as it is", () => {
    const s = shared();
    s.instruments!.push({ id: 7, name: "Sub", expression: "sine(@pitch)", kind: "melodic" });
    const next = replaceTrackSound(s, 1, { expression: "sine(@pitch)", name: "Sub Sine" });
    expect(next.patterns![0]!.instrument_id).not.toBe(7);
    expect(next.instruments!.find((sound) => sound.id === next.patterns![0]!.instrument_id)?.name).toBe("Sub Sine");
    s.tracks[0]!.locked = true;
    expect(replaceTrackSound(s, 1, { expression: "sine(@pitch)" })).toBe(s);
  });

  it("adds a track that plays a dropped sound, named after it", () => {
    const next = addTrackWithSound(shared(), { expression: "sine(@pitch)", name: "Sub Sine" });
    expect(next.tracks[2]).toMatchObject({ id: 3, name: "Sub Sine 1", instrument: "sine(@pitch)" });
    expect(next.tracks[2]!.clips).toHaveLength(1);
  });

  it("writes an edit of the sound's own effects into the shared sound's expression", () => {
    const next = insertEffects(shared(), { owner: SOUND, index: 1 }, [fx("delay", [0.25, 0.3, 0.2])]);
    expect(next.instruments![0]!.expression).toBe("saw(@pitch) -> adsr(0.01, 0.2, 0.5, 0.3) /* lovelace:sound-effects */ -> chorus(0.3, 5, 0.3) -> delay(0.25, 0.3, 0.2)");
  });

  it("moves an effect from the track into its sound and back out", () => {
    const into = moveEffect(shared(), { owner: A, index: 0 }, { owner: SOUND, index: 0 });
    expect(into.instruments![0]!.expression).toBe("saw(@pitch) -> adsr(0.01, 0.2, 0.5, 0.3) /* lovelace:sound-effects */ -> drive(0.3, 1) -> chorus(0.3, 5, 0.3)");
    expect(into.tracks[0]!.effects).toEqual([]);
    const out = moveEffect(into, { owner: SOUND, index: 1 }, { owner: A, index: 0 });
    expect(out.instruments![0]!.expression).toBe("saw(@pitch) -> adsr(0.01, 0.2, 0.5, 0.3) /* lovelace:sound-effects */ -> drive(0.3, 1)");
    expect(out.tracks[0]!.effects).toEqual([{ kind: "chorus", params: [0.3, 5, 0.3] }]);
  });

  it("refuses to put an effect a sound cannot write into the sound", () => {
    const s = shared();
    s.tracks[0]!.effects = [
      { kind: "lpf", params: [1200, 0.4], param_automation: { 0: [{ beat: 0, value: 400 }, { beat: 8, value: 4000 }] } },
      { kind: "drive", params: [0.3, 1], enabled: false },
      { kind: "drive", params: [0.3] },
    ];
    expect(moveRefusal(s, { owner: A, index: 0 }, { owner: SOUND, index: 0 })).toBe("A curve moves its cutoff. A sound cannot hold a curve.");
    expect(moveRefusal(s, { owner: A, index: 1 }, { owner: SOUND, index: 0 })).toBe("It is switched off. Every effect in a sound plays.");
    expect(moveRefusal(s, { owner: A, index: 2 }, { owner: SOUND, index: 0 })).toBe("It sets 1 of its 2 settings. A sound writes all of them.");
    expect(moveEffect(s, { owner: A, index: 0 }, { owner: SOUND, index: 0 })).toBe(s);
    expect(moveRefusal(s, { owner: SOUND, index: 0 }, { owner: A, index: 0 })).toBeNull();
  });

  it("gives a track a private copy of its shared sound, and an edit of the copy leaves the other phrases alone", () => {
    const own = makeTrackSoundPrivate(shared(), 1);
    expect(own.instruments!.map((i) => [i.id, i.name])).toEqual([[1, "Pad"], [2, "Pad variation"]]);
    expect(own.patterns!.map((p) => p.instrument_id)).toEqual([2, 1]);
    const edited = removeEffect(own, SOUND, 0);
    expect(edited.instruments![1]!.expression).toBe("saw(@pitch) -> adsr(0.01, 0.2, 0.5, 0.3)");
    expect(edited.instruments![0]!.expression).toBe(PAD);
  });
});
