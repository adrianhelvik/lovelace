import { describe, expect, it } from "vitest";

import { addFilePad, addPad, isKit, kitWithFileOnPad, nextFreePitch, padAudition, padFileName, padLabel, parseKit, pitchName, printKit, removePad, updatePad, type Kit } from "./kit";
import { INSTRUMENT_PRESETS, KIT_PRESETS, STARTER_KIT } from "./presets";

const TEXT = `kit {
  C2: pad("Kick", kick(0.72)),
  D2: pad("Snare", noise() -> bpf(1800, 0.5) -> adsr(0.001, 0.18, 0.0, 0.05), level: -3db, pan: -0.2),
  F#2: pad("Closed hat, tight", hat(0.035), note: C5),
}`;

describe("reading a kit", () => {
  it("reads each pad's pitch, name, sound, level, pan and note", () => {
    const kit = parseKit(TEXT)!;
    expect(kit.pads).toEqual([
      { pitch: 36, name: "Kick", sound: "kick(0.72)", levelDb: 0, pan: 0 },
      { pitch: 38, name: "Snare", sound: "noise() -> bpf(1800, 0.5) -> adsr(0.001, 0.18, 0.0, 0.05)", levelDb: -3, pan: -0.2 },
      { pitch: 42, name: "Closed hat, tight", sound: "hat(0.035)", levelDb: 0, pan: 0, note: 72 },
    ]);
  });

  it("writes back what it read", () => {
    expect(printKit(parseKit(TEXT)!)).toBe(TEXT);
  });

  it("reads a sound without pad() as a pad with no name, and numbers as pitches", () => {
    const kit = parseKit("kit { 36: kick(), Bb1: snare(), }")!;
    expect(kit.pads.map((p) => [p.pitch, p.name, p.sound])).toEqual([[34, "", "snare()"], [36, "", "kick()"]]);
    expect(padLabel(kit.pads[0]!)).toBe("A#1");
  });

  it("keeps the stages after the kit", () => {
    const kit = parseKit(`kit { C2: kick() } -> reverb(0.4)`)!;
    expect(kit.after).toBe(" -> reverb(0.4)");
    expect(printKit(kit)).toBe(`kit {\n  C2: kick(),\n} -> reverb(0.4)`);
  });

  it("does not read text it cannot keep", () => {
    expect(parseKit("drum_kit()")).toBeNull();
    expect(parseKit("kit { C2: kick(), C2: snare() }")).toBeNull();
    expect(parseKit("kit { C2: pad(kick()) }")).toBeNull();
    expect(parseKit("kit { C2: kick() } + 1")).toBeNull();
    expect(isKit("  kit {")).toBe(true);
    expect(isKit("kick()")).toBe(false);
  });
});

describe("changing a kit", () => {
  const kit: Kit = { pads: [{ pitch: 36, name: "Kick", sound: "kick()", levelDb: 0, pan: 0 }] };

  it("adds a pad on the row after the highest pad", () => {
    const next = addPad(kit, "Clap", "clap()");
    expect(next.pads.map((p) => [p.pitch, p.name])).toEqual([[36, "Kick"], [37, "Clap"]]);
    expect(nextFreePitch({ pads: [] })).toBe(36);
  });

  it("renames, re-sounds, levels, pans and removes one pad", () => {
    let next = updatePad(kit, 36, { name: "Big kick", sound: "kick(0.9)", levelDb: -6, pan: 0.5 });
    expect(printKit(next)).toBe(`kit {\n  C2: pad("Big kick", kick(0.9), level: -6db, pan: 0.5),\n}`);
    next = removePad(next, 36);
    expect(printKit(next)).toBe("kit {}");
  });

  it("auditions a pad as a kit that plays it on middle C", () => {
    const audition = padAudition({ pitch: 38, name: "Snare", sound: "snare()", levelDb: -3, pan: 0 });
    expect(audition).toBe(`kit {\n  C4: pad("Snare", snare(), level: -3db, note: D2),\n}`);
  });

  it("writes pitches the way the song text does", () => {
    expect([36, 42, 60, 0].map(pitchName)).toEqual(["C2", "F#2", "C4", "C-1"]);
  });
});

