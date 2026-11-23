import { describe, expect, it } from "vitest";
import {
  drumVoice,
  withDrumVoiceSetting,
  parseChain,
  parseScalar,
  extractEnvelope,
  extractFilter,
  resonanceToQ,
  filterMagnitude,
  envelopePath,
  filterResponsePath,
  freqToX,
  xToFreq,
  withChainArg,
  envelopePoints,
  withEnvelope,
  extractOscType,
  firstOscFn,
  withOscType,
  activeBasicWave,
  withBasicWaveChoice,
  extractFmShape,
  oscillatorMode,
  withFmShape,
  withOscillatorMode,
  withDefaultEnvelope,
  withDefaultFilter,
  waveformPath,
  withFilterMode,
  withFilterKeyTracking,
  extractMorph,
  withMorph,
  withMorphDepth,
  withWavetableFile,
  morphLabel,
  morphHarmonics,
  FILTER_FIELDS,
  filterDepthField,
  filterPeakCutoff,
  filterRangePath,
  withFilterDepth,
  extractLfo,
  withLfo,
  withoutLfo,
  withDefaultLfo,
  lfoValueAt,
  lfoWavePath,
  LFO_SYNC_LENGTHS,
  customStages,
  type Lfo,
  extractBlend,
  withBlend,
  withDefaultBlend,
  withoutBlend,
  blendWaveSamples,
  type Blend,
  extractVoicing,
  withVoicing,
  unisonCopies,
  POLY,
  type Voicing,
} from "./synthShape";
import { INSTRUMENT_PRESETS } from "./presets";

describe("extractOscType", () => {
  it("maps the first oscillator to a Web-Audio type", () => {
    expect(extractOscType("saw(@pitch) -> lpf(1000, 0.5)")).toBe("sawtooth");
    expect(extractOscType("sine(@pitch) -> adsr(0.01, 0.1, 1, 0.2)")).toBe("sine");
    expect(extractOscType("square(@pitch)")).toBe("square");
    expect(extractOscType("triangle(@pitch)")).toBe("triangle");
    expect(extractOscType("supersaw(@pitch, 7, 20)")).toBe("sawtooth");
  });
  it("falls back to sawtooth for unrecognised / physical sources", () => {
    expect(extractOscType("pluck(@pitch, 0.99, 0.5, 1)")).toBe("sawtooth");
    expect(extractOscType("osc -> lpf(1000, 0.5)")).toBe("sawtooth");
  });
});

describe("oscillator swapping", () => {
  it("firstOscFn reports a swappable basic oscillator, else null", () => {
    expect(firstOscFn("saw(@pitch) -> lpf(1000, 0.5)")).toBe("saw");
    expect(firstOscFn("sine(@pitch)")).toBe("sine");
    expect(firstOscFn("supersaw(@pitch, 7, 20)")).toBeNull(); // not freely swappable
    expect(firstOscFn("osc -> lpf(1000, 0.5)")).toBeNull(); // modulated/graph node
  });
  it("withOscType swaps only the leading oscillator name, args + chain intact", () => {
    expect(withOscType("saw(@pitch) -> lpf(2000hz, 0.4) -> adsr(0.01, 0.1, 0.6, 0.2)", "square")).toBe(
      "square(@pitch) -> lpf(2000hz, 0.4) -> adsr(0.01, 0.1, 0.6, 0.2)",
    );
    expect(withOscType("sine(freq: @pitch)", "triangle")).toBe("triangle(freq: @pitch)");
  });
  it("withOscType is a no-op for a non-basic leading oscillator", () => {
    expect(withOscType("supersaw(@pitch, 7, 20)", "saw")).toBe("supersaw(@pitch, 7, 20)");
  });
  it("waveformPath draws a single cycle for each basic wave", () => {
    for (const w of ["sine", "saw", "square", "triangle"] as const) {
      const d = waveformPath(w, 40, 20);
      expect(d.startsWith("M")).toBe(true);
      expect(d.length).toBeGreaterThan(5);
    }
  });
});

describe("visual oscillator modes", () => {
  const sound = "saw(@pitch) -> lpf(2000, 0.3) -> adsr(0.01, 0.1, 0.8, 0.2) /* lovelace:sound-effects */ -> saturate(0.4)";

  it("switches source modes without changing shaping or managed effects", () => {
    const fm = withOscillatorMode(sound, "fm");
    expect(fm).toBe(sound.replace("saw(@pitch)", "fm(saw(@pitch), sine(@pitch * 2), 120)"));
    expect(oscillatorMode(fm)).toBe("fm");
    expect(withOscillatorMode(fm, "basic")).toBe(sound);
    const morph = withOscillatorMode(sound, "morph");
    expect(morph).toBe(sound.replace("saw(@pitch)", "wavetable(@pitch, 0.667)"));
    expect(oscillatorMode(morph)).toBe("morph");
    expect(withOscillatorMode(morph, "fm")).toContain("fm(saw(@pitch), sine(@pitch * 2), 120) -> lpf");
    expect(withOscillatorMode(fm, "morph")).toContain("wavetable(@pitch, 0.667) -> lpf");
  });

  it("preserves the nearest basic timbre when entering and leaving Morph", () => {
    const positions = { sine: 0, triangle: 0.333, saw: 0.667, square: 1 } as const;
    for (const [wave, position] of Object.entries(positions)) {
      const basic = `${wave}(@pitch) -> adsr(0.01, 0.1, 1, 0.2)`;
      const morphed = withOscillatorMode(basic, "morph");
      expect(morphed).toBe(`wavetable(@pitch, ${position}) -> adsr(0.01, 0.1, 1, 0.2)`);
      expect(withOscillatorMode(morphed, "basic")).toBe(basic);
    }
    expect(withOscillatorMode("wavetable(@pitch, 0.48)", "basic")).toBe("triangle(@pitch)");
    expect(withOscillatorMode("wavetable(@pitch, 0.85)", "fm")).toBe("fm(square(@pitch), sine(@pitch * 2), 120)");
  });

  it("shares wave selection across Basic, FM carrier, and Morph frames", () => {
    expect(activeBasicWave("saw(@pitch)")).toBe("saw");
    expect(activeBasicWave("fm(triangle(@pitch), sine(@pitch * 3), 500)")).toBe("triangle");
    expect(activeBasicWave("wavetable(@pitch, 0.8)")).toBe("saw");
    expect(withBasicWaveChoice("saw(@pitch)", "square")).toBe("square(@pitch)");
    expect(withBasicWaveChoice("fm(saw(@pitch), sine(@pitch * 3), 500)", "square"))
      .toBe("fm(square(@pitch), sine(@pitch * 3), 500)");
    expect(withBasicWaveChoice("wavetable(@pitch, 0.2)", "square")).toBe("wavetable(@pitch, 1)");
  });

  it("does not offer a misleading wave choice for unsupported custom sources", () => {
    for (const custom of ["supersaw(@pitch, 7, 20)", "fm(sine(@pitch), lfo(2hz), depth)", "wavetable(@pitch, movement)"]) {
      expect(activeBasicWave(custom)).toBeNull();
      expect(withBasicWaveChoice(custom, "square")).toBe(custom);
      expect(withOscillatorMode(custom, "basic")).toBe(custom);
    }
  });

  it("changes supported FM carrier, ratio, and depth", () => {
    const fm = withOscillatorMode(sound, "fm");
    const changed = withFmShape(fm, { carrier: "triangle", ratio: 3.5, depth: 420 });
    expect(extractFmShape(changed)).toEqual({ carrier: "triangle", frequency: "@pitch", ratio: 3.5, depth: 420 });
    expect(changed).toContain("fm(triangle(@pitch), sine(@pitch * 3.5), 420) -> lpf");
    expect(changed).toContain("/* lovelace:sound-effects */ -> saturate(0.4)");
  });

  it("keeps extended FM values when editing another control", () => {
    const custom = "fm(saw(@pitch), sine(@pitch * 24), 5000) -> adsr(0.01, 0.1, 1, 0.2)";
    expect(withFmShape(custom, { carrier: "square" })).toBe(
      "fm(square(@pitch), sine(@pitch * 24), 5000) -> adsr(0.01, 0.1, 1, 0.2)",
    );
    expect(withFmShape(custom, { ratio: 23 })).toContain("sine(@pitch * 23), 5000)");
    expect(withFmShape(custom, { depth: 4500 })).toContain("sine(@pitch * 24), 4500)");
    expect(withFmShape("fm(sine(@pitch), sine(@pitch * 0.1), 200)", { ratio: 0.2 }))
      .toBe("fm(sine(@pitch), sine(@pitch * 0.2), 200)");
  });

  it("leaves custom modulation expressions untouched", () => {
    const custom = "fm(saw(@pitch), lfo(2hz), depth) -> adsr(0.1, 0.1, 1, 0.1)";
    expect(oscillatorMode(custom)).toBeNull();
    expect(withOscillatorMode(custom, "basic")).toBe(custom);
    expect(withFmShape(custom, { depth: 500 })).toBe(custom);
  });
});

