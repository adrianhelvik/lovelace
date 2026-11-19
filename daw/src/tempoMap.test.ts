import { describe, expect, it } from "vitest";
import { beatAtSample, createTempoMap, sameTiming, tempoMapOf } from "./tempoMap";
import type { TempoChange } from "./types";

// The numbers match the tests in daw/src-tauri/src/tempo_map.rs, so the page
// and the engine agree on where every beat falls.

const change = (bar: number, bpm: number): TempoChange => ({ bar, bpm });
const close = (actual: number, expected: number) => expect(Math.abs(actual - expected)).toBeLessThan(1e-9);

describe("createTempoMap", () => {
  it("keeps one tempo for a song without changes", () => {
    const map = createTempoMap(120, 4, []);
    close(map.secondsAt(0), 0);
    close(map.secondsAt(8), 4);
    close(map.beatAt(4), 8);
    close(map.beatAt(0.25), 0.5);
  });

  it("slows the beats after a change to a slower tempo", () => {
    // 4/4 at 120 BPM, then 60 BPM from bar 2 (beat 8, 4 seconds in).
    const map = createTempoMap(120, 4, [change(2, 60)]);
    close(map.secondsAt(4), 2);
    close(map.secondsAt(12), 8);
    close(map.beatAt(2), 4);
    close(map.beatAt(8), 12);
  });

  it("puts a position exactly at a change where the old tempo ends", () => {
    const map = createTempoMap(120, 4, [change(2, 60)]);
    close(map.secondsAt(8), 4);
    close(map.beatAt(4), 8);
    close(map.secondsAt(8.25), 4.25);
    close(map.beatAt(4.25), 8.25);
  });

  it("adds several changes up in bar order, whatever order they are listed in", () => {
    // 3/4. 90 BPM for bar 0, 180 BPM for bars 1 to 2, 60 BPM from bar 3.
    const map = createTempoMap(90, 3, [change(3, 60), change(1, 180)]);
    close(map.secondsAt(3), 2);
    close(map.secondsAt(9), 4);
    close(map.secondsAt(10), 5);
    close(map.beatAt(2), 3);
    close(map.beatAt(3), 6);
    close(map.beatAt(4), 9);
    close(map.beatAt(6.5), 11.5);
  });

  it("converts beats to seconds and back to the same place", () => {
    const map = createTempoMap(137, 4, [change(1, 71), change(5, 200), change(9, 95.5)]);
    for (let step = 0; step < 200; step++) {
      const beat = step * 0.37;
      close(map.beatAt(map.secondsAt(beat)), beat);
    }
  });

  it("starts a change at its bar rounded like the render", () => {
    const rounded = createTempoMap(120, 4, [change(2, 60)]);
    const fractional = createTempoMap(120, 4, [change(1.6, 60)]);
    for (const beat of [0, 3, 6.4, 8, 9, 20]) close(fractional.secondsAt(beat), rounded.secondsAt(beat));
  });

  it("rounds a change at half a bar up, as Rust's round does", () => {
    const half = createTempoMap(120, 4, [change(1.5, 60)]);
    // The change starts at bar 2 (beat 8, 4 seconds in), not at bar 1.
    close(half.secondsAt(8), 4);
    close(half.secondsAt(9), 5);
  });

  it("sets the starting tempo with a change at bar 0", () => {
    const map = createTempoMap(120, 4, [change(0, 60)]);
    close(map.secondsAt(4), 4);
  });

  it("sets the starting tempo with a change before bar 0", () => {
    const map = createTempoMap(120, 4, [change(-2, 60)]);
    close(map.secondsAt(4), 4);
  });

  it("lets the last listed change for a bar win", () => {
    const map = createTempoMap(120, 4, [change(1, 60), change(1, 240)]);
    close(map.secondsAt(8), 2 + 1);
  });

  it("counts positions before the start as the start", () => {
    const map = createTempoMap(120, 4, [change(1, 60)]);
    close(map.secondsAt(-3), 0);
    close(map.beatAt(-1), 0);
  });

  it("plays a tempo of zero as one beat per minute", () => {
    close(createTempoMap(0, 4, []).secondsAt(1), 60);
    expect(Number.isFinite(createTempoMap(Number.NaN, 4, []).secondsAt(1))).toBe(true);
  });

  it("rounds frames to the nearest whole frame", () => {
    const map = createTempoMap(120, 4, [change(2, 60)]);
    expect(map.frameAt(12, 44_100)).toBe(8 * 44_100);
    // At 120 BPM a beat is half a second, so 2.6 frames of time is 5.2 / 44 100 beats.
    expect(map.frameAt(5.2 / 44_100, 44_100)).toBe(3);
    expect(map.frameAt(4.8 / 44_100, 44_100)).toBe(2);
  });

  it("ignores a change whose bar is not a number", () => {
    const map = createTempoMap(120, 4, [change(Number.NaN, 60)]);
    close(map.secondsAt(8), 4);
  });
});

describe("tempoMapOf", () => {
  it("counts bars in the song's starting meter", () => {
    const map = tempoMapOf({ bpm: 90, time_signature: [3, 4], tempo_changes: [change(3, 60), change(1, 180)] });
    close(map.secondsAt(10), 5);
  });

  it("reads a song without tempo changes at one tempo", () => {
    const map = tempoMapOf({ bpm: 120, time_signature: [4, 4] });
    close(map.beatAt(4), 8);
  });
});

describe("beatAtSample", () => {
  it("reads interleaved stereo samples at 120 BPM", () => {
    const map = createTempoMap(120, 4, []);
    // 120 BPM is half a second a beat: 22 050 frames, 44 100 stereo samples.
    close(beatAtSample(map, 44_100, 2, 44_100), 1);
    close(beatAtSample(map, 88_200, 2, 44_100), 2);
    expect(beatAtSample(map, 0, 2, 44_100)).toBe(0);
  });

  it("reads a position after a tempo change through the map", () => {
    const map = createTempoMap(120, 4, [change(2, 60)]);
    // 8 seconds in is beat 12: 8 beats in 4 seconds, then 4 beats in 4 seconds.
    close(beatAtSample(map, 8 * 44_100 * 2, 2, 44_100), 12);
  });

  it("gives beat 0 when the engine reports no channels or no sample rate", () => {
    const map = createTempoMap(120, 4, []);
    expect(beatAtSample(map, 44_100, 0, 44_100)).toBe(0);
    expect(beatAtSample(map, 44_100, 2, 0)).toBe(0);
  });
});

describe("sameTiming", () => {
  it("tells apart songs whose tempo changes differ", () => {
    const base = { bpm: 120, time_signature: [4, 4] as [number, number] };
    expect(sameTiming(base, { ...base, tempo_changes: [] })).toBe(true);
    expect(sameTiming(base, { ...base, tempo_changes: [change(2, 60)] })).toBe(false);
    expect(sameTiming({ ...base, tempo_changes: [change(2, 60)] }, { ...base, tempo_changes: [change(2, 60)] })).toBe(true);
    expect(sameTiming({ ...base, tempo_changes: [change(2, 60)] }, { ...base, tempo_changes: [change(2, 70)] })).toBe(false);
  });
});
