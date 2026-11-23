import { describe, expect, it } from "vitest";
import { INSTRUMENT_PRESETS } from "./presets";
import { followSoundNames, newTrackName, soundName } from "./trackNames";
import type { Session } from "./types";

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

  it("writes the sound as the sound list writes it", () => {
    expect(newTrackName([], "Drum kit")).toBe("Drum kit 1");
    expect(newTrackName([], "warm pad")).toBe("warm pad 1");
  });
});

describe("a track the person has not renamed", () => {
  const session = (instrument: string, name: string, instruments: { id: number; name: string; expression: string }[] = []): Session => ({
    bpm: 120, time_signature: [4, 4], instruments: instruments as Session["instruments"],
    patterns: instruments.length ? [{ id: 1, name: "Phrase 1", notes: [], length_beats: 4, instrument_id: instruments[0]!.id }] as Session["patterns"] : [],
    tracks: [{ id: 1, name, instrument, clips: instruments.length ? [{ id: 1, start_bars: 0, length_bars: 1, notes: [], pattern_id: 1 }] : [] }],
  });
  const pluck = INSTRUMENT_PRESETS.find((p) => p.name === "Karplus Pluck")!;

  it("follows its own sound's name", () => {
    const before = session("triangle(@pitch)", "Triangle 1");
    const after = { ...before, tracks: [{ ...before.tracks[0]!, instrument: pluck.expression }] };
    expect(followSoundNames(before, after).tracks[0]!.name).toBe("Karplus Pluck 1");
  });

  it("follows the name of the shared sound its phrases play", () => {
    const before = session("", "Triangle 1", [{ id: 4, name: "Triangle", expression: "triangle(@pitch)" }]);
    const after = { ...before, instruments: [{ id: 4, name: "Karplus Pluck", expression: pluck.expression }] } as Session;
    expect(followSoundNames(before, after).tracks[0]!.name).toBe("Karplus Pluck 1");
  });

  it("keeps its name when its sound is edited", () => {
    const sub = INSTRUMENT_PRESETS.find((p) => p.name === "Sub Sine")!;
    const before = session(sub.expression, "Sub Sine 1");
    const square = sub.expression.replace(/^sine\(/, "square(");
    expect(square).not.toBe(sub.expression);
    const after = { ...before, tracks: [{ ...before.tracks[0]!, instrument: square }] };
    expect(followSoundNames(before, after)).toBe(after);
  });

  it("keeps a name the person gave it", () => {
    const before = session("triangle(@pitch)", "Hook");
    const after = { ...before, tracks: [{ ...before.tracks[0]!, instrument: pluck.expression }] };
    expect(followSoundNames(before, after)).toBe(after);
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
