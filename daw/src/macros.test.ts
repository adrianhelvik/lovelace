import { describe, expect, it } from "vitest";
import type { EffectSpec, Macro, Track } from "./types";
import {
  applyMacro,
  availableSynthTargets,
  bindMacroCc,
  ccToPosition,
  MacroCcBatch,
  clampMapping,
  macroBoundToCc,
  macroValue,
  mappingParamRange,
  pruneMacrosForEffectRemoval,
  RESERVED_CC,
  resolveMacro,
  unbindMacroCc,
  withMacroCurve,
} from "./macros";

function track(over: Partial<Track> = {}): Track {
  return {
    id: 1,
    name: "t",
    instrument: "saw(@pitch) -> lpf(1000, 0.5) -> adsr(0.01, 0.1, 0.7, 0.2)",
    clips: [],
    ...over,
  };
}

const fx = (kind: string, params: number[]): EffectSpec => ({ kind, params, enabled: true });

describe("macroValue", () => {
  it("interpolates linearly across [min, max]", () => {
    expect(macroValue(0, 200, 8000)).toBe(200);
    expect(macroValue(1, 200, 8000)).toBe(8000);
    expect(macroValue(0.5, 200, 8000)).toBe(4100);
  });

  it("clamps the position to [0, 1]", () => {
    expect(macroValue(-1, 0, 100)).toBe(0);
    expect(macroValue(2, 0, 100)).toBe(100);
  });

  it("supports an inverted mapping (min > max)", () => {
    expect(macroValue(0, 1, 0)).toBe(1);
    expect(macroValue(1, 1, 0)).toBe(0);
  });
});

describe("resolveMacro — effect targets", () => {
  it("writes the resolved value into the mapped effect param", () => {
    const t = track({ effects: [fx("lpf", [2000, 0.4]), fx("reverb", [0.6, 0.5, 0.3])] });
    const macro: Macro = {
      name: "B",
      value: 0,
      mappings: [{ kind: "effect", effect: 0, param: 0, min: 200, max: 8000 }],
    };
    expect(resolveMacro(t, macro, 0.5).effects[0]?.params[0]).toBe(4100);
    expect(resolveMacro(t, macro, 1).effects[0]?.params[0]).toBe(8000);
    // untouched params/effects are preserved
    expect(resolveMacro(t, macro, 0.5).effects[0]?.params[1]).toBe(0.4);
    expect(resolveMacro(t, macro, 0.5).effects[1]?.params).toEqual([0.6, 0.5, 0.3]);
  });

  it("drives multiple targets from one position", () => {
    const t = track({ effects: [fx("lpf", [2000, 0.4]), fx("drive", [0.3])] });
    const macro: Macro = {
      name: "Move",
      value: 0,
      mappings: [
        { kind: "effect", effect: 0, param: 0, min: 500, max: 5000 },
        { kind: "effect", effect: 1, param: 0, min: 0, max: 1 },
      ],
    };
    const out = resolveMacro(t, macro, 0.5);
    expect(out.effects[0]?.params[0]).toBe(2750);
    expect(out.effects[1]?.params[0]).toBe(0.5);
  });

  it("clamps a resolved value into the effect's catalog range", () => {
    // lpf cutoff catalog max is 18000; a mapping asking for more clamps.
    const t = track({ effects: [fx("lpf", [2000, 0.4])] });
    const macro: Macro = {
      name: "B",
      value: 0,
      mappings: [{ kind: "effect", effect: 0, param: 0, min: 0, max: 50000 }],
    };
    expect(resolveMacro(t, macro, 1).effects[0]?.params[0]).toBe(18000);
  });

  it("skips a mapping pointing at a missing effect / param without throwing", () => {
    const t = track({ effects: [fx("lpf", [2000, 0.4])] });
    const macro: Macro = {
      name: "B",
      value: 0,
      mappings: [
        { kind: "effect", effect: 5, param: 0, min: 0, max: 1 },
        { kind: "effect", effect: 0, param: 9, min: 0, max: 1 },
      ],
    };
    expect(() => resolveMacro(t, macro, 1)).not.toThrow();
    expect(resolveMacro(t, macro, 1).effects[0]?.params).toEqual([2000, 0.4]);
  });

  it("does not mutate the input effects", () => {
    const effects = [fx("lpf", [2000, 0.4])];
    const t = track({ effects });
    const macro: Macro = {
      name: "B",
      value: 0,
      mappings: [{ kind: "effect", effect: 0, param: 0, min: 200, max: 8000 }],
    };
    resolveMacro(t, macro, 1);
    expect(effects[0]?.params[0]).toBe(2000);
  });
});

