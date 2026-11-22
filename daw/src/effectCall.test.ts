import { describe, expect, it } from "vitest";
import { createDefaultEffect, effectCall, effectDef, effectParamScale, effectsFromDrag, fitsParamCount, parseEffectCall, withEffectParam } from "./effects";
import { readSoundExpressionEffects, writeSoundExpressionEffects } from "./soundExpressionEffects";

describe("effect calls", () => {
  it("writes an effect saved before the named settings exactly as before", () => {
    expect(effectCall({ kind: "lpf", params: [2000, 0.4] })).toBe("lpf(2000, 0.4)");
    expect(effectCall({ kind: "compress", params: [-20, 4, 0.01, 0.1] })).toBe("compress(-20, 4, 0.01, 0.1)");
  });

  it("writes the new settings as named arguments, as the backend does", () => {
    expect(effectCall({ kind: "hpf", params: [180, 0.1, 24] })).toBe("hpf(180, 0.1, slope: 24)");
    expect(effectCall({ kind: "compress", params: [-18, 2, 0.03, 0.2, 0, 6, 1, 100, 1] }))
      .toBe('compress(-18, 2, 0.03, 0.2, 0, knee: 6, detector: "rms", detector_hpf: 100, mix: 1)');
    expect(effectCall({ kind: "gain", params: [-3] })).toBe("fader(-3db)");
  });

  it("reads back every call it writes", () => {
    for (const kind of ["lpf", "hpf", "compress", "limit", "clip", "width", "mono_below", "gain", "delay"]) {
      const effect = createDefaultEffect(kind);
      expect(parseEffectCall(effectCall(effect))).toEqual({ kind, params: effect.params });
    }
  });

  it("writes a band-pass's Q as the number the engine plays, on a log slider from 0.1 to 20", () => {
    expect(effectCall({ kind: "bpf", params: [1000, 0.5] })).toBe("bpf(1000, 0.5)");
    const q = effectDef("bpf")!.params[1]!;
    expect([q.name, q.min, q.max, effectParamScale(q)]).toEqual(["Q", 0.1, 20, "log"]);
  });

  it("writes a delay that follows the tempo with its time in beats, and a free delay in seconds", () => {
    expect(effectCall({ kind: "delay", params: [0.1815, 0.3, 0.22, 0.375] })).toBe("delay(0.375beats, 0.3, 0.22)");
    expect(effectCall({ kind: "delay", params: [0.1, 0.3, 0.22, 1 / 3] })).toBe("delay(0.333333beats, 0.3, 0.22)");
    expect(effectCall({ kind: "delay", params: [0.4, 0.3, 0.22, 0] })).toBe("delay(0.4, 0.3, 0.22)");
    expect(effectCall({ kind: "delay", params: [0.25, 0.3, 0.22] })).toBe("delay(0.25, 0.3, 0.22)");
  });

  it("reads a delay in beats as one that follows the tempo, and a delay in seconds as a free one", () => {
    expect(parseEffectCall("delay(0.375beats, 0.3, 0.22)")).toEqual({ kind: "delay", params: [0.25, 0.3, 0.22, 0.375] });
    expect(parseEffectCall("delay(beat(0.5), 0.3)")).toEqual({ kind: "delay", params: [0.25, 0.3, 0.5, 0.5] });
    expect(parseEffectCall("delay(0.25, 0.3, 0.22)")).toEqual({ kind: "delay", params: [0.25, 0.3, 0.22] });
    expect(parseEffectCall("delay(0.5bars, 0.3, 0.22)")).toBeNull();
  });

  it("starts a new delay following the tempo at 1/8 dotted", () => {
    expect(createDefaultEffect("delay").params[3]).toBe(0.75);
  });

  it("adds a setting to an effect saved before the setting existed", () => {
    const old = { kind: "delay", params: [0.25, 0.3, 0.22] };
    expect(withEffectParam(old, 3, 0.5).params).toEqual([0.25, 0.3, 0.22, 0.5]);
    expect(withEffectParam(old, 4, 1)).toBe(old);
  });

  it("fills a gap before a named setting with its default", () => {
    // The engine plays a left-out resonance as 0, not the 0.4 a new filter starts at.
    expect(parseEffectCall("lpf(800, slope: 48)")).toEqual({ kind: "lpf", params: [800, 0, 48] });
    expect(parseEffectCall('compress(-12, 3, 0.01, 0.1, detector: "rms")')).toEqual({ kind: "compress", params: [-12, 3, 0.01, 0.1, 0, 6, 1] });
  });

  it("accepts the shorter setting lists of older effects", () => {
    expect(fitsParamCount(effectDef("lpf")!, 2)).toBe(true);
    expect(fitsParamCount(effectDef("lpf")!, 1)).toBe(false);
    expect(fitsParamCount(effectDef("compress")!, 4)).toBe(true);
    const drag = { getData: (type: string) => (type === "application/x-lovelace-effect-chain" ? JSON.stringify([{ kind: "lpf", params: [900, 0.2] }]) : "") };
    expect(effectsFromDrag(drag)).toEqual([{ kind: "lpf", params: [900, 0.2] }]);
  });

  it("keeps a sound's old filter call and adds a new one with its slope", () => {
    const old = "saw(@pitch) -> adsr(0.01, 0.1, 0.8, 0.2) -> lpf(1200, 0.3)";
    expect(readSoundExpressionEffects(old).effects).toEqual([{ kind: "lpf", params: [1200, 0.3] }]);
    const written = writeSoundExpressionEffects(old, [{ kind: "lpf", params: [1200, 0.3] }, { kind: "hpf", params: [60, 0, 24] }]);
    expect(written).toContain("lpf(1200, 0.3) -> hpf(60, 0, slope: 24)");
    expect(readSoundExpressionEffects(written).effects).toEqual([{ kind: "lpf", params: [1200, 0.3] }, { kind: "hpf", params: [60, 0, 24] }]);
  });
});
