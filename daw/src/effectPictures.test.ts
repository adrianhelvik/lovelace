import { describe, expect, it } from "vitest";

import { FREQUENCY_FRAME, frequencyDrag, frequencyPicture, frequencyRange, frequencyTitle, grabAt, widthAfterWheel } from "./frequencyPicture";
import { addModulator } from "./modulators";
import { LEVEL_FRAME as LEVEL, levelDrag, levelPicture, levelTitle } from "./levelPicture";
import { freqToX, plotHeight, plotWidth } from "./pictureFrame";
import { DELAY_SPAN_SECONDS, TIME_FRAME, delayDrag, delayFollowChanges, delayHidesParam, delayPicture, reverbPicture } from "./timePicture";
import { NOTE_LENGTHS, noteLengthOf } from "./timeEffects";
import type { EffectSpec } from "./types";

const curve = (param: number, from: number, to: number): EffectSpec["param_automation"] =>
  ({ [param]: [{ beat: 0, value: from }, { beat: 4, value: to }] }) as EffectSpec["param_automation"];
const octave = plotWidth(FREQUENCY_FRAME) / Math.log2(1000);

describe("frequency pictures", () => {
  it("draw a filter's response at both ends of a modulator's swing, and the area between", () => {
    const range = frequencyRange(addModulator({ kind: "lpf", params: [1000, 0] }, 0))!;
    expect(range.low).toBe(frequencyPicture({ kind: "lpf", params: [500, 0] }).curve);
    expect(range.high).toBe(frequencyPicture({ kind: "lpf", params: [2000, 0] }).curve);
    expect(range.area.startsWith(range.low)).toBe(true);
    expect(range.area.endsWith("Z")).toBe(true);
  });

  it("draw no swing for a filter that no modulator moves", () => {
    expect(frequencyRange({ kind: "lpf", params: [1000, 0] })).toBeNull();
    expect(frequencyRange(addModulator({ kind: "multiband", params: [120, 1000, 6000, -20, -20, -22, -26, 1.5, 0.02, 0.2, 0, 6] }, 0))).toBeNull();
  });

  it("put a filter's handle at its cutoff, on the curve", () => {
    const picture = frequencyPicture({ kind: "lpf", params: [1000, 0] });
    const [handle] = picture.handles;
    expect(handle!.x).toBeCloseTo(freqToX(FREQUENCY_FRAME, 1000));
    // A Butterworth low-pass is 3 dB down at its cutoff.
    const zero = picture.levelGrid.find((line) => line.label === "0")!.y;
    const dbPerUnit = 72 / plotHeight(FREQUENCY_FRAME);
    expect((handle!.y - zero) * dbPerUnit).toBeCloseTo(3, 0);
  });

  it("move the cutoff an octave per octave of drag, and the resonance up as the pointer goes up", () => {
    const lpf: EffectSpec = { kind: "lpf", params: [1000, 0.4] };
    const grab = grabAt(frequencyPicture(lpf), freqToX(FREQUENCY_FRAME, 1000), 40)!;
    const changes = new Map(frequencyDrag(lpf, grab, octave, -plotHeight(FREQUENCY_FRAME) / 4));
    expect(changes.get(0)).toBe(2000);
    expect(changes.get(1)).toBe(0.65);
  });

  it("keep a dragged value inside its setting's range", () => {
    const lpf: EffectSpec = { kind: "lpf", params: [1000, 0.9] };
    const grab = grabAt(frequencyPicture(lpf), 0, 0)!;
    const changes = new Map(frequencyDrag(lpf, grab, 20 * octave, -500));
    expect(changes.get(0)).toBe(18000);
    expect(changes.get(1)).toBe(1);
  });

  it("move a bell's gain with the dB axis, so the handle follows the pointer", () => {
    const bell: EffectSpec = { kind: "eq_peak", params: [1000, 0, 1] };
    const grab = grabAt(frequencyPicture(bell), 0, 0)!;
    const changes = new Map(frequencyDrag(bell, grab, 0, -plotHeight(FREQUENCY_FRAME) / 4));
    expect(changes.get(1)).toBe(12);
  });

  it("grab the shelf nearest the pointer", () => {
    const shelf: EffectSpec = { kind: "eq", params: [120, 6, 8000, -4] };
    const picture = frequencyPicture(shelf);
    const grab = grabAt(picture, freqToX(FREQUENCY_FRAME, 7000), 50)!;
    expect(new Map(frequencyDrag(shelf, grab, octave, 0)).get(2)).toBe(16000);
  });

  it("set a bell's width with an Alt drag and with the wheel, narrower going up", () => {
    const bell: EffectSpec = { kind: "eq_peak", params: [1000, 6, 1] };
    const grab = grabAt(frequencyPicture(bell), 0, 0)!;
    const changes = new Map(frequencyDrag(bell, grab, 40, -30, true));
    expect(changes.get(2)).toBe(2);
    expect(changes.has(0)).toBe(false);
    expect(widthAfterWheel(bell, -300)).toEqual([2, 2]);
  });

  it("set a band-pass's Q by ratio, narrower going up, inside 0.1 to 20", () => {
    const bpf: EffectSpec = { kind: "bpf", params: [1000, 1] };
    const grab = grabAt(frequencyPicture(bpf), 0, 0)!;
    expect(new Map(frequencyDrag(bpf, grab, 0, -30)).get(1)).toBe(2);
    expect(new Map(frequencyDrag(bpf, grab, 0, 60)).get(1)).toBe(0.25);
    expect(new Map(frequencyDrag(bpf, grab, 0, -1000)).get(1)).toBe(20);
    expect(new Map(frequencyDrag({ kind: "bpf", params: [1000, 0] }, grab, 0, 0)).get(1)).toBe(0.1);
    expect(frequencyTitle(bpf)).toContain("set the Q");
  });

  it("leave a value that a curve sets where it is, and say so", () => {
    const lpf: EffectSpec = { kind: "lpf", params: [1000, 0.4], param_automation: curve(0, 500, 4000) };
    const grab = grabAt(frequencyPicture(lpf), 0, 0)!;
    const changes = frequencyDrag(lpf, grab, octave, -20);
    expect(changes.map(([param]) => param)).toEqual([1]);
    expect(frequencyTitle(lpf)).toContain("A curve sets the cutoff.");
    const bell: EffectSpec = { kind: "eq_peak", params: [1000, 6, 1], param_automation: curve(2, 1, 4) };
    expect(widthAfterWheel(bell, -300)).toBeNull();
  });

  it("show a multiband compressor's crossovers as lines between four bands", () => {
    const picture = frequencyPicture({ kind: "multiband", params: [120, 1000, 6000, -20, -20, -22, -26, 1.5, 0.02, 0.2, 0, 6] });
    expect(picture.curve).toBeNull();
    expect(picture.bands.map((band) => band.label)).toEqual(["Low", "Low mid", "High mid", "High"]);
    expect(picture.bands[1]!.left).toBeCloseTo(freqToX(FREQUENCY_FRAME, 120));
    const grab = grabAt(picture, freqToX(FREQUENCY_FRAME, 950), 50)!;
    expect(frequencyDrag({ kind: "multiband", params: [120, 1000, 6000] }, grab, octave, 0)).toEqual([[1, 2000]]);
  });
});