describe("resolveMacro — synth targets", () => {
  it("sweeps the filter cutoff in the instrument string", () => {
    const t = track();
    const macro: Macro = {
      name: "B",
      value: 0,
      mappings: [{ kind: "synth", synthParam: "cutoff", min: 400, max: 12000 }],
    };
    // at position 1 the lpf cutoff becomes 12000
    expect(resolveMacro(t, macro, 1).instrument).toContain("lpf(12000");
  });

  it("sweeps the amp attack (ADSR) in the instrument string", () => {
    const t = track();
    const macro: Macro = {
      name: "Snap",
      value: 0,
      mappings: [{ kind: "synth", synthParam: "attack", min: 0, max: 2 }],
    };
    expect(resolveMacro(t, macro, 0.5).instrument).toContain("adsr(1,");
  });

  it("clamps a synth value to the sculpt param's range", () => {
    const t = track();
    const macro: Macro = {
      name: "Res",
      value: 0,
      mappings: [{ kind: "synth", synthParam: "resonance", min: 0, max: 5 }],
    };
    // resonance clamps to 1
    expect(resolveMacro(t, macro, 1).instrument).toContain("lpf(1000, 1)");
  });
});

describe("applyMacro", () => {
  it("stores the knob position and resolves targets in one call", () => {
    const t = track({
      effects: [fx("lpf", [2000, 0.4])],
      macros: [{ name: "B", value: 0, mappings: [{ kind: "effect", effect: 0, param: 0, min: 200, max: 8000 }] }],
    });
    const next = applyMacro(t, 0, 0.5);
    expect(next.macros![0]?.value).toBe(0.5);
    expect(next.effects![0]?.params[0]).toBe(4100);
  });

  it("is a no-op for an out-of-range macro index", () => {
    const t = track({ macros: [] });
    expect(applyMacro(t, 3, 0.5)).toBe(t);
  });
});

describe("clampMapping", () => {
  it("clamps min/max into the effect param's catalog range", () => {
    const t = track({ effects: [fx("lpf", [2000, 0.4])] });
    const clamped = clampMapping({ kind: "effect", effect: 0, param: 0, min: -100, max: 50000 }, t);
    expect(clamped.min).toBe(20); // lpf cutoff min
    expect(clamped.max).toBe(18000); // lpf cutoff max
  });

  it("clamps a synth mapping into the sculpt param range", () => {
    const t = track();
    const clamped = clampMapping({ kind: "synth", synthParam: "sustain", min: -1, max: 3 }, t);
    expect(clamped.min).toBe(0);
    expect(clamped.max).toBe(1);
  });
});

describe("pruneMacrosForEffectRemoval", () => {
  it("drops mappings pointing at the removed effect and reindexes later ones", () => {
    const macros: Macro[] = [
      {
        name: "B",
        value: 0.5,
        mappings: [
          { kind: "effect", effect: 0, param: 0, min: 0, max: 1 }, // removed
          { kind: "effect", effect: 2, param: 0, min: 0, max: 1 }, // -> 1
          { kind: "synth", synthParam: "cutoff", min: 0, max: 1 }, // untouched
        ],
      },
    ];
    const out = pruneMacrosForEffectRemoval(macros, 0);
    expect(out[0]?.mappings).toHaveLength(2);
    expect(out[0]?.mappings[0]).toMatchObject({ kind: "effect", effect: 1 });
    expect(out[0]?.mappings[1]).toMatchObject({ kind: "synth", synthParam: "cutoff" });
    // name + position preserved
    expect(out[0]?.name).toBe("B");
    expect(out[0]?.value).toBe(0.5);
  });

  it("leaves earlier-indexed effect mappings unchanged", () => {
    const macros: Macro[] = [
      { name: "B", value: 0, mappings: [{ kind: "effect", effect: 0, param: 0, min: 0, max: 1 }] },
    ];
    const out = pruneMacrosForEffectRemoval(macros, 2);
    expect(out[0]?.mappings[0]).toMatchObject({ effect: 0 });
  });
});