describe("adding shaping stages", () => {
  it("gives a bare oscillator editable envelope and filter stages", () => {
    expect(withDefaultEnvelope("saw(@pitch)")).toBe("saw(@pitch) -> adsr(0.005, 0.1, 0.7, 0.2)");
    expect(withDefaultFilter("saw(@pitch)")).toBe("saw(@pitch) -> lpf(4000, 0.2)");
  });

  it("preserves downstream stages and never duplicates existing shaping", () => {
    const expr = "sine(@pitch) -> drive(0.3) -> delay(0.25, 0.2)";
    expect(withDefaultEnvelope(expr)).toBe("sine(@pitch) -> adsr(0.005, 0.1, 0.7, 0.2) -> drive(0.3) -> delay(0.25, 0.2)");
    expect(withDefaultEnvelope("sine(@pitch) -> lpf(2000, 0.2) -> delay(0.25, 0.2)"))
      .toBe("sine(@pitch) -> lpf(2000, 0.2) -> adsr(0.005, 0.1, 0.7, 0.2) -> delay(0.25, 0.2)");
    expect(withDefaultFilter(expr)).toBe("sine(@pitch) -> lpf(4000, 0.2) -> drive(0.3) -> delay(0.25, 0.2)");
    expect(withDefaultEnvelope("saw(@pitch) -> ar(0.01, 0.2)")).toBe("saw(@pitch) -> ar(0.01, 0.2)");
    expect(withDefaultFilter("saw(@pitch) -> lpf_env(300, 2400, 0.8)")).toBe("saw(@pitch) -> lpf_env(300, 2400, 0.8)");
  });

  it("adds shaping before managed sound effects and keeps the rack readable", async () => {
    const { readSoundExpressionEffects } = await import("./soundExpressionEffects");
    const marked = "saw(@pitch) /* lovelace:sound-effects */ -> saturate(0.4)";
    for (const shaped of [withDefaultEnvelope(marked), withDefaultFilter(marked)]) {
      const parts = readSoundExpressionEffects(shaped);
      expect(parts.effects).toEqual([{ kind: "saturate", params: [0.4] }]);
      expect(shaped.indexOf("/* lovelace:sound-effects */")).toBeGreaterThan(shaped.indexOf("saw(@pitch)"));
    }
    expect(withDefaultEnvelope(marked)).toContain("-> adsr(0.005, 0.1, 0.7, 0.2) /* lovelace:sound-effects */");
    expect(withDefaultFilter(marked)).toContain("-> lpf(4000, 0.2) /* lovelace:sound-effects */");
  });
});

describe("parseScalar", () => {
  it("reads bare numbers and units in a canonical unit", () => {
    expect(parseScalar("0.18")).toBe(0.18);
    expect(parseScalar("2000")).toBe(2000);
    expect(parseScalar("2000hz")).toBe(2000);
    expect(parseScalar("1.5khz")).toBe(1500);
    expect(parseScalar("250ms")).toBe(0.25);
    expect(parseScalar("0.2s")).toBe(0.2);
    expect(parseScalar("-3db")).toBe(-3);
    expect(parseScalar(" 440 HZ ")).toBe(440);
  });
  it("returns null for modulated / non-literal args", () => {
    expect(parseScalar("@pitch")).toBeNull();
    expect(parseScalar("cutoff")).toBeNull();
    expect(parseScalar('"sine"')).toBeNull();
    expect(parseScalar(undefined)).toBeNull();
    expect(parseScalar("")).toBeNull();
  });
});

describe("parseChain", () => {
  it("splits a -> chain into ordered calls", () => {
    const chain = parseChain("saw(@pitch) -> lpf(2000hz, 0.4) -> adsr(0.005, 0.18, 0.6, 0.15)");
    expect(chain.map((c) => c.fn)).toEqual(["saw", "lpf", "adsr"]);
    expect(chain[1]?.args.map((a) => a.raw)).toEqual(["2000hz", "0.4"]);
  });
  it("keeps named args with their keys", () => {
    const chain = parseChain("osc -> lpf(freq: cutoff, res: res) -> adsr(a: 0.005, d: punch, s: 0.6, r: 0.15)");
    // leading bare `osc` stage is skipped; the two calls remain
    expect(chain.map((c) => c.fn)).toEqual(["lpf", "adsr"]);
    expect(chain[0]?.args[0]).toEqual({ key: "freq", raw: "cutoff" });
    expect(chain[1]?.args[3]).toEqual({ key: "r", raw: "0.15" });
  });
  it("does not split a nested call's args", () => {
    const chain = parseChain("lpf_mod(400, lfo(4, \"sine\"), 1200, 0.7)");
    expect(chain[0]?.fn).toBe("lpf_mod");
    expect(chain[0]?.args.map((a) => a.raw)).toEqual(["400", 'lfo(4, "sine")', "1200", "0.7"]);
  });
});

describe("extractEnvelope", () => {
  it("reads positional adsr", () => {
    expect(extractEnvelope("saw(@pitch) -> adsr(0.005, 0.18, 0.6, 0.15)")).toEqual({
      attack: 0.005,
      decay: 0.18,
      sustain: 0.6,
      release: 0.15,
    });
  });
  it("reads named adsr in any order", () => {
    expect(extractEnvelope("sine(@pitch) -> adsr(r: 0.2, a: 0.01, s: 1.0, d: 0.05)")).toEqual({
      attack: 0.01,
      decay: 0.05,
      sustain: 1,
      release: 0.2,
    });
  });
  it("treats ar as zero-decay full-sustain", () => {
    expect(extractEnvelope("pluck(@pitch) -> ar(0.002, 0.4)")).toEqual({
      attack: 0.002,
      decay: 0,
      sustain: 1,
      release: 0.4,
    });
  });
  it("clamps an out-of-range sustain", () => {
    expect(extractEnvelope("saw(@pitch) -> adsr(0.01, 0.1, 1.6, 0.1)")?.sustain).toBe(1);
  });
  it("returns null when a stage is modulated or there's no envelope", () => {
    expect(extractEnvelope("osc -> adsr(a: 0.005, d: punch, s: 0.6, r: 0.15)")).toBeNull();
    expect(extractEnvelope("saw(@pitch) -> lpf(2000, 0.4)")).toBeNull();
  });
});

