import { describe, expect, it } from "vitest";
import { EFFECT_CATALOG, effectCall, parseEffectCall } from "./effects";
import { effectSummary } from "./patchGraph";
import { BANDS, EQUALIZER_KIND, bandParams, bandValues, equalizerSummary } from "./equalizer";
import type { EffectSpec } from "./types";

/** A new EQ with the values `changes` sets, by band name and value. */
function eq(changes: [band: string, value: "freq" | "level" | "shape" | "on", to: number][] = []): EffectSpec {
  const params = BANDS.flatMap((band) => [band.freq, band.level, band.shape, band.on ? 1 : 0]);
  for (const [name, value, to] of changes) params[bandParams(BANDS.findIndex((b) => b.name === name))[value]] = to;
  return { kind: EQUALIZER_KIND, params, enabled: true };
}

describe("the EQ in the effect catalogue", () => {
  it("comes first among the EQs, as EQ", () => {
    const first = EFFECT_CATALOG.find((def) => def.category === "EQ")!;
    expect(first.kind).toBe(EQUALIZER_KIND);
    expect(first.label).toBe("EQ");
  });

  it.each(["eq", "equalizer", "low cut", "high cut"])("is found by %s", (query) => {
    const def = EFFECT_CATALOG.find((d) => d.kind === EQUALIZER_KIND)!;
    const text = [def.kind, def.label, def.description].join(" ").toLowerCase();
    expect(text).toContain(query);
  });

  it("starts flat, with the cuts off and every gain at 0 dB", () => {
    const def = EFFECT_CATALOG.find((d) => d.kind === EQUALIZER_KIND)!;
    expect(def.params).toHaveLength(28);
    const fresh = { kind: EQUALIZER_KIND, params: def.params.map((p) => p.default) };
    BANDS.forEach((band, b) => {
      const values = bandValues(fresh, b);
      expect(values.on).toBe(band.kind !== "low cut" && band.kind !== "high cut");
      if (band.kind !== "low cut" && band.kind !== "high cut") expect(values.level).toBe(0);
    });
    expect(equalizerSummary(fresh)).toBe("Flat");
  });
});

describe("the EQ's .lace call", () => {
  // The same calls the backend's tests expect (daw/src-tauri/src/equalizer.rs).
  it("writes nothing for a flat EQ", () => {
    expect(effectCall(eq())).toBe("equalizer()");
  });

  it("writes a band's frequency and the values that differ", () => {
    const effect = eq([["low_cut", "on", 1], ["bell1", "freq", 350], ["bell1", "level", -3], ["bell1", "shape", 0.8]]);
    expect(effectCall(effect)).toBe("equalizer(low_cut: { freq: 40hz, slope: 24 }, bell1: { freq: 350hz, gain: -3db, q: 0.8 })");
  });

  it("says when a band is off", () => {
    expect(effectCall(eq([["bell2", "on", 0], ["high_cut", "freq", 12000]])))
      .toBe("equalizer(bell2: { freq: 1000hz, on: false }, high_cut: { freq: 12000hz, slope: 24, on: false })");
  });

  it("reads back every value it writes", () => {
    const effect = eq([
      ["low_cut", "on", 1], ["low_cut", "freq", 38.5], ["low_cut", "level", 0.15], ["low_cut", "shape", 48],
      ["low_shelf", "level", 2.5], ["bell3", "on", 0], ["high_shelf", "shape", 0.5], ["high_cut", "freq", 15000],
    ]);
    const call = effectCall(effect);
    expect(parseEffectCall(call)).toEqual({ kind: EQUALIZER_KIND, params: effect.params });
  });

  it("reads kHz and long value names", () => {
    const parsed = parseEffectCall("equalizer(bell3: { frequency: 2.5khz, gain: -4db }, high_cut: { freq: 9khz, resonance: 0.3 })")!;
    expect(bandValues(parsed, 4)).toMatchObject({ freq: 2500, level: -4, on: true });
    expect(bandValues(parsed, 6)).toMatchObject({ freq: 9000, level: 0.3, on: true });
  });

  it("does not read a call with a value the band does not have", () => {
    expect(parseEffectCall("equalizer(low_cut: { freq: 40hz, gain: -3db })")).toBeNull();
    expect(parseEffectCall("equalizer(bell9: { freq: 40hz })")).toBeNull();
  });
});

describe("the EQ's closed row", () => {
  it("names the bands that change the sound", () => {
    expect(equalizerSummary(eq([["low_cut", "on", 1], ["bell1", "level", -3]]))).toBe("Low cut 40 Hz · Bell 1 −3 dB");
  });

  it("names two bands and counts the rest", () => {
    const effect = eq([["low_cut", "on", 1], ["bell1", "level", -3], ["bell2", "level", 2], ["high_shelf", "level", 1]]);
    expect(effectSummary(effect)).toBe("Low cut 40 Hz · Bell 1 −3 dB · +2 more");
  });

  it("says auto for a band a curve moves", () => {
    const effect = eq();
    effect.param_automation = { [bandParams(3).level]: [{ beat: 0, value: 0 }, { beat: 4, value: -6 }] } as EffectSpec["param_automation"];
    expect(equalizerSummary(effect)).toBe("Bell 2 auto");
  });
});
