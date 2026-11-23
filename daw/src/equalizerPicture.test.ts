import { describe, expect, it } from "vitest";
import { frequencyResponse, equalizerBandResponse } from "./effectResponse";
import { BANDS, EQUALIZER_KIND, bandParams } from "./equalizer";
import {
  EQUALIZER_FRAME, bandAt, bandChips, bandEditor, bandSwitched, equalizerDrag, equalizerPicture, equalizerTitle, firstBand, shapeAfterWheel,
} from "./equalizerPicture";
import { FREQUENCY_FRAME } from "./frequencyPicture";
import { dbToY, freqToX, plotHeight, plotWidth } from "./pictureFrame";
import type { EffectSpec } from "./types";

const F = EQUALIZER_FRAME;

function eq(changes: [band: number, value: "freq" | "level" | "shape" | "on", to: number][] = []): EffectSpec {
  const params = BANDS.flatMap((band) => [band.freq, band.level, band.shape, band.on ? 1 : 0]);
  for (const [band, value, to] of changes) params[bandParams(band)[value]] = to;
  return { kind: EQUALIZER_KIND, params, enabled: true };
}

/** `effect` with a curve on stored number `param`. */
function automated(effect: EffectSpec, param: number): EffectSpec {
  return { ...effect, param_automation: { [param]: [{ beat: 0, value: 0 }, { beat: 4, value: 1 }] } as EffectSpec["param_automation"] };
}

const BELL2 = 3;
const LOW_CUT = 0;
const octave = plotWidth(F) / Math.log2(1000);

describe("the EQ's picture", () => {
  it("has one numbered point per band, a bell's at its frequency and gain", () => {
    const picture = equalizerPicture(eq([[BELL2, "freq", 500], [BELL2, "level", 6]]));
    expect(picture.handles.map((h) => h.number)).toEqual([1, 2, 3, 4, 5, 6, 7]);
    const bell = picture.handles[BELL2]!;
    expect(bell.x).toBeCloseTo(freqToX(F, 500));
    expect(bell.y).toBeCloseTo(dbToY(F, 6, -18, 18));
  });

  it("is about twice as tall as the other frequency pictures", () => {
    expect(plotHeight(F) / plotHeight(FREQUENCY_FRAME)).toBeGreaterThan(1.8);
    expect(F.width).toBe(FREQUENCY_FRAME.width);
  });

  it("shows ±18 dB while every band sits inside it, with a line every 6 dB", () => {
    const picture = equalizerPicture(eq([[BELL2, "level", 18], [2, "level", -18]]));
    expect([picture.min, picture.max]).toEqual([-18, 18]);
    expect(picture.levelGrid.map((line) => line.label)).toEqual(["−12", "−6", "0", "+6", "+12", "+18"]);
  });

  it("grows the dB range in 6 dB steps when a band goes past ±18, so its point stays in view", () => {
    const loud = equalizerPicture(eq([[BELL2, "level", 21]]));
    expect([loud.min, loud.max]).toEqual([-24, 24]);
    expect(loud.handles[BELL2]!.y).toBeCloseTo(dbToY(F, 21, -24, 24));
    expect(loud.handles[BELL2]!.y).toBeGreaterThan(F.top);
    const deep = equalizerPicture(eq([[2, "level", -19.5]]));
    expect([deep.min, deep.max]).toEqual([-24, 24]);
  });

  it("puts a cut's point on its own curve, so resonance lifts it", () => {
    const plain = equalizerPicture(eq([[LOW_CUT, "on", 1], [LOW_CUT, "freq", 100]])).handles[LOW_CUT]!;
    const resonant = equalizerPicture(eq([[LOW_CUT, "on", 1], [LOW_CUT, "freq", 100], [LOW_CUT, "level", 0.8]])).handles[LOW_CUT]!;
    expect(resonant.y).toBeLessThan(plain.y - 5);
  });

  it("draws a band that is off as hollow, and leaves it out of the curve", () => {
    const off = eq([[BELL2, "level", 9], [BELL2, "on", 0]]);
    expect(equalizerPicture(off).handles[BELL2]!.on).toBe(false);
    expect(equalizerPicture(off).curve).toBe(equalizerPicture(eq()).curve);
    expect(equalizerBandResponse(off.params, BELL2)(1000)).toBe(0);
  });

  it("draws the sum of the bands, which is each band's gain added in dB", () => {
    const effect = eq([[LOW_CUT, "on", 1], [2, "level", -6], [BELL2, "level", 4], [5, "level", 3]]);
    const whole = frequencyResponse(EQUALIZER_KIND, effect.params)!;
    for (const freq of [30, 250, 1000, 9000]) {
      const sum = BANDS.reduce((total, _, b) => total + equalizerBandResponse(effect.params, b)(freq), 0);
      expect(whole(freq)).toBeCloseTo(sum, 6);
    }
  });

  it("finds the band whose point is under the pointer, and none far from every point", () => {
    const picture = equalizerPicture(eq());
    const bell = picture.handles[BELL2]!;
    expect(bandAt(picture, bell.x + 3, bell.y - 2)).toBe(BELL2);
    expect(bandAt(picture, bell.x, F.top)).toBeNull();
  });
});

