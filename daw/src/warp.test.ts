import { describe, it, expect } from "vitest";
import {
  isSampleInstrument,
  parseSampleEdit,
  buildSampleEdit,
  nudgeSampleTranspose,
  resetSampleTranspose,
  setSampleStretch,
  setSampleTrim,
  toggleSampleReverse,
  setSampleFade,
  toggleSampleNormalize,
  nudgeSampleGain,
  resetSampleGain,
  parseSampleWarp,
  buildSampleInstrument,
  type SampleEdit,
} from "./warp";

describe("isSampleInstrument", () => {
  it("recognizes sample instruments and rejects synths", () => {
    expect(isSampleInstrument('file("vox.wav")')).toBe(true);
    expect(isSampleInstrument('file("vox.wav") -> adsr(0,0,1,0)')).toBe(true);
    expect(isSampleInstrument('gain(file("v.wav"), -3) -> reverb(0.3)')).toBe(true);
    expect(isSampleInstrument("saw(440hz) -> lpf(1000hz)")).toBe(false);
    expect(isSampleInstrument("sine(220hz)")).toBe(false);
  });
});

describe("parse / build round-trip", () => {
  it("a bare sample stays bare", () => {
    const e = parseSampleEdit('file("takes/v.wav")')!;
    expect(e.path).toBe("takes/v.wav");
    expect(buildSampleEdit(e)).toBe('file("takes/v.wav")');
  });

  it("reads every wrapper in the full canonical chain", () => {
    const expr =
      'gain(normalize(fade(pitch(stretch(reverse(trim(file("v.wav"), 2.5, 6)), 1.5), -3), 0.02, 0.1)), -4) -> adsr(0,0,1,0.1)';
    const e = parseSampleEdit(expr)!;
    expect(e).toMatchObject({
      path: "v.wav",
      trimStart: 2.5,
      trimEnd: 6,
      reverse: true,
      factor: 1.5,
      semitones: -3,
      fadeIn: 0.02,
      fadeOut: 0.1,
      normalize: true,
      gainDb: -4,
      tail: "adsr(0,0,1,0.1)",
    } satisfies Partial<SampleEdit>);
    // Round-trips to the same canonical form.
    expect(buildSampleEdit(e)).toBe(expr);
  });

  it("omits identity wrappers", () => {
    const e: SampleEdit = {
      path: "v.wav",
      trimStart: null,
      trimEnd: null,
      reverse: false,
      factor: 1,
      semitones: 0,
      fadeIn: 0,
      fadeOut: 0,
      normalize: false,
      gainDb: 0,
      tail: "",
    };
    expect(buildSampleEdit(e)).toBe('file("v.wav")');
  });

  it("returns null for non-sample expressions", () => {
    expect(parseSampleEdit("saw(440hz) -> lpf(1000hz)")).toBeNull();
    expect(parseSampleWarp("sine(220hz)")).toBeNull();
  });

  it("emits canonical order regardless of edit application order", () => {
    let expr = 'file("v.wav")';
    expr = nudgeSampleGain(expr, -3);
    expr = toggleSampleReverse(expr);
    expr = setSampleTrim(expr, 1, 2);
    expr = nudgeSampleTranspose(expr, 5);
    // Innermost→outermost: trim, reverse, pitch, gain.
    expect(expr).toBe('gain(pitch(reverse(trim(file("v.wav"), 1, 2)), 5), -3)');
  });
});