describe("extractFilter", () => {
  it("reads lpf cutoff + resonance→Q", () => {
    const f = extractFilter("saw(@pitch) -> lpf(2000hz, 0.5)");
    expect(f?.kind).toBe("lpf");
    expect(f?.cutoff).toBe(2000);
    expect(f?.q).toBeCloseTo(resonanceToQ(0.5), 6);
  });
  it("reads named freq/res and identifies the kind", () => {
    const f = extractFilter("osc -> ladder(freq: 1200hz, res: 0.8)");
    expect(f).toMatchObject({ kind: "ladder", cutoff: 1200 });
  });
  it("returns null on a modulated cutoff", () => {
    expect(extractFilter("osc -> lpf(freq: cutoff, res: res)")).toBeNull();
  });
  it("defaults Q to Butterworth when resonance is absent", () => {
    expect(extractFilter("saw(@pitch) -> lpf(800hz)")?.q).toBeCloseTo(0.707, 6);
  });
  it("reads lpf_vel's (base, depth, res) layout and flags velocity tracking", () => {
    const f = extractFilter("saw(@pitch) -> lpf_vel(300hz, 6000hz, 0.5)");
    expect(f).toMatchObject({ kind: "lpf", srcFn: "lpf_vel", cutoff: 300, resIndex: 2, velTracking: true, velDepth: 6000 });
    expect(f?.q).toBeCloseTo(resonanceToQ(0.5), 6); // res read from index 2, not the depth
  });
  it("reads lpf_env's (base, depth, res) layout and flags envelope tracking", () => {
    const f = extractFilter("saw(@pitch) -> lpf_env(300hz, 7000hz, 0.4)");
    expect(f).toMatchObject({ kind: "lpf", srcFn: "lpf_env", cutoff: 300, resIndex: 2, envTracking: true, velDepth: 7000 });
  });
  it("reads named and positional keyboard tracking without disturbing filter mode", () => {
    expect(extractFilter("saw(@pitch) -> lpf(800hz, 0.4, keytrack: 0.75)"))
      .toMatchObject({ keyTracking: 0.75, srcFn: "lpf" });
    expect(extractFilter("saw(@pitch) -> lpf_env(300hz, 7000hz, 0.4, 0.5, C4)"))
      .toMatchObject({ keyTracking: 0.5, envTracking: true });
  });
});

describe("withFilterMode", () => {
  it("turns a plain lpf into lpf_vel / lpf_env, preserving cutoff + res (and units)", () => {
    expect(withFilterMode("saw(@pitch) -> lpf(2000hz, 0.5) -> adsr(0.01, 0.1, 0.6, 0.2)", "vel")).toBe(
      "saw(@pitch) -> lpf_vel(2000hz, 4000hz, 0.5) -> adsr(0.01, 0.1, 0.6, 0.2)",
    );
    expect(withFilterMode("saw(@pitch) -> lpf(2000hz, 0.5)", "env")).toBe(
      "saw(@pitch) -> lpf_env(2000hz, 4000hz, 0.5)",
    );
  });
  it("carries the depth across vel⇄env and drops it back to fixed", () => {
    expect(withFilterMode("saw(@pitch) -> lpf_vel(300hz, 6000hz, 0.5)", "env")).toBe(
      "saw(@pitch) -> lpf_env(300hz, 6000hz, 0.5)",
    );
    expect(withFilterMode("saw(@pitch) -> lpf_env(300hz, 6000hz, 0.5)", "fixed")).toBe(
      "saw(@pitch) -> lpf(300hz, 0.5)",
    );
  });
  it("is a no-op when already in the requested mode or there's no lpf", () => {
    expect(withFilterMode("saw(@pitch) -> lpf(2000, 0.5)", "fixed")).toBe("saw(@pitch) -> lpf(2000, 0.5)");
    expect(withFilterMode("saw(@pitch) -> ladder(1200, 0.5)", "vel")).toBe("saw(@pitch) -> ladder(1200, 0.5)");
  });
  it("preserves keyboard tracking and its root while switching modulation mode", () => {
    expect(withFilterMode("saw(@pitch) -> lpf(800hz, 0.4, keytrack: 0.75, root: C3)", "env")).toBe(
      "saw(@pitch) -> lpf_env(800hz, 4000hz, 0.4, keytrack: 0.75, root: C3)",
    );
  });
});

describe("withFilterKeyTracking", () => {
  it("adds an unambiguous named argument and updates it in place", () => {
    const added = withFilterKeyTracking("saw(@pitch) -> lpf(800hz)", 0.75);
    expect(added).toBe("saw(@pitch) -> lpf(800hz, keytrack: 0.75)");
    expect(withFilterKeyTracking(added, 0.4)).toBe("saw(@pitch) -> lpf(800hz, keytrack: 0.4)");
  });
  it("clamps UI-authored tracking to the conventional 0–100% range", () => {
    expect(withFilterKeyTracking("saw(@pitch) -> ladder(1200, 0.5)", 2)).toContain("keytrack: 1");
  });
});

describe("resonanceToQ", () => {
  it("matches the engine's curve at the endpoints", () => {
    expect(resonanceToQ(0)).toBeCloseTo(0.707, 3);
    expect(resonanceToQ(1)).toBeCloseTo(10, 3);
  });
});

describe("filterMagnitude", () => {
  const lp = { kind: "lpf" as const, cutoff: 1000, q: 0.707 };
  it("passes lows and rejects highs for a lowpass", () => {
    expect(filterMagnitude(lp, 50)).toBeGreaterThan(0.95);
    expect(filterMagnitude(lp, 16000)).toBeLessThan(0.05);
  });
  it("peaks above unity at cutoff when resonant", () => {
    const resonant = { kind: "lpf" as const, cutoff: 1000, q: 8 };
    expect(filterMagnitude(resonant, 1000)).toBeGreaterThan(2);
  });
  it("mirrors the lowpass for a highpass", () => {
    const hp = { kind: "hpf" as const, cutoff: 1000, q: 0.707 };
    expect(filterMagnitude(hp, 50)).toBeLessThan(0.05);
    expect(filterMagnitude(hp, 16000)).toBeGreaterThan(0.95);
  });
  it("rolls off the ladder steeper than a 2-pole lpf", () => {
    const ladder = { kind: "ladder" as const, cutoff: 1000, q: 0.707 };
    expect(filterMagnitude(ladder, 4000)).toBeLessThan(filterMagnitude(lp, 4000));
  });
});

describe("svg path generators", () => {
  it("envelopePath starts and ends on the baseline", () => {
    const d = envelopePath({ attack: 0.01, decay: 0.1, sustain: 0.6, release: 0.2 }, 100, 40);
    expect(d.startsWith("M")).toBe(true);
    // first point y and last point y are the box bottom (h - pad)
    const nums = d.match(/-?\d+(\.\d+)?/g)!.map(Number);
    expect(nums[1]).toBeCloseTo(38, 1); // first y
    expect(nums[nums.length - 1]).toBeCloseTo(38, 1); // last y
  });
  it("filterResponsePath emits a sampled polyline", () => {
    const d = filterResponsePath({ kind: "lpf", cutoff: 1000, q: 0.707 }, 120, 40, { n: 16 });
    expect((d.match(/L/g) ?? []).length).toBe(15); // n-1 segments
  });
  it("freqToX is monotonic on the log axis", () => {
    expect(freqToX(20, 100)).toBeLessThan(freqToX(1000, 100));
    expect(freqToX(1000, 100)).toBeLessThan(freqToX(20000, 100));
  });
  it("xToFreq inverts freqToX", () => {
    for (const f of [50, 440, 1000, 8000]) {
      expect(xToFreq(freqToX(f, 130), 130)).toBeCloseTo(f, 0);
    }
    expect(xToFreq(-100, 130)).toBeCloseTo(20, 0); // clamped low
    expect(xToFreq(9999, 130)).toBeCloseTo(20000, 0); // clamped high
  });
});

