import { describe, expect, it } from "vitest";

import { FREQUENCY_FRAME, frequencyDrag, frequencyPicture, frequencyTitle, grabAt, widthAfterWheel } from "./frequencyPicture";
import { LEVEL_FRAME as LEVEL, levelDrag, levelPicture, levelTitle } from "./levelPicture";
import { freqToX, plotHeight, plotWidth } from "./pictureFrame";
import { delayDrag, delayPicture, noteLengthSeconds, reverbPicture } from "./timePicture";
import { noteLengthOf } from "./timeEffects";
import type { EffectSpec } from "./types";

const curve = (param: number, from: number, to: number): EffectSpec["param_automation"] =>
  ({ [param]: [{ beat: 0, value: from }, { beat: 4, value: to }] }) as EffectSpec["param_automation"];
const octave = plotWidth(FREQUENCY_FRAME) / Math.log2(1000);

describe("frequency pictures", () => {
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
    expect(delayPicture({ kind: "delay", params: [0.3629, 0.3, 0.22] }, 124).noteLength).toBe("1/8 dotted");
  });

  it("offer the common note lengths at the tempo, with the one in use marked", () => {
    const quick = delayPicture({ kind: "delay", params: [0.25, 0.3, 0.3] }, 120).quick;
    expect(quick.find((length) => length.current)?.label).toBe("1/8");
    expect(noteLengthSeconds(quick.find((length) => length.label === "1/8 dotted")!.seconds)).toBe(0.375);
    // A half note at 40 BPM is 3 s, longer than the delay can wait.
    expect(delayPicture({ kind: "delay", params: [0.25, 0.3, 0.3] }, 40).quick.map((length) => length.label)).not.toContain("1/2");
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