describe("a drag of a band's point", () => {
  it("moves the frequency across and the gain up and down", () => {
    const start = eq();
    expect(equalizerDrag(start, BELL2, octave, 0)).toEqual([[bandParams(BELL2).freq, 2000]]);
    // A quarter of the height is a quarter of the ±18 dB range.
    const up = equalizerDrag(start, BELL2, 0, -plotHeight(F) / 4);
    expect(up).toEqual([[bandParams(BELL2).freq, 1000], [bandParams(BELL2).level, 9]]);
  });

  it("moves a cut's resonance up and down", () => {
    const changes = equalizerDrag(eq([[LOW_CUT, "on", 1]]), LOW_CUT, 0, -plotHeight(F) / 2);
    expect(changes).toContainEqual([bandParams(LOW_CUT).level, 0.5]);
  });

  it("sets the Q with Alt, narrower going up", () => {
    const changes = equalizerDrag(eq(), BELL2, 20, -30, true);
    expect(changes).toEqual([[bandParams(BELL2).shape, 2]]);
  });

  it("leaves a value a curve sets alone", () => {
    const locked = automated(eq(), bandParams(BELL2).freq);
    expect(equalizerDrag(locked, BELL2, octave, -10).map(([param]) => param)).toEqual([bandParams(BELL2).level]);
  });
});

describe("the wheel and a double-click", () => {
  it("make a bell narrower with the wheel up and raise a cut's resonance", () => {
    expect(shapeAfterWheel(eq(), BELL2, -300)).toEqual([bandParams(BELL2).shape, 2]);
    expect(shapeAfterWheel(eq([[LOW_CUT, "on", 1]]), LOW_CUT, -100)).toEqual([bandParams(LOW_CUT).level, 0.1]);
  });

  it("switch a band on and off", () => {
    expect(bandSwitched(eq(), BELL2)).toEqual([bandParams(BELL2).on, 0]);
    expect(bandSwitched(eq(), LOW_CUT)).toEqual([bandParams(LOW_CUT).on, 1]);
  });

  it("do nothing to a value a curve sets", () => {
    expect(bandSwitched(automated(eq(), bandParams(BELL2).on), BELL2)).toBeNull();
    expect(shapeAfterWheel(automated(eq(), bandParams(BELL2).shape), BELL2, -300)).toBeNull();
  });

  it("are told in the picture's help, with the values a curve sets", () => {
    const title = equalizerTitle(automated(eq(), bandParams(BELL2).level));
    expect(title).toContain("Double-click a point");
    expect(title).toContain("A curve sets the bell 2 gain.");
  });
});

describe("the controls below the picture", () => {
  it("show a bell's name and its frequency, gain and Q", () => {
    const editor = bandEditor(eq(), BELL2);
    expect(editor).toMatchObject({ label: "Bell 2", on: true, onParam: bandParams(BELL2).on });
    expect(editor.controls.map((c) => c.label)).toEqual(["Frequency", "Gain", "Q"]);
  });

  it("show a cut's resonance and its slope as a choice", () => {
    const editor = bandEditor(eq(), LOW_CUT);
    expect(editor.label).toBe("Low cut");
    expect(editor.controls.map((c) => c.label)).toEqual(["Frequency", "Resonance", "Slope"]);
    expect(editor.controls[2]!.spec.choices?.map((c) => c.value)).toEqual([12, 24, 48]);
  });

  it("mark a value a curve sets", () => {
    const editor = bandEditor(automated(eq(), bandParams(BELL2).level), BELL2);
    expect(editor.controls.map((c) => c.automated)).toEqual([false, true, false]);
  });

  it("have a chip per band with its number and its frequency", () => {
    const chips = bandChips(eq([[2, "freq", 350]]));
    expect(chips.map((c) => c.freq)).toEqual(["40", "100", "350", "1k", "4k", "8k", "18k"]);
    expect(chips[0]).toMatchObject({ number: 1, on: false, heard: false });
    expect(chips[2]!.title).toBe("Bell 1: 350 Hz 0 dB, on");
  });

  it("open on the first band that changes the sound, or the low cut", () => {
    expect(firstBand(eq())).toBe(LOW_CUT);
    expect(firstBand(eq([[BELL2, "level", -3]]))).toBe(BELL2);
  });
});