describe("withChainArg", () => {
  it("sets a positional arg, preserving the rest of the chain byte-for-byte", () => {
    const expr = "saw(@pitch) -> lpf(1200, 0.8) -> adsr(0.005, 0.18, 0.3, 0.12)";
    expect(withChainArg(expr, "lpf", "freq", 0, 2000)).toBe(
      "saw(@pitch) -> lpf(2000, 0.8) -> adsr(0.005, 0.18, 0.3, 0.12)",
    );
    expect(withChainArg(expr, "lpf", "res", 1, 0.5)).toBe(
      "saw(@pitch) -> lpf(1200, 0.5) -> adsr(0.005, 0.18, 0.3, 0.12)",
    );
  });
  it("preserves a unit suffix on the edited literal", () => {
    expect(withChainArg("saw(@pitch) -> lpf(2000hz, 0.4)", "lpf", "freq", 0, 800)).toBe(
      "saw(@pitch) -> lpf(800hz, 0.4)",
    );
    expect(withChainArg("osc -> lpf(1.5khz, 0.4)", "lpf", "freq", 0, 3000)).toBe(
      "osc -> lpf(3khz, 0.4)",
    );
  });
  it("edits a named arg without disturbing siblings", () => {
    const expr = "osc -> lpf(freq: 1200hz, res: 0.4) -> adsr(a: 0.005, d: 0.1, s: 0.6, r: 0.2)";
    expect(withChainArg(expr, "lpf", "freq", 0, 2400)).toBe(
      "osc -> lpf(freq: 2400hz, res: 0.4) -> adsr(a: 0.005, d: 0.1, s: 0.6, r: 0.2)",
    );
  });
  it("appends an omitted positional arg", () => {
    expect(withChainArg("saw(@pitch) -> lpf(800hz)", "lpf", "res", 1, 0.6)).toBe(
      "saw(@pitch) -> lpf(800hz, 0.6)",
    );
  });
  it("targets the right call when a name repeats and skips nested calls", () => {
    // `lfo` appears nested as an arg — must not be matched as a chain stage.
    const expr = "saw(@pitch) -> lpf_mod(400, lfo(4, \"sine\"), 1200, 0.7) -> lpf(2000, 0.3)";
    expect(withChainArg(expr, "lpf", "freq", 0, 900)).toBe(
      "saw(@pitch) -> lpf_mod(400, lfo(4, \"sine\"), 1200, 0.7) -> lpf(900, 0.3)",
    );
  });
  it("returns the expression unchanged when the call is absent", () => {
    expect(withChainArg("sine(@pitch) -> adsr(0.01, 0.1, 1, 0.2)", "lpf", "freq", 0, 1000)).toBe(
      "sine(@pitch) -> adsr(0.01, 0.1, 1, 0.2)",
    );
  });
});

describe("envelopePoints", () => {
  const env = { attack: 0.01, decay: 0.1, sustain: 0.6, release: 0.2 };
  it("orders the handles left-to-right with peak at the top and ends on the floor", () => {
    const p = envelopePoints(env, 100, 40);
    expect(p.start.x).toBeLessThan(p.peak.x);
    expect(p.peak.x).toBeLessThan(p.sustain.x);
    expect(p.sustain.x).toBeLessThan(p.holdEnd.x);
    expect(p.holdEnd.x).toBeLessThan(p.end.x);
    expect(p.peak.y).toBeCloseTo(2, 1); // top (pad)
    expect(p.start.y).toBeCloseTo(38, 1); // bottom (h - pad)
    expect(p.end.y).toBeCloseTo(38, 1);
  });
  it("places the sustain corner higher for a higher sustain level", () => {
    const lo = envelopePoints({ ...env, sustain: 0.2 }, 100, 40).sustain.y;
    const hi = envelopePoints({ ...env, sustain: 0.9 }, 100, 40).sustain.y;
    expect(hi).toBeLessThan(lo); // higher level = smaller y (further up)
  });
});

describe("withEnvelope", () => {
  it("writes all four adsr args back, preserving units", () => {
    const expr = "saw(@pitch) -> adsr(5ms, 0.18, 0.6, 0.15) -> lpf(2000, 0.4)";
    expect(withEnvelope(expr, { attack: 0.01, decay: 0.25, sustain: 0.5, release: 0.3 })).toBe(
      "saw(@pitch) -> adsr(10ms, 0.25, 0.5, 0.3) -> lpf(2000, 0.4)",
    );
  });
  it("writes only attack + release for ar", () => {
    expect(withEnvelope("pluck(@pitch) -> ar(0.002, 0.4)", { attack: 0.01, decay: 0, sustain: 1, release: 0.6 })).toBe(
      "pluck(@pitch) -> ar(0.01, 0.6)",
    );
  });
  it("round-trips through extractEnvelope", () => {
    const expr = "saw(@pitch) -> adsr(0.01, 0.1, 0.6, 0.2)";
    const next = withEnvelope(expr, { attack: 0.05, decay: 0.2, sustain: 0.3, release: 0.5 });
    expect(extractEnvelope(next)).toEqual({ attack: 0.05, decay: 0.2, sustain: 0.3, release: 0.5 });
  });
});

describe("extractMorph", () => {
  it("reads a static wavetable morph position", () => {
    expect(extractMorph("wavetable(@pitch, 0.75) -> lpf(2000, 0.4)")).toEqual({
      srcFn: "wavetable",
      morph: 0.75,
      modulated: false,
      depth: null,
      isFile: false,
      path: null,
    });
  });
  it("defaults morph to 0 when omitted", () => {
    expect(extractMorph("wavetable(@pitch)")).toEqual({ srcFn: "wavetable", morph: 0, modulated: false, depth: null, isFile: false, path: null });
  });
  it("reads wavetable_mod's base position and flags it modulated", () => {
    expect(extractMorph("wavetable_mod(@pitch, lfo(0.2hz), 0.5, 0.3)")).toEqual({
      srcFn: "wavetable_mod",
      morph: 0.3,
      modulated: true,
      depth: null,
      isFile: false,
      path: null,
    });
  });
  it("defaults wavetable_mod base to 0.5 when omitted", () => {
    const m = extractMorph("wavetable_mod(@pitch, lfo(2hz), 0.5)");
    expect(m).toEqual({ srcFn: "wavetable_mod", morph: 0.5, modulated: true, depth: null, isFile: false, path: null });
  });
  it("reads morph_env base + envelope depth, flagged modulated (sprint 570)", () => {
    expect(extractMorph("morph_env(@pitch, 0.9, 0.2) -> lpf(3000, 0.4)")).toEqual({
      srcFn: "morph_env",
      morph: 0.2,
      modulated: true,
      depth: 0.9,
      isFile: false,
      path: null,
    });
  });
  it("defaults morph_env base to 0 and depth to 1 when omitted", () => {
    expect(extractMorph("morph_env(@pitch, 0.5)")).toEqual({
      srcFn: "morph_env",
      morph: 0,
      modulated: true,
      depth: 0.5,
      isFile: false,
      path: null,
    });
  });
  it("reads morph_vel base + velocity depth", () => {
    expect(extractMorph("morph_vel(@pitch, 0.8, 0.1)")).toEqual({
      srcFn: "morph_vel",
      morph: 0.1,
      modulated: true,
      depth: 0.8,
      isFile: false,
      path: null,
    });
  });
  it("returns null when another oscillator leads", () => {
    expect(extractMorph("saw(@pitch) -> lpf(1000, 0.5)")).toBeNull();
  });
});

describe("extractMorph — wavetable_file (sprint 578)", () => {
  it("reads a custom-wavetable file: morph is the 3rd arg, path the 1st", () => {
    expect(extractMorph('wavetable_file("/samples/growl.wav", @pitch, 0.4) -> lpf(2000, 0.4)')).toEqual({
      srcFn: "wavetable_file",
      morph: 0.4,
      modulated: false,
      depth: null,
      isFile: true,
      path: '"/samples/growl.wav"',
    });
  });
  it("defaults morph to 0 when omitted", () => {
    expect(extractMorph('wavetable_file("t.wav", @pitch)')).toEqual({
      srcFn: "wavetable_file",
      morph: 0,
      modulated: false,
      depth: null,
      isFile: true,
      path: '"t.wav"',
    });
  });
});

describe("withMorph — wavetable_file (sprint 578)", () => {
  it("writes the 3rd (morph) arg, preserving path and freq", () => {
    expect(withMorph('wavetable_file("/a/b.wav", @pitch, 0.2) -> lpf(2000, 0.4)', 0.8)).toBe(
      'wavetable_file("/a/b.wav", @pitch, 0.8) -> lpf(2000, 0.4)',
    );
  });
  it("appends morph when omitted", () => {
    expect(withMorph('wavetable_file("t.wav", @pitch)', 0.6)).toBe('wavetable_file("t.wav", @pitch, 0.6)');
  });
});

describe("withWavetableFile (sprint 578)", () => {
  it("swaps a basic oscillator to wavetable_file, preserving freq and chain", () => {
    expect(withWavetableFile("saw(@pitch) -> lpf(2000, 0.4)", "/samples/growl.wav")).toBe(
      'wavetable_file("/samples/growl.wav", @pitch, 0) -> lpf(2000, 0.4)',
    );
  });
  it("carries the current morph position when replacing an existing wavetable_file", () => {
    expect(withWavetableFile('wavetable_file("/old.wav", 440hz, 0.7)', "/new.wav")).toBe(
      'wavetable_file("/new.wav", 440hz, 0.7)',
    );
  });
  it("escapes quotes and backslashes in the path, round-tripping through extractMorph", () => {
    const next = withWavetableFile("sine(@pitch)", "C:\\my tables\\a.wav");
    expect(extractMorph(next)?.isFile).toBe(true);
    expect(extractMorph(next)?.srcFn).toBe("wavetable_file");
  });
  it("is a no-op on an empty expression", () => {
    expect(withWavetableFile("", "/x.wav")).toBe("");
  });
});

