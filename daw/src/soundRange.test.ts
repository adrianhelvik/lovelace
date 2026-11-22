import { describe, expect, it } from "vitest";
import { INSTRUMENT_PRESETS } from "./presets";
import { openingPitch, soundRange } from "./soundRange";

const preset = (name: string) => INSTRUMENT_PRESETS.find((p) => p.name === name)!;
const note = (pitch: number) => ({ pitch, start_beats: 0, length_beats: 1, velocity: 0.8 });

describe("soundRange", () => {
  it("writes the catalogue kick on the kit's kick row, C2", () => {
    expect(soundRange({ name: "Synth Kick", expression: preset("Synth Kick").expression })).toEqual({
      kind: "drum hit", name: "Synth Kick", pitch: 36,
    });
  });

  it("finds a catalogue drum by its expression after the sound is renamed", () => {
    expect(soundRange({ name: "Boom", expression: preset("Noise Snare").expression })).toMatchObject({ pitch: 38 });
  });

  it("finds a catalogue drum by its name after its expression is edited", () => {
    expect(soundRange({ name: "Noise Hat 2", expression: "noise() -> hpf(9000, 0.4)" })).toMatchObject({
      kind: "drum hit", pitch: 42,
    });
  });

  it("puts every catalogue drum on a kit row", () => {
    const drums = INSTRUMENT_PRESETS.filter((p) => p.category === "Synth Drums" && !/kit\b/i.test(p.name));
    for (const drum of drums) {
      expect(soundRange({ name: drum.name, expression: drum.expression }).kind, drum.name).toBe("drum hit");
    }
  });

  it("shows a kit of sounds as one row per pad, in pitch order", () => {
    expect(soundRange({ name: "Drum kit", expression: preset("Drum kit").expression })).toEqual({
      kind: "kit",
      pads: [
        { pitch: 36, name: "Kick" }, { pitch: 38, name: "Snare" }, { pitch: 39, name: "Clap" },
        { pitch: 42, name: "Closed hat" }, { pitch: 46, name: "Open hat" },
      ],
    });
    expect(soundRange({ name: "GM drum kit", expression: "drum_kit()" })).toEqual({ kind: "kit" });
  });

  it("judges a sound the catalogue lacks by the words in its name", () => {
    expect(soundRange({ name: "My Open Hat", expression: "noise()" })).toMatchObject({ pitch: 46 });
    expect(soundRange({ name: "Deep Sub", expression: "sine(@pitch)" })).toEqual({ kind: "notes", low: 24, high: 48 });
  });

  it("opens a catalogue bass between C1 and C3 and a lead from C4", () => {
    expect(soundRange({ name: "Saw Bass", expression: preset("Saw Bass").expression })).toEqual({ kind: "notes", low: 24, high: 48 });
    expect(soundRange({ name: "Bright Saw", expression: preset("Bright Saw").expression })).toEqual({ kind: "notes", low: 60, high: 84 });
  });

  it("does not take a bass with 'kick' nowhere in it for a drum", () => {
    expect(soundRange({ name: "Wobble Bass", expression: preset("Wobble Bass").expression }).kind).toBe("notes");
  });

  it("treats a drum kit as a kit, not one drum", () => {
    expect(soundRange({ name: "Drums", expression: "drum_kit()" })).toEqual({ kind: "kit" });
  });
});

describe("openingPitch", () => {
  it("opens an empty phrase on its sound's rows", () => {
    expect(openingPitch([], { kind: "notes", low: 24, high: 48 }, 38)).toBe(36);
    expect(openingPitch([], { kind: "drum hit", name: "Synth Kick", pitch: 36 }, 38)).toBe(36);
    expect(openingPitch([], { kind: "kit" }, 38)).toBe(38);
  });

  it("opens a phrase with notes on its notes", () => {
    expect(openingPitch([note(70), note(74)], { kind: "notes", low: 24, high: 48 }, 38)).toBe(72);
  });
});