describe("availableSynthTargets", () => {
  it("lists only the sculpt params present in the expression", () => {
    const params = availableSynthTargets("saw(@pitch) -> lpf(1000, 0.5)").map((p) => p.param);
    expect(params).toContain("cutoff");
    expect(params).toContain("resonance");
    expect(params).not.toContain("attack"); // no adsr
    expect(params).not.toContain("morph"); // no wavetable
  });

  it("includes envelope + morph when present", () => {
    const params = availableSynthTargets(
      "wavetable(@pitch, 0.3) -> adsr(0.01, 0.1, 0.7, 0.2)",
    ).map((p) => p.param);
    expect(params).toContain("morph");
    expect(params).toContain("attack");
    expect(params).toContain("sustain");
  });
});

// ── MIDI CC learn (sprint 579) ────────────────────────────────────────────────

function macro(over: Partial<Macro> = {}): Macro {
  return { name: "M", value: 0, mappings: [], ...over };
}

describe("ccToPosition", () => {
  it("maps 0/64/127 onto 0..1", () => {
    expect(ccToPosition(0)).toBe(0);
    expect(ccToPosition(127)).toBe(1);
    expect(ccToPosition(64)).toBeCloseTo(64 / 127, 10);
  });
  it("clamps out-of-range values", () => {
    expect(ccToPosition(-5)).toBe(0);
    expect(ccToPosition(999)).toBe(1);
  });
});

describe("macroBoundToCc", () => {
  it("finds the macro bound to a controller, or -1", () => {
    const macros = [macro(), macro({ cc: 74 }), macro({ cc: 71 })];
    expect(macroBoundToCc(macros, 74)).toBe(1);
    expect(macroBoundToCc(macros, 71)).toBe(2);
    expect(macroBoundToCc(macros, 21)).toBe(-1);
  });
});

describe("bindMacroCc", () => {
  it("binds a controller to a macro", () => {
    const out = bindMacroCc([macro(), macro()], 1, 74);
    expect(out[1]?.cc).toBe(74);
    expect(out[0]!.cc).toBeUndefined();
  });

  it("steals the CC from another macro on the same track", () => {
    const out = bindMacroCc([macro({ cc: 74 }), macro()], 1, 74);
    expect(out[0]!.cc).toBeUndefined(); // stolen
    expect(out[1]?.cc).toBe(74);
  });

  it("refuses to bind the reserved sustain controller", () => {
    const macros = [macro()];
    expect(bindMacroCc(macros, 0, RESERVED_CC)).toBe(macros);
    expect(RESERVED_CC).toBe(64);
  });

  it("is a no-op for an out-of-range index", () => {
    const macros = [macro()];
    expect(bindMacroCc(macros, 5, 74)).toBe(macros);
    expect(bindMacroCc(macros, -1, 74)).toBe(macros);
  });

  it("does not mutate its input", () => {
    const macros = [macro()];
    bindMacroCc(macros, 0, 74);
    expect(macros[0]!.cc).toBeUndefined();
  });
});

describe("unbindMacroCc", () => {
  it("clears a binding", () => {
    const out = unbindMacroCc([macro({ cc: 74 })], 0);
    expect(out[0]!.cc).toBeUndefined();
  });
  it("is a no-op when unbound or index out of range", () => {
    const macros = [macro()];
    expect(unbindMacroCc(macros, 0)[0]!.cc).toBeUndefined();
    expect(unbindMacroCc(macros, 9)).toBe(macros);
  });
});