describe("withMorph", () => {
  it("writes the morph arg of wavetable, preserving the rest", () => {
    expect(withMorph("wavetable(@pitch, 0.25) -> lpf(2000, 0.4)", 0.8)).toBe(
      "wavetable(@pitch, 0.8) -> lpf(2000, 0.4)",
    );
  });
  it("appends morph when wavetable omits it", () => {
    expect(withMorph("wavetable(@pitch)", 0.6)).toBe("wavetable(@pitch, 0.6)");
  });
  it("writes the base arg of wavetable_mod", () => {
    expect(withMorph("wavetable_mod(@pitch, lfo(0.2hz), 0.5, 0.3)", 0.7)).toBe(
      "wavetable_mod(@pitch, lfo(0.2hz), 0.5, 0.7)",
    );
  });
  it("writes the base arg of morph_env / morph_vel", () => {
    expect(withMorph("morph_env(@pitch, 0.9, 0.2)", 0.6)).toBe("morph_env(@pitch, 0.9, 0.6)");
    expect(withMorph("morph_vel(@pitch, 0.8, 0.1)", 0.4)).toBe("morph_vel(@pitch, 0.8, 0.4)");
  });
  it("clamps to [0,1] and round-trips through extractMorph", () => {
    const next = withMorph("wavetable(@pitch, 0.5)", 1.4);
    expect(extractMorph(next)?.morph).toBe(1);
  });
});

describe("withMorphDepth (sprint 570)", () => {
  it("writes the envelope depth of morph_env, preserving base", () => {
    expect(withMorphDepth("morph_env(@pitch, 0.9, 0.2) -> lpf(3000, 0.4)", 0.5)).toBe(
      "morph_env(@pitch, 0.5, 0.2) -> lpf(3000, 0.4)",
    );
  });
  it("writes the velocity depth of morph_vel and round-trips", () => {
    const next = withMorphDepth("morph_vel(@pitch, 0.8, 0.1)", 0.3);
    expect(next).toBe("morph_vel(@pitch, 0.3, 0.1)");
    expect(extractMorph(next)?.depth).toBe(0.3);
  });
  it("is a no-op for static and signal-swept morph oscillators", () => {
    expect(withMorphDepth("wavetable(@pitch, 0.5)", 0.9)).toBe("wavetable(@pitch, 0.5)");
    expect(withMorphDepth("wavetable_mod(@pitch, lfo(2hz), 0.5)", 0.9)).toBe(
      "wavetable_mod(@pitch, lfo(2hz), 0.5)",
    );
  });
});

describe("morphLabel", () => {
  it("names the nearest frame", () => {
    expect(morphLabel(0)).toBe("sine");
    expect(morphLabel(0.33)).toBe("tri");
    expect(morphLabel(0.66)).toBe("saw");
    expect(morphLabel(1)).toBe("square");
  });
});

describe("morphHarmonics", () => {
  it("morph=0 is a pure fundamental (sine)", () => {
    const h = morphHarmonics(0, 8);
    expect(h[1]).toBeCloseTo(1, 5);
    for (let n = 2; n < h.length; n++) expect(h[n]).toBeCloseTo(0, 5);
  });
  it("morph=1 (square) has only odd harmonics", () => {
    const h = morphHarmonics(1, 8);
    expect(h[2]).toBeCloseTo(0, 5);
    expect(h[4]).toBeCloseTo(0, 5);
    expect(Math.abs(h[3]!)).toBeGreaterThan(0.1); // 3rd harmonic present
  });
  it("the DC term is zero (pure sine series)", () => {
    expect(morphHarmonics(0.5, 8)[0]).toBe(0);
  });
});

describe("extractOscType for fm chains", () => {
  it("voices the FM carrier's wave instead of the saw fallback", () => {
    expect(extractOscType("fm(sine(@pitch), sine(@pitch * 14), 120) -> adsr(0.002, 0.6, 0.15, 0.4)")).toBe("sine");
    expect(extractOscType("fm(saw(@pitch), sine(@pitch * 0.5), 800) -> lpf(1800, 0.5)")).toBe("sawtooth");
  });
});

describe("drum voices", () => {
  it("reads the one setting of a kick, a snare and a hi-hat", () => {
    expect(drumVoice("kick(0.5)")).toMatchObject({ fn: "kick", label: "Kick drum", value: 0.5, setting: { name: "drive" } });
    expect(drumVoice("snare()")).toMatchObject({ fn: "snare", value: 0.5, setting: { name: "tone" } });
    expect(drumVoice("hat(80ms) -> reverb(0.3)")).toMatchObject({ fn: "hat", value: 0.08, setting: { name: "decay", unit: "s" } });
  });

  it("knows a drum kit has no setting, and a synth is no drum", () => {
    expect(drumVoice("drum_kit()")).toMatchObject({ fn: "drum_kit", setting: null, value: null });
    expect(drumVoice("saw(@pitch) -> adsr(0.01, 0.1, 0.8, 0.2)")).toBeNull();
  });

  it("writes the setting back into the call and keeps what follows it", () => {
    expect(withDrumVoiceSetting("kick(0.5) -> reverb(0.3)", 0.7)).toBe("kick(0.7) -> reverb(0.3)");
    expect(withDrumVoiceSetting("snare()", 0.6)).toBe("snare(0.6)");
    expect(withDrumVoiceSetting("hat(80ms)", 0.12)).toBe("hat(120ms)");
  });
});