describe("the kits of the sound picker", () => {
  it("make a starter kit from the library's own drums, on the General MIDI rows", () => {
    expect(STARTER_KIT.pads.map((p) => [p.pitch, p.name])).toEqual([
      [36, "Kick"], [38, "Snare"], [39, "Clap"], [42, "Closed hat"], [46, "Open hat"],
    ]);
    for (const pad of STARTER_KIT.pads) {
      expect(INSTRUMENT_PRESETS.some((p) => p.category === "Synth Drums" && p.expression === pad.sound), pad.name).toBe(true);
    }
    expect(parseKit(KIT_PRESETS[0]!.expression)).toEqual(STARTER_KIT);
  });

  it("come first among the drums", () => {
    const drums = INSTRUMENT_PRESETS.filter((p) => p.category === "Synth Drums").map((p) => p.name);
    expect(drums.slice(0, 3)).toEqual(["Drum kit", "Punch kit", "GM drum kit"]);
  });
});

describe("a new pad", () => {
  it("plays at the level the kit's other pads share", () => {
    const loud = parseKit(`kit {
  C2: pad("Kick", kick(0.72), level: 4.5db),
  D2: pad("Snare", snare(0.58), level: 4.5db),
}`)!;
    expect(addPad(loud, "Rim", "rim(0.5)").pads.find((p) => p.name === "Rim")!.levelDb).toBe(4.5);
    const plain = parseKit(`kit {
  C2: pad("Kick", kick(0.72)),
}`)!;
    expect(addPad(plain, "Rim", "rim(0.5)").pads.find((p) => p.name === "Rim")!.levelDb).toBe(0);
  });
});

describe("an audio file on a pad", () => {
  const KIT = `kit {
  C2: pad("Kick", kick(0.72), level: -3db),
  D2: snare(0.58),
} -> reverb(0.2)`;

  it("plays the file once at its own pitch, with the pad's name, level and the stages after the kit kept", () => {
    const next = parseKit(kitWithFileOnPad(KIT, 36, '/Samples/Kicks/Deep "808".wav')!)!;
    expect(next.pads[0]).toEqual({ pitch: 36, name: "Kick", sound: 'file("/Samples/Kicks/Deep \\"808\\".wav")', levelDb: -3, pan: 0, note: 60 });
    expect(next.after).toBe(" -> reverb(0.2)");
  });

  it("names a pad without a name after the file", () => {
    const next = parseKit(kitWithFileOnPad(KIT, 38, "/Samples/Snares/Rim 2.aif")!)!;
    expect(next.pads[1]).toMatchObject({ name: "Rim 2", sound: 'file("/Samples/Snares/Rim 2.aif")', note: 60 });
  });

  it("writes the pad as ordinary song text", () => {
    expect(kitWithFileOnPad(KIT, 38, "/s/rim.wav")).toBe(`kit {
  C2: pad("Kick", kick(0.72), level: -3db),
  D2: pad("rim", file("/s/rim.wav"), note: C4),
} -> reverb(0.2)`);
  });

  it("is refused for a sound that is not a kit or a pitch without a pad", () => {
    expect(kitWithFileOnPad("saw(@pitch)", 36, "/a.wav")).toBeNull();
    expect(kitWithFileOnPad(KIT, 40, "/a.wav")).toBeNull();
  });

  it("adds a pad that plays a file on the next free row", () => {
    const next = addFilePad(parseKit(KIT)!, "/Samples/Hats/Open.wav");
    expect(next.pads[2]).toMatchObject({ pitch: 39, name: "Open", sound: 'file("/Samples/Hats/Open.wav")', note: 60, levelDb: -3 });
  });

  it("shows the file's name as the pad's sound", () => {
    expect(padFileName('file("/Samples/Kicks/Deep \\"808\\".wav")')).toBe('Deep "808".wav');
    expect(padFileName("kick(0.72)")).toBeNull();
  });
});
