import { describe, expect, it } from "vitest";
import { INSTRUMENT_PRESETS } from "./presets";
import { soundPhrase } from "./soundPhrases";

const preset = (name: string) => INSTRUMENT_PRESETS.find((p) => p.name === name)!;
const phraseOf = (name: string) => soundPhrase(preset(name).expression, preset(name).category);

describe("the phrase a sound plays in the picker", () => {
  it("plays a bass below C3, where a bass is heard", () => {
    const { notes } = phraseOf("Sub Sine");
    expect(Math.max(...notes.map((n) => n.pitch))).toBeLessThan(48);
  });

  it("holds a chord on a pad", () => {
    const { notes } = phraseOf("Glass Pad");
    expect(notes.length).toBeGreaterThanOrEqual(3);
    expect(new Set(notes.map((n) => n.start_beats)).size).toBe(1);
  });

  it("plays a beat on the rows a kit has", () => {
    const kit = preset("Drum kit");
    const { notes, label } = soundPhrase(kit.expression, kit.category);
    expect(label).toBe("a beat");
    expect(new Set(notes.map((n) => n.pitch))).toEqual(new Set([36, 38, 42]));
  });

  it("gives every sound in the library a phrase that ends before its length", () => {
    for (const p of INSTRUMENT_PRESETS) {
      const { notes, lengthBeats } = soundPhrase(p.expression, p.category);
      expect(notes.length, p.name).toBeGreaterThan(0);
      expect(Math.max(...notes.map((n) => n.start_beats + n.length_beats)), p.name).toBeLessThan(lengthBeats);
    }
  });
});