describe("the filter envelope's amount", () => {
  it("reads how far the envelope or the velocity moves the cutoff, with the engine's default when it is left out", () => {
    expect(extractFilter("saw(@pitch) -> lpf_env(1200, 4500, 0.3)")?.velDepth).toBe(4500);
    expect(extractFilter("saw(@pitch) -> lpf_env(1200)")?.velDepth).toBe(3000);
    expect(extractFilter("saw(@pitch) -> lpf_vel(1200)")?.velDepth).toBe(2000);
    expect(extractFilter("saw(@pitch) -> lpf_env(4000, -3000, 0.3)")?.velDepth).toBe(-3000);
    expect(extractFilter("saw(@pitch) -> lpf(1200, 0.3)")?.velDepth).toBeUndefined();
  });

  it("writes the amount in place and reads the same value back", () => {
    const expr = "saw(@pitch) -> lpf_env(1200, 4500, 0.3) -> adsr(0.002, 0.2, 0.0, 0.1)";
    const next = withFilterDepth(expr, 6200);
    expect(next).toBe("saw(@pitch) -> lpf_env(1200, 6200, 0.3) -> adsr(0.002, 0.2, 0.0, 0.1)");
    expect(extractFilter(next)?.velDepth).toBe(6200);
    expect(withFilterDepth(next, -2500)).toBe("saw(@pitch) -> lpf_env(1200, -2500, 0.3) -> adsr(0.002, 0.2, 0.0, 0.1)");
  });

  it("keeps the unit and the name the amount is written with", () => {
    expect(withFilterDepth("saw(@pitch) -> lpf_env(300hz, 7khz, 0.4)", 5000)).toBe("saw(@pitch) -> lpf_env(300hz, 5khz, 0.4)");
    expect(withFilterDepth("saw(@pitch) -> lpf_vel(freq: 300, env_depth: 900, res: 0.4)", 1200))
      .toBe("saw(@pitch) -> lpf_vel(freq: 300, env_depth: 1200, res: 0.4)");
  });

  it("adds a left-out amount by name when the call already has named arguments", () => {
    expect(withFilterDepth("saw(@pitch) -> lpf_env(1200)", 2000)).toBe("saw(@pitch) -> lpf_env(1200, 2000)");
    expect(withFilterDepth("saw(@pitch) -> lpf_env(1200, res: 0.3)", 2000)).toBe("saw(@pitch) -> lpf_env(1200, res: 0.3, depth: 2000)");
  });

  it("rounds a typed amount to the field's step and keeps it in the field's range", () => {
    const field = FILTER_FIELDS.depth;
    expect(withFilterDepth("saw(@pitch) -> lpf_env(1200, 4500)", 123456)).toBe(`saw(@pitch) -> lpf_env(1200, ${field.max})`);
    expect(withFilterDepth("saw(@pitch) -> lpf_env(1200, 4500)", 1234.4)).toBe("saw(@pitch) -> lpf_env(1200, 1230)");
  });

  it("leaves a fixed filter alone", () => {
    expect(withFilterDepth("saw(@pitch) -> lpf(1200, 0.3)", 2000)).toBe("saw(@pitch) -> lpf(1200, 0.3)");
  });

  it("names the amount for what moves the cutoff", () => {
    expect(filterDepthField(extractFilter("saw(@pitch) -> lpf_env(1200, 4500)")!)?.name).toBe("env amount");
    expect(filterDepthField(extractFilter("saw(@pitch) -> lpf_vel(1200, 4500)")!)?.name).toBe("vel amount");
    expect(filterDepthField(extractFilter("saw(@pitch) -> lpf(1200)")!)).toBeNull();
  });

  it("finds the cutoff at the envelope's peak, inside the audible range", () => {
    expect(filterPeakCutoff(extractFilter("saw(@pitch) -> lpf_env(1200, 4500)")!)).toBe(5700);
    expect(filterPeakCutoff(extractFilter("saw(@pitch) -> lpf_env(1200, -4500)")!)).toBe(20);
    expect(filterPeakCutoff(extractFilter("saw(@pitch) -> lpf_env(12000, 15000)")!)).toBe(20000);
    expect(filterPeakCutoff(extractFilter("saw(@pitch) -> lpf(1200)")!)).toBeNull();
  });

  it("shades the range between the curve at rest and the curve at the peak", () => {
    const moving = extractFilter("saw(@pitch) -> lpf_env(400, 4000, 0.3)")!;
    const range = filterRangePath(moving, 288, 96);
    expect(range).toMatch(/^M [\d.]+ [\d.]+( L [\d.]+ [\d.]+)+ Z$/);
    const rest = filterResponsePath(moving, 288, 96);
    const peak = filterResponsePath({ ...moving, cutoff: 4400 }, 288, 96);
    // The outline runs along the curve at rest, then back along the curve at the peak.
    expect(range!.startsWith(rest)).toBe(true);
    const lastPeakPoint = peak.slice(peak.lastIndexOf("L ") + 2);
    expect(range).toContain(`L ${lastPeakPoint}`);
    expect(filterRangePath(extractFilter("saw(@pitch) -> lpf_env(400, 0, 0.3)")!, 288, 96)).toBeNull();
    expect(filterRangePath(extractFilter("saw(@pitch) -> lpf(400, 0.3)")!, 288, 96)).toBeNull();
  });
});

describe("the LFO", () => {
  const plain = "saw(@pitch) -> lpf(900, 0.3) -> adsr(0.01, 0.2, 0.7, 0.3)";

  it("reads an LFO in Hz with its shape and each target", () => {
    expect(extractLfo("saw(@pitch) -> lpf(900, 0.3) -> modulate(5hz, \"triangle\", pitch: 0.3, cutoff: 1.5, level: 0.4) -> adsr(0.01, 0.2, 0.7, 0.3)"))
      .toEqual({ rate: { hz: 5 }, shape: "triangle", pitch: 0.3, cutoff: 1.5, level: 0.4, retrigger: true });
  });

  it("reads a rate synced to the tempo as a note length, and a free-running LFO", () => {
    expect(extractLfo("saw(@pitch) -> modulate(1/8, \"square\", level: 1, retrigger: false) -> adsr(0.01, 0.2, 0.7, 0.3)"))
      .toEqual({ rate: { note: "1/8" }, shape: "square", pitch: 0, cutoff: 0, level: 1, retrigger: false });
  });

  it("reads positional targets and the engine's defaults", () => {
    expect(extractLfo("saw(@pitch) -> modulate(3, \"saw\", 0.5, 2, 0.25)"))
      .toEqual({ rate: { hz: 3 }, shape: "saw", pitch: 0.5, cutoff: 2, level: 0.25, retrigger: true });
    expect(extractLfo("saw(@pitch) -> modulate(3)")).toMatchObject({ shape: "sine", pitch: 0, cutoff: 0, level: 0 });
  });

  it("leaves an LFO it cannot show to the code", () => {
    expect(extractLfo("saw(@pitch) -> modulate(rate, \"sine\", pitch: 1)")).toBeNull();
    expect(extractLfo("saw(@pitch) -> modulate(5hz, \"random\", pitch: 1)")).toBeNull();
    expect(extractLfo("saw(@pitch) -> modulate(2bars, \"sine\", pitch: 1)")).toBeNull();
    expect(extractLfo("saw(@pitch) -> modulate(5hz, \"sine\", pitch: depth)")).toBeNull();
    expect(extractLfo(plain)).toBeNull();
  });

  it("adds an LFO in the part every note plays, before the envelope", () => {
    const added = withDefaultLfo(plain);
    expect(added).toBe("saw(@pitch) -> lpf(900, 0.3) -> modulate(5hz, \"sine\", pitch: 0.2) -> adsr(0.01, 0.2, 0.7, 0.3)");
    expect(withDefaultLfo("saw(@pitch)")).toBe("saw(@pitch) -> modulate(5hz, \"sine\", pitch: 0.2)");
    expect(withDefaultLfo(added)).toBe(added);
  });

  it("writes every control as ordinary text and reads the same positions back", () => {
    const base = withDefaultLfo(plain);
    const cases: Lfo[] = [
      { rate: { hz: 0.5 }, shape: "sine", pitch: 0, cutoff: 2, level: 0, retrigger: true },
      { rate: { note: "1/16" }, shape: "square", pitch: 0, cutoff: 0, level: 0.5, retrigger: false },
      { rate: { hz: 6.5 }, shape: "saw", pitch: -0.25, cutoff: 1, level: 0.3, retrigger: true },
    ];
    for (const lfo of cases) {
      const text = withLfo(base, lfo);
      expect(extractLfo(text), text).toEqual(lfo);
    }
    expect(withLfo(base, cases[1]!)).toBe("saw(@pitch) -> lpf(900, 0.3) -> modulate(1/16, \"square\", level: 0.5, retrigger: false) -> adsr(0.01, 0.2, 0.7, 0.3)");
    expect(withLfo(base, cases[2]!)).toBe("saw(@pitch) -> lpf(900, 0.3) -> modulate(6.5hz, \"saw\", pitch: -0.25, cutoff: 1, level: 0.3) -> adsr(0.01, 0.2, 0.7, 0.3)");
  });

  it("keeps typed values inside what the engine takes", () => {
    const text = withLfo(withDefaultLfo(plain), { rate: { hz: 400 }, shape: "sine", pitch: 99, cutoff: -20, level: 3, retrigger: true });
    expect(extractLfo(text)).toEqual({ rate: { hz: 50 }, shape: "sine", pitch: 24, cutoff: -8, level: 1, retrigger: true });
  });

  it("removes the LFO and nothing else", () => {
    expect(withoutLfo(withDefaultLfo(plain))).toBe(plain);
    expect(withoutLfo("saw(@pitch) -> modulate(5hz)")).toBe("saw(@pitch)");
  });

  it("offers the note lengths a musician syncs to", () => {
    expect(LFO_SYNC_LENGTHS).toEqual(["4/1", "2/1", "1/1", "1/2", "1/4", "1/8", "1/16", "1/32"]);
  });

  it("draws the wave the engine plays: every shape starts at its rest and rises", () => {
    expect(lfoValueAt("sine", 0)).toBe(0);
    expect(lfoValueAt("sine", 0.25)).toBeCloseTo(1, 9);
    expect(lfoValueAt("triangle", 0.25)).toBe(1);
    expect(lfoValueAt("triangle", 0.75)).toBe(-1);
    expect(lfoValueAt("saw", 0)).toBe(0);
    expect(lfoValueAt("saw", 0.499)).toBeCloseTo(0.998, 3);
    expect(lfoValueAt("square", 0.1)).toBe(1);
    expect(lfoValueAt("square", 0.6)).toBe(-1);
  });

  it("draws as many cycles as the LFO runs in the picture's time", () => {
    // Two cycles of a square: it falls, rises, falls, and rises at the end
    // into the next cycle.
    const path = lfoWavePath("square", 2, 100, 20);
    const jumps = path.split(" L ").map((p) => Number(p.replace("M ", "").split(" ")[1])).filter((y, i, ys) => i > 0 && Math.abs(y - ys[i - 1]!) > 10);
    expect(jumps.length).toBe(4);
  });
});

