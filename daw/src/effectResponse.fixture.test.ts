import { describe, expect, it } from "vitest";

import { frequencyResponse } from "./effectResponse";
import { SILENT_DB, levelCurve } from "./levelCurve";
import fixture from "./testing/effectResponse.fixture.json";
import { delayEchoes, reverbTail } from "./timeEffects";

// The fixture holds the responses of the engine's real processors, measured
// by `tests/effect_response_fixture.rs`. The pictures must draw the same.

const name = (effect: { kind: string; params: number[] }) => `${effect.kind}(${effect.params.join(", ")})`;

/** Within 0.5 dB where the sound is above -40 dB. Below it the curve only
 *  needs to stay below -40 dB too, because the picture does not show the
 *  difference there. */
function expectClose(drawn: number, measured: number, where: string) {
  if (measured > -40) expect(Math.abs(drawn - measured), `${where}: drawn ${drawn.toFixed(2)} dB, measured ${measured} dB`).toBeLessThan(0.5);
  else expect(drawn, `${where}: drawn ${drawn.toFixed(2)} dB, measured ${measured} dB`).toBeLessThan(-39.5);
}

describe("frequency pictures", () => {
  it.each(fixture.frequency.map((c) => [name(c.effect), c] as const))("draw the measured response of %s", (_, c) => {
    const response = frequencyResponse(c.effect.kind, c.effect.params, fixture.sampleRate)!;
    expect(response).not.toBeNull();
    c.freqs.forEach((freq, i) => expectClose(response(freq), c.db[i]!, `${freq} Hz`));
  });
});

describe("level pictures", () => {
  it.each(fixture.level.map((c) => [name(c.effect), c] as const))("draw the measured output of a steady tone through %s", (_, c) => {
    const curve = levelCurve(c.effect.kind, c.effect.params)!;
    expect(curve).not.toBeNull();
    // A gate's curve is a cliff at its threshold, and the measured point
    // right on the cliff lands anywhere on it.
    const cliff = c.effect.kind === "gate" ? c.effect.params[0]! : null;
    c.inputDb.forEach((input, i) => {
      if (cliff != null && Math.abs(input - cliff) < 1) return;
      const measured = c.outputDb[i]!;
      const drawn = curve(input);
      if (measured < SILENT_DB) expect(drawn, `${input} dB in`).toBe(SILENT_DB);
      else expectClose(drawn, measured, `${input} dB in`);
    });
  });
});

describe("time pictures", () => {
  it.each(fixture.delay.map((c) => [name(c.effect), c] as const))("draw the measured echoes of %s", (_, c) => {
    const drawn = delayEchoes(c.effect.params, -40);
    const measured = c.echoes.filter((echo) => echo.db >= -40);
    expect(drawn).toHaveLength(measured.length);
    drawn.forEach((echo, i) => {
      expect(echo.seconds).toBeCloseTo(measured[i]!.seconds, 4);
      expect(Math.abs(echo.db - measured[i]!.db)).toBeLessThan(0.05);
    });
  });

  it.each(fixture.reverb.map((c) => [name(c.effect), c] as const))("draw the measured tail length of %s", (_, c) => {
    const drawn = reverbTail(c.effect.params).lowSeconds;
    expect(Math.abs(drawn / c.lowDecaySeconds - 1), `drawn ${drawn.toFixed(2)} s, measured ${c.lowDecaySeconds} s`).toBeLessThan(0.1);
  });
});