describe("MacroCcBatch", () => {
  it("coalesces a dense stream to the last value per macro", () => {
    const b = new MacroCcBatch();
    b.push(1, 0, 0.1);
    b.push(1, 0, 0.4);
    b.push(1, 0, 0.9); // final for (1,0)
    const out = b.drain();
    expect(out).toHaveLength(1);
    expect(out[0]).toEqual({ trackId: 1, macroIndex: 0, position: 0.9 });
  });

  it("keeps distinct macros separate", () => {
    const b = new MacroCcBatch();
    b.push(1, 0, 0.2);
    b.push(1, 1, 0.7);
    b.push(2, 0, 0.3);
    const out = b.drain();
    expect(out).toHaveLength(3);
    expect(out.find((m) => m.trackId === 1 && m.macroIndex === 1)?.position).toBe(0.7);
  });

  it("empties after draining", () => {
    const b = new MacroCcBatch();
    expect(b.empty).toBe(true);
    b.push(1, 0, 0.5);
    expect(b.empty).toBe(false);
    b.drain();
    expect(b.empty).toBe(true);
    expect(b.drain()).toEqual([]);
  });
});

describe("resolveMacro — targets inside the sound", () => {
  it("turns an effect inside the sound and keeps the sound itself", () => {
    const t = { id: 1, name: "Lead", clips: [], instrument: "saw(@pitch) /* lovelace:sound-effects */ -> lpf(2000, 0.4)" } as unknown as Track;
    const macro: Macro = { name: "Open", value: 0, mappings: [{ kind: "sound", effect: 0, param: 0, min: 200, max: 8000 }] };
    expect(resolveMacro(t, macro, 1).instrument).toBe("saw(@pitch) /* lovelace:sound-effects */ -> lpf(8000, 0.4)");
    expect(resolveMacro(t, macro, 0).instrument).toBe("saw(@pitch) /* lovelace:sound-effects */ -> lpf(200, 0.4)");
    expect(mappingParamRange(macro.mappings[0]!, t)).toEqual({ min: 20, max: 18000 });
  });
});

describe("a macro's curve", () => {
  it("draws the matching curve on each effect target and each target inside the sound", () => {
    const t = track({
      instrument: "saw(@pitch) /* lovelace:sound-effects */ -> lpf(2000, 0.4)",
      effects: [fx("reverb", [0.4, 0.5, 0.3])],
      macros: [{ name: "Open", value: 0, mappings: [
        { kind: "effect", effect: 0, param: 1, min: 0, max: 1 },
        { kind: "sound", effect: 0, param: 0, min: 200, max: 8000 },
      ] }],
    });
    const curve = [{ beat: 0, value: 0 }, { beat: 8, value: 1 }];
    const next = withMacroCurve(t, 0, curve);
    expect(next.automation?.["macro:0"]).toEqual(curve);
    expect(next.effects![0]!.param_automation![1]).toEqual([{ beat: 0, value: 0 }, { beat: 8, value: 1 }]);
    expect(next.instrument).toBe("saw(@pitch) /* lovelace:sound-effects */ -> lpf(line { 0: 200, 8beats: 8000 }, 0.4)");
  });

  it("takes the curves off its targets when the curve is cleared", () => {
    const t = track({
      effects: [fx("reverb", [0.4, 0.5, 0.3])],
      macros: [{ name: "Open", value: 0, mappings: [{ kind: "effect", effect: 0, param: 1, min: 0, max: 1 }] }],
    });
    const drawn = withMacroCurve(t, 0, [{ beat: 0, value: 0 }, { beat: 8, value: 1 }]);
    const cleared = withMacroCurve(drawn, 0, []);
    expect(cleared.automation?.["macro:0"]).toBeUndefined();
    expect(cleared.effects![0]!.param_automation).toBeUndefined();
  });
});