describe("parts the editor cannot show", () => {
  const ODD = [
    "saw -> lpf(freq: 1200, res: 0.4) -> adsr(a: 0.01, d: 0.2, s: 0.7, r: 0.3)",
    "pluck(220hz, decay: 0.991, damping: 0.34, excite: 0.84)",
    "supersaw(220hz, 5, 12, 0.62)",
    "my_osc -> lpf_mod(400, my_lfo, 1200, 0.7)",
    "sine(55hz) -> lpf(160hz, 0.08) -> drive(0.8)",
    "fender_rhodes(model: \"mark_i\", drive: 0.2)",
    "mix(saw(@pitch), sine(@pitch * 2)) -> adsr(0.01, 0.1, 0.8, 0.2)",
    "saw(@pitch) -> modulate(rate, \"sine\", pitch: 1) -> adsr(0.01, 0.1, 0.8, 0.2)",
  ];

  it("lists each part it cannot show with its text", () => {
    expect(customStages(ODD[0]!)).toEqual(["saw"]);
    expect(customStages(ODD[1]!)).toEqual(["pluck(220hz, decay: 0.991, damping: 0.34, excite: 0.84)"]);
    expect(customStages(ODD[2]!)).toEqual(["supersaw(220hz, 5, 12, 0.62)"]);
    expect(customStages(ODD[3]!)).toEqual(["my_osc", "lpf_mod(400, my_lfo, 1200, 0.7)"]);
    expect(customStages(ODD[4]!)).toEqual(["drive(0.8)"]);
    expect(customStages(ODD[5]!)).toEqual(["fender_rhodes(model: \"mark_i\", drive: 0.2)"]);
    expect(customStages(ODD[6]!)).toEqual(["mix(saw(@pitch), sine(@pitch * 2))"]);
    expect(customStages(ODD[7]!)).toEqual(["modulate(rate, \"sine\", pitch: 1)"]);
    expect(customStages(plainSound)).toEqual([]);
  });

  it("keeps every odd part byte for byte when a control is used", () => {
    for (const odd of ODD) {
      const withLfoAdded = withDefaultLfo(odd);
      for (const part of customStages(odd)) expect(withLfoAdded, odd).toContain(part);
      expect(withoutLfo(withLfoAdded), odd).toBe(odd);
    }
  });
});

const plainSound = "saw(@pitch) -> lpf_env(1200, 4500, 0.3) -> modulate(5hz, \"sine\", cutoff: 1) -> adsr(0.002, 0.2, 0.0, 0.1)";

describe("every preset in the sound picker", () => {
  it("writes back its own text when each section is written with the values it reads", () => {
    for (const preset of INSTRUMENT_PRESETS) {
      const expr = preset.expression;
      const lfo = extractLfo(expr);
      if (lfo) expect(withLfo(expr, lfo), preset.name).toBe(expr);
      const filter = extractFilter(expr);
      if (filter?.velDepth != null && /lpf_(env|vel)\([^)]*,/.test(expr)) expect(withFilterDepth(expr, filter.velDepth), preset.name).toBe(expr);
      const env = extractEnvelope(expr);
      if (env) expect(withEnvelope(expr, env), preset.name).toBe(expr);
      const blend = extractBlend(expr);
      if (blend) expect(withBlend(expr, blend), preset.name).toBe(expr);
      const voicing = extractVoicing(expr);
      if (voicing) expect(withVoicing(expr, voicing), preset.name).toBe(expr);
      // Reading leaves nothing out: every stage is shown by a section or as custom text.
      expect(customStages(expr).every((part) => expr.includes(part)), preset.name).toBe(true);
    }
  });
});

describe("the second oscillator", () => {
  const plain = "saw(@pitch) -> lpf(900, 0.3) -> adsr(0.01, 0.2, 0.7, 0.3)";

  it("adds a detuned second saw right after the oscillator", () => {
    expect(withDefaultBlend(plain)).toBe("saw(@pitch) -> blend(\"saw\", cents: 7, mix: 0.5) -> lpf(900, 0.3) -> adsr(0.01, 0.2, 0.7, 0.3)");
    const once = withDefaultBlend(plain);
    expect(withDefaultBlend(once)).toBe(once);
  });

  it("reads the wave, the pitch, the mix, the sub and the noise", () => {
    expect(extractBlend("saw(@pitch) -> blend(\"square\", semitones: 7, cents: -5, mix: 0.3, sub: 0.2, noise: 0.05) -> adsr(0.01, 0.2, 0.7, 0.3)"))
      .toEqual({ wave: "square", semitones: 7, cents: -5, mix: 0.3, sub: 0.2, noise: 0.05 });
    expect(extractBlend("saw(@pitch) -> blend(\"sine\", 12, 0, 0.25)")).toEqual({ wave: "sine", semitones: 12, cents: 0, mix: 0.25, sub: 0, noise: 0 });
    expect(extractBlend("saw(@pitch) -> blend(\"triangle\")")).toEqual({ wave: "triangle", semitones: 0, cents: 0, mix: 0.5, sub: 0, noise: 0 });
  });

  it("leaves a blend it cannot show to the code", () => {
    expect(extractBlend("saw(@pitch) -> blend(wave, semitones: 7)")).toBeNull();
    expect(extractBlend("saw(@pitch) -> blend(\"saw\", semitones: interval)")).toBeNull();
    expect(withBlend("saw(@pitch) -> blend(\"saw\", semitones: interval)", { wave: "saw", semitones: 0, cents: 0, mix: 0.5, sub: 0, noise: 0 }))
      .toBe("saw(@pitch) -> blend(\"saw\", semitones: interval)");
    expect(customStages("saw(@pitch) -> blend(\"saw\", semitones: interval)")).toEqual(["blend(\"saw\", semitones: interval)"]);
  });

  it("writes every control as ordinary text and reads the same positions back", () => {
    const base = withDefaultBlend(plain);
    const cases: Blend[] = [
      { wave: "square", semitones: 7, cents: 0, mix: 0.3, sub: 0, noise: 0 },
      { wave: "sine", semitones: -12, cents: 15, mix: 0.6, sub: 0.4, noise: 0.1 },
      { wave: "triangle", semitones: 0, cents: 0, mix: 0, sub: 1, noise: 0 },
    ];
    for (const blend of cases) {
      const text = withBlend(base, blend);
      expect(extractBlend(text), text).toEqual(blend);
    }
    expect(withBlend(base, cases[0]!)).toBe("saw(@pitch) -> blend(\"square\", semitones: 7, mix: 0.3) -> lpf(900, 0.3) -> adsr(0.01, 0.2, 0.7, 0.3)");
    expect(withBlend(base, cases[1]!)).toBe("saw(@pitch) -> blend(\"sine\", semitones: -12, cents: 15, mix: 0.6, sub: 0.4, noise: 0.1) -> lpf(900, 0.3) -> adsr(0.01, 0.2, 0.7, 0.3)");
  });

  it("keeps typed values inside what the engine takes", () => {
    const text = withBlend(withDefaultBlend(plain), { wave: "saw", semitones: 60.4, cents: -300, mix: 2, sub: -1, noise: 0.123 });
    expect(extractBlend(text)).toEqual({ wave: "saw", semitones: 48, cents: -100, mix: 1, sub: 0, noise: 0.12 });
  });

  it("removes the second oscillator and nothing else", () => {
    expect(withoutBlend(withDefaultBlend(plain))).toBe(plain);
  });

  it("draws the summed wave inside the level of one oscillator", () => {
    const loud: Blend = { wave: "square", semitones: 0, cents: 0, mix: 0.5, sub: 1, noise: 1 };
    const samples = blendWaveSamples("saw", loud, 256);
    expect(Math.max(...samples.map(Math.abs))).toBeLessThanOrEqual(1);
    // Half a saw and half a square, a sub and noise, divided by 3.
    const plainMix = blendWaveSamples("saw", { ...loud, sub: 0, noise: 0 }, 256);
    expect(plainMix[32]).toBeCloseTo(0.5 * (2 * (32 / 128) - 1) + 0.5 * 1, 6);
  });
});

