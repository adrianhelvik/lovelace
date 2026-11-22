import { describe, expect, it } from "vitest";
import { INSTRUMENT_PRESETS, synthesisType } from "./presets";

describe("synthesisType", () => {
  it("classifies by the leading call", () => {
    expect(synthesisType("saw(@pitch) -> lpf(800, 0.5)").id).toBe("subtractive");
    expect(synthesisType("fm(sine(@pitch), sine(@pitch * 14), 120)").id).toBe("fm");
    expect(synthesisType("wavetable(@pitch, 0.75) -> lpf(2800, 0.4)").id).toBe("wavetable");
    expect(synthesisType("wavetable_mod(@pitch, lfo(0.2hz), 0.5)").id).toBe("wavetable");
    expect(synthesisType("pluck(@pitch) -> adsr(0.001, 0.4, 0.0, 0.3)").id).toBe("physical");
    expect(synthesisType("glottal(@pitch, 0.2, 0.6) -> formant(0.3, 0.0)").id).toBe("vocal");
    expect(synthesisType("noise() -> hpf(8000, 0.4)").id).toBe("noise");
    expect(synthesisType("supersaw(@pitch, 7, 25, 0.7)").id).toBe("supersaw");
  });

  it("tolerates leading whitespace and falls back to custom", () => {
    expect(synthesisType("  sine(@pitch)").id).toBe("subtractive");
    expect(synthesisType("").id).toBe("custom");
    expect(synthesisType("myWeirdSynth").id).toBe("custom");
  });

  it("every built-in preset classifies as a non-custom family", () => {
    for (const p of INSTRUMENT_PRESETS) {
      expect(synthesisType(p.expression).id, `${p.name}: ${p.expression}`).not.toBe("custom");
    }
  });

  it("preset names that claim a synthesis family contain it", () => {
    // The honesty rule: a preset called "FM …" must actually be FM, etc.
    for (const p of INSTRUMENT_PRESETS) {
      if (/^FM\b/.test(p.name)) {
        expect(synthesisType(p.expression).id, p.name).toBe("fm");
      }
      if (/^Noise\b/.test(p.name)) {
        expect(synthesisType(p.expression).id, p.name).toBe("noise");
      }
    }
  });

  it("preset names are unique across the library", () => {
    const seen = new Set<string>();
    for (const p of INSTRUMENT_PRESETS) {
      expect(seen.has(p.name), `duplicate preset name: ${p.name}`).toBe(false);
      seen.add(p.name);
    }
  });
});

describe("saving a sound as a preset", async () => {
  const { saveSoundAsPreset, userPresetList, removeUserPreset } = await import("./presets");
  it("keeps the sound, lists it at once, and says where to find it", () => {
    const notice = saveSoundAsPreset("  Glass Keys ", "sine(@pitch)");
    expect(notice).toBe("Saved “Glass Keys”. Find it under Your sounds in the sound picker.");
    expect(userPresetList().map((p) => p.name)).toContain("Glass Keys");
    removeUserPreset("Glass Keys");
    expect(userPresetList().map((p) => p.name)).not.toContain("Glass Keys");
  });
});

describe("the picture on a sound's tile", async () => {
  const { presetTileIcon, KIT_PRESETS } = await import("./presets");
  it("draws a drum for both kits and for a drum voice", () => {
    for (const kit of KIT_PRESETS) expect(presetTileIcon(kit.expression)).toEqual({ kind: "drum" });
    expect(presetTileIcon("kick(0.5)")).toEqual({ kind: "drum" });
  });
  it("draws the wave of a plain oscillator, and two letters for the rest", () => {
    expect(presetTileIcon("saw(@pitch) -> lpf(800)")).toEqual({ kind: "wave", wave: "saw" });
    expect(presetTileIcon("fm(@pitch, 2, 300)")).toEqual({ kind: "text", text: "FM" });
  });
});