describe("level pictures", () => {
  it("move a compressor's threshold across with the input axis", () => {
    const comp: EffectSpec = { kind: "compress", params: [-20, 4, 0.01, 0.1] };
    const picture = levelPicture(comp)!;
    expect(picture.handle.axis).toBe("across");
    expect(levelDrag(comp, picture, plotWidth(LEVEL) / 6, 0)).toEqual([0, -10]);
  });

  it("move a limiter's ceiling up and down", () => {
    const limit: EffectSpec = { kind: "limit", params: [-6, 0.05] };
    const picture = levelPicture(limit)!;
    expect(picture.handle.axis).toBe("up");
    expect(levelDrag(limit, picture, 0, -plotHeight(LEVEL) / 12)).toEqual([0, -1]);
  });

  it("leave a threshold that a curve sets where it is", () => {
    const gate: EffectSpec = { kind: "gate", params: [-36, 0.004, 0.08], param_automation: curve(0, -40, -30) };
    expect(levelDrag(gate, levelPicture(gate)!, 30, 0)).toBeNull();
    expect(levelTitle(gate)).toContain("A curve sets the threshold.");
  });

  it("raise the top of the output axis by the makeup gain", () => {
    expect(levelPicture({ kind: "compress", params: [-20, 4, 0.01, 0.1, 9] })!.outMax).toBe(12);
  });
});