describe("adding a filter or an envelope to a sound with a second oscillator or an LFO", () => {
  it("adds the filter after the second oscillator, so both oscillators pass through it", () => {
    expect(withDefaultFilter("saw(@pitch) -> blend(\"saw\", cents: 7, mix: 0.5) -> adsr(0.01, 0.2, 0.7, 0.3)"))
      .toBe("saw(@pitch) -> blend(\"saw\", cents: 7, mix: 0.5) -> lpf(4000, 0.2) -> adsr(0.01, 0.2, 0.7, 0.3)");
  });
  it("adds the envelope after the second oscillator and the LFO, which every note plays", () => {
    expect(withDefaultEnvelope("saw(@pitch) -> blend(\"saw\", cents: 7, mix: 0.5)"))
      .toBe("saw(@pitch) -> blend(\"saw\", cents: 7, mix: 0.5) -> adsr(0.005, 0.1, 0.7, 0.2)");
    expect(withDefaultEnvelope("saw(@pitch) -> lpf(900, 0.3) -> modulate(5hz, \"sine\", cutoff: 1)"))
      .toBe("saw(@pitch) -> lpf(900, 0.3) -> modulate(5hz, \"sine\", cutoff: 1) -> adsr(0.005, 0.1, 0.7, 0.2)");
  });
});

describe("the voices", () => {
  const plain = "saw(@pitch) -> lpf(900, 0.3) -> adsr(0.01, 0.2, 0.7, 0.3)";

  it("reads a sound without a voices stage as poly, with no glide and no unison", () => {
    expect(extractVoicing(plain)).toEqual(POLY);
    expect(POLY).toEqual({ mode: "poly", glide: 0, legatoGlide: false, unison: 1, detune: 0, spread: 0, drift: 0 });
  });

  it("reads the mode, the glide, the unison, the detune, the spread and the drift", () => {
    expect(extractVoicing("saw(@pitch) -> voices(\"legato\", glide: 80ms, legato_glide: true, unison: 3, detune: 20, spread: 0.5, drift: 3) -> adsr(0.01, 0.2, 0.7, 0.3)"))
      .toEqual({ mode: "legato", glide: 0.08, legatoGlide: true, unison: 3, detune: 20, spread: 0.5, drift: 3 });
    expect(extractVoicing("saw(@pitch) -> voices(\"mono\")")).toEqual({ ...POLY, mode: "mono" });
    expect(extractVoicing("saw(@pitch) -> voices(\"mono\", 0.1)")).toEqual({ ...POLY, mode: "mono", glide: 0.1 });
    expect(extractVoicing("saw(@pitch) -> voices(unison: 4, detune: 12)")).toEqual({ ...POLY, unison: 4, detune: 12 });
  });

  it("leaves voices it cannot show to the code", () => {
    for (const odd of [
      "saw(@pitch) -> voices(mode) -> adsr(0.01, 0.2, 0.7, 0.3)",
      "saw(@pitch) -> voices(\"mono\", glide: time) -> adsr(0.01, 0.2, 0.7, 0.3)",
      "saw(@pitch) -> voices(\"drone\") -> adsr(0.01, 0.2, 0.7, 0.3)",
      "saw(@pitch) -> voices(unison: copies) -> adsr(0.01, 0.2, 0.7, 0.3)",
      "saw(@pitch) -> voices(\"mono\", legato_glide: overlap) -> adsr(0.01, 0.2, 0.7, 0.3)",
    ]) {
      expect(extractVoicing(odd), odd).toBeNull();
      expect(withVoicing(odd, { ...POLY, mode: "mono" }), odd).toBe(odd);
      expect(customStages(odd), odd).toEqual([odd.split(" -> ")[1]]);
    }
  });

  it("writes the voices before the envelope, in the part every note plays", () => {
    expect(withVoicing(plain, { ...POLY, mode: "mono" }))
      .toBe("saw(@pitch) -> lpf(900, 0.3) -> voices(\"mono\") -> adsr(0.01, 0.2, 0.7, 0.3)");
    expect(withVoicing("saw(@pitch)", { ...POLY, mode: "legato" })).toBe("saw(@pitch) -> voices(\"legato\")");
  });

  it("writes every control as ordinary text and reads the same positions back", () => {
    const cases: [Voicing, string][] = [
      [{ ...POLY, mode: "mono", glide: 0.08 }, "voices(\"mono\", glide: 80ms)"],
      [{ ...POLY, mode: "legato", glide: 0.25, legatoGlide: true }, "voices(\"legato\", glide: 250ms, legato_glide: true)"],
      [{ ...POLY, glide: 0.12 }, "voices(\"poly\", glide: 120ms)"],
      [{ ...POLY, unison: 4, detune: 20, spread: 0.6 }, "voices(\"poly\", unison: 4, detune: 20, spread: 0.6)"],
      [{ mode: "mono", glide: 0.05, legatoGlide: false, unison: 2, detune: 7, spread: 0, drift: 0 }, "voices(\"mono\", glide: 50ms, unison: 2, detune: 7)"],
      [{ ...POLY, unison: 3, detune: 6, spread: 0.5, drift: 4 }, "voices(\"poly\", unison: 3, detune: 6, spread: 0.5, drift: 4)"],
      [{ ...POLY, drift: 2.5 }, "voices(\"poly\", drift: 2.5)"],
    ];
    let text = plain;
    for (const [voicing, stage] of cases) {
      text = withVoicing(text, voicing);
      expect(text).toBe(`saw(@pitch) -> lpf(900, 0.3) -> ${stage} -> adsr(0.01, 0.2, 0.7, 0.3)`);
      expect(extractVoicing(text), text).toEqual(voicing);
    }
  });

  it("takes the voices stage out when the sound goes back to poly with no glide and no unison", () => {
    const mono = withVoicing(plain, { ...POLY, mode: "mono", glide: 0.08 });
    expect(withVoicing(mono, POLY)).toBe(plain);
  });

  it("writes the detune and the spread only with unison, and the overlap only with a glide", () => {
    expect(withVoicing(plain, { ...POLY, mode: "mono", legatoGlide: true, detune: 30, spread: 1 }))
      .toBe("saw(@pitch) -> lpf(900, 0.3) -> voices(\"mono\") -> adsr(0.01, 0.2, 0.7, 0.3)");
  });

  it("keeps typed values inside what the engine takes", () => {
    const text = withVoicing(plain, { mode: "poly", glide: 99, legatoGlide: false, unison: 12.4, detune: 300, spread: 2, drift: 80 });
    expect(extractVoicing(text)).toEqual({ mode: "poly", glide: 5, legatoGlide: false, unison: 8, detune: 100, spread: 1, drift: 50 });
    expect(extractVoicing(withVoicing(plain, { ...POLY, mode: "mono", glide: 0.0004, unison: 0 }))).toEqual({ ...POLY, mode: "mono" });
  });

  it("keeps the voices in the part every note plays when an envelope is added", () => {
    expect(withDefaultEnvelope("saw(@pitch) -> voices(\"mono\")")).toBe("saw(@pitch) -> voices(\"mono\") -> adsr(0.005, 0.1, 0.7, 0.2)");
  });

  it("places the copies as the engine does: evenly, from the lowest on the left to the highest on the right", () => {
    expect(unisonCopies({ ...POLY, unison: 3, detune: 20, spread: 0.5 })).toEqual([
      { cents: -20, pan: -0.5 },
      { cents: 0, pan: 0 },
      { cents: 20, pan: 0.5 },
    ]);
    expect(unisonCopies({ ...POLY, detune: 20, spread: 1 })).toEqual([{ cents: 0, pan: 0 }]);
  });
});