describe("warp helpers preserve other edits (the data-loss guard)", () => {
  // The bug this prevents: the old buildSampleInstrument knew only path/
  // semitones/factor, so running Transpose after adding a trim/fade/gain would
  // silently drop them. Every warp helper must now round-trip the full chain.
  const full =
    'gain(normalize(fade(trim(file("v.wav"), 1, 5), 0.01, 0.05)), -6) -> adsr(0,0,1,0)';

  it("nudgeSampleTranspose keeps trim/fade/normalize/gain", () => {
    const out = nudgeSampleTranspose(full, 7);
    const e = parseSampleEdit(out)!;
    expect(e.semitones).toBe(7);
    expect(e).toMatchObject({ trimStart: 1, trimEnd: 5, fadeIn: 0.01, fadeOut: 0.05, normalize: true, gainDb: -6 });
  });

  it("setSampleStretch keeps the rest", () => {
    const e = parseSampleEdit(setSampleStretch(full, 2))!;
    expect(e.factor).toBe(2);
    expect(e.normalize).toBe(true);
    expect(e.gainDb).toBe(-6);
  });

  it("resetSampleTranspose only clears the transpose", () => {
    const withPitch = nudgeSampleTranspose(full, 4);
    const e = parseSampleEdit(resetSampleTranspose(withPitch))!;
    expect(e.semitones).toBe(0);
    expect(e.gainDb).toBe(-6);
    expect(e.trimStart).toBe(1);
  });
});

describe("clip-edit helpers", () => {
  it("setSampleTrim sets and clears, normalizing inverted/negative input", () => {
    let expr = setSampleTrim('file("v.wav")', 6, 2); // inverted → sorted
    expect(expr).toBe('trim(file("v.wav"), 2, 6)');
    expr = setSampleTrim(expr, -1, 3); // negative start clamps to 0
    expect(expr).toBe('trim(file("v.wav"), 0, 3)');
    expr = setSampleTrim(expr, null, null); // clear
    expect(expr).toBe('file("v.wav")');
  });

  it("toggleSampleReverse flips on and off", () => {
    const on = toggleSampleReverse('file("v.wav")');
    expect(on).toBe('reverse(file("v.wav"))');
    expect(toggleSampleReverse(on)).toBe('file("v.wav")');
  });

  it("setSampleFade sets both edges and clears at zero", () => {
    let expr = setSampleFade('file("v.wav")', 0.02, 0.1);
    expect(expr).toBe('fade(file("v.wav"), 0.02, 0.1)');
    expr = setSampleFade(expr, 0, 0);
    expect(expr).toBe('file("v.wav")');
  });

  it("toggleSampleNormalize flips", () => {
    const on = toggleSampleNormalize('file("v.wav")');
    expect(on).toBe('normalize(file("v.wav"))');
    expect(toggleSampleNormalize(on)).toBe('file("v.wav")');
  });

  it("nudgeSampleGain accumulates and clamps; reset clears", () => {
    let expr = nudgeSampleGain('file("v.wav")', -3);
    expr = nudgeSampleGain(expr, -3);
    expect(expr).toBe('gain(file("v.wav"), -6)');
    expr = nudgeSampleGain(expr, 1000); // clamps to +40
    expect(expr).toBe('gain(file("v.wav"), 40)');
    expect(resetSampleGain(expr)).toBe('file("v.wav")');
  });

  it("helpers are no-ops on non-sample expressions", () => {
    const synth = "saw(440hz) -> lpf(1000hz)";
    expect(toggleSampleReverse(synth)).toBe(synth);
    expect(nudgeSampleGain(synth, -3)).toBe(synth);
    expect(setSampleTrim(synth, 1, 2)).toBe(synth);
  });
});

describe("backward-compatible warp view", () => {
  it("parseSampleWarp projects the warp fields", () => {
    const w = parseSampleWarp('pitch(stretch(file("v.wav"), 1.5), -3) -> adsr(0,0,1,0)')!;
    expect(w).toEqual({ path: "v.wav", semitones: -3, factor: 1.5, tail: "adsr(0,0,1,0)" });
  });

  it("buildSampleInstrument emits the warp-only chain", () => {
    expect(buildSampleInstrument({ path: "v.wav", semitones: 12, factor: 1, tail: "" })).toBe(
      'pitch(file("v.wav"), 12)',
    );
  });
});
