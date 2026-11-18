import { describe, expect, it } from "vitest";
import { INSTRUMENT_PRESETS } from "./presets";
import { newTrackName, soundName } from "./trackNames";

const tracks = (...names: string[]) => names.map((name) => ({ name }));

describe("newTrackName names a new track after its sound", () => {
  it("numbers the first track of a sound 1", () => {
    expect(newTrackName([], "Piano")).toBe("Piano 1");
  });

  it("takes the lowest number no other track of that sound uses", () => {
    expect(newTrackName(tracks("Piano 1", "Piano 2"), "Piano")).toBe("Piano 3");
    expect(newTrackName(tracks("Piano 2"), "Piano")).toBe("Piano 1");
  });

  it("never repeats a name, ignoring case", () => {
    expect(newTrackName(tracks("piano 1"), "Piano")).toBe("Piano 2");
  });

  it("counts each sound on its own", () => {
    expect(newTrackName(tracks("Piano 1", "Bass 1"), "Bass")).toBe("Bass 2");
  });

  it("writes the sound in title case", () => {
    expect(newTrackName([], "warm pad")).toBe("Warm Pad 1");
    expect(newTrackName([], "Custom sound")).toBe("Custom Sound 1");
  });
});

describe("soundName reads a sound's name from its expression", () => {
  it("uses the preset name when the expression is a preset", () => {
    const preset = INSTRUMENT_PRESETS[0]!;
    expect(soundName(preset.expression)).toBe(preset.name);
  });

  it("calls a drum kit Drums", () => {
    expect(soundName("drum_kit()")).toBe("Drums");
  });

  it("uses the file name of a sample, without folder or extension", () => {
    expect(soundName('file("/Users/me/Samples/kick_deep.wav") -> adsr(0.0, 0.0, 1.0, 0.1)')).toBe("kick_deep");
  });

  it("falls back to the oscillator, then to Synth", () => {
    expect(soundName("saw(@pitch) -> lpf(800, 0.5)")).toBe("Saw");
    expect(soundName("fm(@pitch, 2, 3)")).toBe("Synth");
  });
});