describe("time pictures", () => {
  it("name a delay time by its note length at the song's tempo", () => {
    expect(noteLengthOf(0.3629, 124)?.label).toBe("1/8 dotted");
    expect(noteLengthOf(0.5, 120)?.label).toBe("1/4");
    expect(noteLengthOf(0.41, 120)).toBeNull();
    expect(delayPicture({ kind: "delay", params: [0.3629, 0.3, 0.22] }, 124)).toMatchObject({ follows: false, noteLength: "1/8 dotted" });
  });

  it("offer the note lengths from 1/32 to 1/1, plain, dotted and as triplets", () => {
    expect(NOTE_LENGTHS).toHaveLength(18);
    expect(NOTE_LENGTHS[0]).toEqual({ label: "1/32 triplet", beats: 1 / 12 });
    expect(NOTE_LENGTHS[NOTE_LENGTHS.length - 1]).toEqual({ label: "1/1 dotted", beats: 6 });
    expect(NOTE_LENGTHS.find((length) => length.label === "1/8 dotted")!.beats).toBe(0.75);
  });

  it("label a delay that follows the tempo by its note length, with its milliseconds at the tempo", () => {
    const delay: EffectSpec = { kind: "delay", params: [0.25, 0.3, 0.22, 0.75] };
    const at124 = delayPicture(delay, 124);
    expect([at124.follows, at124.noteLength, at124.time]).toEqual([true, "1/8 dotted", "363 ms"]);
    expect(delayPicture(delay, 100).time).toBe("450 ms");
    // A song text writes a triplet to a millionth of a beat.
    expect(delayPicture({ kind: "delay", params: [0.25, 0.3, 0.22, 0.333333] }, 120).noteLength).toBe("1/8 triplet");
  });

  it("move the echoes of a delay that follows the tempo with the tempo", () => {
    const quarter: EffectSpec = { kind: "delay", params: [0.25, 0, 1, 1] };
    const first = (bpm: number) => delayPicture(quarter, bpm).echoes[0]!.x;
    expect(first(60) - TIME_FRAME.left).toBeCloseTo(2 * (first(120) - TIME_FRAME.left));
    const free: EffectSpec = { kind: "delay", params: [0.25, 0, 1] };
    expect(delayPicture(free, 60).echoes[0]!.x).toBeCloseTo(delayPicture(free, 120).echoes[0]!.x);
  });

  it("say when a note length is longer than the delay holds", () => {
    const picture = delayPicture({ kind: "delay", params: [0.25, 0.3, 0.3, 6] }, 60);
    expect([picture.time, picture.tooLong]).toEqual(["2.00 s", true]);
  });

  it("offer the common note lengths only for a delay that follows the tempo, with the one in use marked", () => {
    const quick = delayPicture({ kind: "delay", params: [0.25, 0.3, 0.3, 0.5] }, 120).quick;
    expect(quick.find((length) => length.current)?.label).toBe("1/8");
    expect(quick.find((length) => length.label === "1/8 dotted")).toMatchObject({ beats: 0.75, seconds: 0.375 });
    expect(delayPicture({ kind: "delay", params: [0.25, 0.3, 0.3] }, 120).quick).toEqual([]);
  });

  it("keep the echoes where they are when the following is turned on or off", () => {
    expect(delayFollowChanges({ kind: "delay", params: [0.375, 0.3, 0.3] }, true, 120)).toEqual([[3, 0.75]]);
    // A time that is no note length starts at 1/8 dotted.
    expect(delayFollowChanges({ kind: "delay", params: [0.41, 0.3, 0.3] }, true, 120)).toEqual([[3, 0.75]]);
    expect(delayFollowChanges({ kind: "delay", params: [0.1, 0.3, 0.3, 0.5] }, false, 120)).toEqual([[0, 0.25], [3, 0]]);
    expect(delayFollowChanges({ kind: "delay", params: [0.1, 0.3, 0.3, 0.75] }, false, 124)).toEqual([[0, 0.3629], [3, 0]]);
  });

  it("pick the nearest note length when a delay that follows the tempo is dragged across", () => {
    const delay: EffectSpec = { kind: "delay", params: [0.1, 0.3, 0.3, 0.5] };
    const quarterSecond = (0.25 * plotWidth(TIME_FRAME)) / DELAY_SPAN_SECONDS;
    expect(new Map(delayDrag(delay, quarterSecond, 0, 120)).get(3)).toBe(1);
    expect(new Map(delayDrag(delay, quarterSecond, 0, 120)).has(0)).toBe(false);
  });

  it("leave the note length to the picture, and the free time out while the delay follows the tempo", () => {
    const following: EffectSpec = { kind: "delay", params: [0.1, 0.3, 0.3, 0.5] };
    expect([0, 1, 2, 3].map((param) => delayHidesParam(following, param))).toEqual([true, false, false, true]);
    expect(delayHidesParam({ kind: "delay", params: [0.1, 0.3, 0.3, 0] }, 0)).toBe(false);
  });

  it("space the echoes by the delay time and make each quieter by the feedback", () => {
    const picture = delayPicture({ kind: "delay", params: [0.5, 0.5, 1] }, 120);
    expect(picture.dry).toBeNull();
    const [first, second, third] = picture.echoes;
    expect(second!.x - first!.x).toBeCloseTo(third!.x - second!.x, 0);
    expect(second!.y).toBeGreaterThan(first!.y);
  });

  it("move the delay time across and the feedback up, except a value a curve sets", () => {
    const delay: EffectSpec = { kind: "delay", params: [0.25, 0.3, 0.3] };
    expect(new Map(delayDrag(delay, 0, 0)).get(0)).toBe(0.25);
    expect(new Map(delayDrag(delay, 0, -10)).get(1)).toBeGreaterThan(0.3);
    expect(delayDrag({ ...delay, param_automation: curve(0, 0.2, 0.4) }, 30, 0).map(([param]) => param)).toEqual([1]);
  });

  it("draw a longer reverb tail for a larger size, and a shorter top end for more damping", () => {
    const small = reverbPicture({ kind: "reverb", params: [0.2, 0.5, 0.3] });
    const large = reverbPicture({ kind: "reverb", params: [1, 0.5, 0.3] });
    expect(large.lowSeconds).toBeGreaterThan(small.lowSeconds * 10);
    expect(large.span).toBeGreaterThan(small.span);
    const damped = reverbPicture({ kind: "reverb", params: [0.6, 1, 0.3] });
    expect(damped.highSeconds).toBeCloseTo(damped.lowSeconds * 0.15);
  });
});
