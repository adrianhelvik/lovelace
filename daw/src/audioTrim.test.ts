import { describe, it, expect } from "vitest";
import { audioClipMinStartBars, trimAudioLeft, trimAudioRight } from "./audioTrim";
import { parseSampleEdit } from "./warp";

// 120 BPM, 4/4 → 2 seconds per bar. Keeps the arithmetic legible: 1 bar = 2s.
const SPB = 2;
const MIN = 0.0625;

function window(audio: string): [number | null, number | null] {
  const e = parseSampleEdit(audio)!;
  return [e.trimStart, e.trimEnd];
}

describe("trimAudioRight", () => {
  it("shrinks the length and moves only the window END, start fixed", () => {
    // A bare 4-bar (8s) source trimmed to 2 bars (4s) from offset 0.
    const r = trimAudioRight({
      audio: 'file("v.wav")',
      startBars: 4,
      newLengthBars: 2,
      secondsPerBar: SPB,
      minBars: MIN,
      sourceSecs: 8,
    })!;
    expect(r.startBars).toBe(4); // start never moves
    expect(r.lengthBars).toBeCloseTo(2, 9);
    expect(window(r.audio)).toEqual([0, 4]); // END = 2 bars * 2s
  });

  it("clamps the length to what remains of the source after the offset", () => {
    // Offset already 5s into an 8s take → at most 3s (1.5 bars) can be retained,
    // even though the drag asked for 3 bars.
    const r = trimAudioRight({
      audio: 'trim(file("v.wav"), 5, 8)',
      startBars: 0,
      newLengthBars: 3,
      secondsPerBar: SPB,
      minBars: MIN,
      sourceSecs: 8,
    })!;
    expect(r.lengthBars).toBeCloseTo(1.5, 9);
    expect(window(r.audio)).toEqual([5, 8]);
  });

  it("never trims below the minimum span", () => {
    const r = trimAudioRight({
      audio: 'file("v.wav")',
      startBars: 0,
      newLengthBars: 0, // dragged past the start
      secondsPerBar: SPB,
      minBars: MIN,
      sourceSecs: 8,
    })!;
    expect(r.lengthBars).toBeCloseTo(MIN, 9);
  });

  it("preserves outer wrappers on the source expression", () => {
    const r = trimAudioRight({
      audio: 'normalize(file("v.wav"))',
      startBars: 0,
      newLengthBars: 1,
      secondsPerBar: SPB,
      minBars: MIN,
      sourceSecs: 8,
    })!;
    expect(r.audio).toContain("normalize(");
    expect(r.audio).toContain("trim(");
  });
});

describe("trimAudioLeft", () => {
  it("keeps audio anchored: start and window START advance in lockstep", () => {
    // 4-bar (8s) clip starting at bar 4; drag the left edge to bar 6 (=+2 bars,
    // +4s). The offset must advance 4s and the right edge (bar 8) must hold.
    const r = trimAudioLeft({
      audio: 'trim(file("v.wav"), 0, 8)',
      startBars: 4,
      lengthBars: 4,
      newStartBars: 6,
      secondsPerBar: SPB,
      minBars: MIN,
      sourceSecs: 8,
    })!;
    expect(r.startBars).toBeCloseTo(6, 9);
    expect(r.startBars + r.lengthBars).toBeCloseTo(8, 9); // right edge held
    expect(window(r.audio)).toEqual([4, 8]); // START advanced by 4s
  });

  it("extending left reveals earlier material, bounded by the source start", () => {
    // Offset 4s, drag the left edge earlier by 3 bars (6s) — but only 4s of
    // earlier material exists, so the offset floors at 0 and the start moves by
    // just 2 bars.
    const r = trimAudioLeft({
      audio: 'trim(file("v.wav"), 4, 8)',
      startBars: 4,
      lengthBars: 2,
      newStartBars: 1, // -3 bars requested
      secondsPerBar: SPB,
      minBars: MIN,
      sourceSecs: 8,
    })!;
    expect(window(r.audio)[0]).toBeCloseTo(0, 9); // offset floored at source start
    expect(r.startBars).toBeCloseTo(2, 9); // moved only 2 bars, not 3
    expect(r.startBars + r.lengthBars).toBeCloseTo(6, 9); // right edge held
  });

  it("never trims below the minimum span", () => {
    const r = trimAudioLeft({
      audio: 'trim(file("v.wav"), 0, 8)',
      startBars: 0,
      lengthBars: 4,
      newStartBars: 100, // dragged way past the right edge
      secondsPerBar: SPB,
      minBars: MIN,
      sourceSecs: 8,
    })!;
    expect(r.lengthBars).toBeCloseTo(MIN, 9);
  });

  it("returns null for a non-sample expression", () => {
    expect(
      trimAudioLeft({
        audio: "saw(440hz)",
        startBars: 0,
        lengthBars: 1,
        newStartBars: 0.5,
        secondsPerBar: SPB,
        minBars: MIN,
      }),
    ).toBeNull();
  });
});

describe("audioClipMinStartBars", () => {
  it("is where the clip starts when its whole source plays from the start", () => {
    // 3s into the source at 2s a bar: the source starts 1.5 bars earlier.
    expect(audioClipMinStartBars('trim(file("v.wav"), 3, 8)', 4, SPB)).toBeCloseTo(2.5, 9);
  });

  it("agrees with the left-edge trim, which stops at the same bar", () => {
    const audio = 'trim(file("v.wav"), 3, 8)';
    const trimmed = trimAudioLeft({ audio, startBars: 4, lengthBars: 2.5, newStartBars: 0, secondsPerBar: SPB, minBars: MIN, sourceSecs: 8 })!;
    expect(trimmed.startBars).toBeCloseTo(audioClipMinStartBars(audio, 4, SPB)!, 9);
  });

  it("is undefined for an expression that is not a sample", () => {
    expect(audioClipMinStartBars("sine(@pitch)", 4, SPB)).toBeUndefined();
  });
});

describe("trimming a clip that follows the tempo", () => {
  // A loop at 128 BPM in a song at 120 BPM in 4/4: a bar of the clip holds
  // 1.875 s of the take.
  const spb = 2;
  it("keeps a bar of the take per bar of the clip at the right edge", () => {
    const r = trimAudioRight({ audio: 'follow(file("a.wav"), tempo: 128)', startBars: 0, newLengthBars: 1, secondsPerBar: spb, minBars: 0.25, sourceSecs: 10, songBpm: 120 });
    expect(r!.audio).toBe('follow(trim(file("a.wav"), 0, 1.875), tempo: 128)');
    expect(r!.lengthBars).toBeCloseTo(1, 9);
  });

  it("moves the markers with the left edge so each stays on its audio", () => {
    const r = trimAudioLeft({
      audio: 'follow(trim(file("a.wav"), 0, 3.75), tempo: 128, markers: [{ at: 0.5, beat: 1 }, { at: 2, beat: 4 }])',
      startBars: 0, lengthBars: 2, newStartBars: 1, secondsPerBar: spb, minBars: 0.25, sourceSecs: 10, songBpm: 120,
    });
    expect(r!.startBars).toBeCloseTo(1, 9);
    expect(r!.audio).toBe('follow(trim(file("a.wav"), 1.875, 3.75), tempo: 128, markers: [{ at: 0.125, beat: 0 }])');
  });
});
