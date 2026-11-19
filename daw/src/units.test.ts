import { describe, expect, it } from "vitest";
import {
  formatBars,
  formatCents,
  formatSeconds,
  formatBarsAndBeats,
  formatBeats,
  formatDb,
  formatDbNumber,
  formatDecimal,
  formatGainDb,
  formatHz,
  formatMs,
  formatPercent,
  formatSemitones,
  gainToDb,
  parseDecimal,
} from "./units";

describe("formatDecimal writes numbers the same way on every system", () => {
  it("uses a point as the decimal separator", () => {
    expect(formatDecimal(0.3)).toBe("0.3");
    expect(formatDecimal(1.25, 2)).toBe("1.25");
  });

  it("drops trailing zeros and rounds to the given places", () => {
    expect(formatDecimal(2)).toBe("2");
    expect(formatDecimal(0.40)).toBe("0.4");
    expect(formatDecimal(1 / 3, 3)).toBe("0.333");
  });

  it("never shows a negative zero", () => {
    expect(formatDecimal(-0.0001, 2)).toBe("0");
  });
});

describe("parseDecimal reads what a user types on any keyboard", () => {
  it("accepts a comma as the decimal separator", () => {
    expect(parseDecimal("0,3")).toBe(0.3);
    expect(parseDecimal("0.3")).toBe(0.3);
  });

  it("accepts the typographic minus sign", () => {
    expect(parseDecimal("−6")).toBe(-6);
  });

  it("returns NaN for empty or non-numeric text", () => {
    expect(parseDecimal("")).toBeNaN();
    expect(parseDecimal("abc")).toBeNaN();
  });
});

describe("gainToDb converts a linear gain to decibels", () => {
  it("is 0 dB at unity and about −6 dB at half", () => {
    expect(gainToDb(1)).toBe(0);
    expect(gainToDb(0.5)).toBeCloseTo(-6.02, 2);
  });

  it("is minus infinity at silence", () => {
    expect(gainToDb(0)).toBe(-Infinity);
    expect(gainToDb(1e-5)).toBe(-Infinity);
  });
});

describe("formatGainDb always shows the unit", () => {
  it("signs every value and uses one decimal", () => {
    expect(formatGainDb(1)).toBe("+0.0 dB");
    expect(formatGainDb(1.5)).toBe("+3.5 dB");
    expect(formatGainDb(0.5)).toBe("−6.0 dB");
  });

  it("writes silence as minus infinity", () => {
    expect(formatGainDb(0)).toBe("−∞ dB");
  });
});

describe("bar and beat lengths are spelled out", () => {
  it("uses singular and plural", () => {
    expect(formatBars(1)).toBe("1 bar");
    expect(formatBars(4)).toBe("4 bars");
    expect(formatBars(0.5)).toBe("0.5 bars");
    expect(formatBeats(1)).toBe("1 beat");
    expect(formatBeats(0.25)).toBe("0.25 beats");
  });

  it("splits a beat count into whole bars and the beats left over", () => {
    expect(formatBarsAndBeats(8, 4)).toBe("2 bars");
    expect(formatBarsAndBeats(9, 4)).toBe("2 bars 1 beat");
    expect(formatBarsAndBeats(3, 4)).toBe("3 beats");
    expect(formatBarsAndBeats(7, 3)).toBe("2 bars 1 beat");
  });
});

describe("other units use one spacing rule", () => {
  it("puts a space before Hz, ms and st, and none before %", () => {
    expect(formatHz(440)).toBe("440 Hz");
    expect(formatMs(5)).toBe("5 ms");
    expect(formatSemitones(3)).toBe("+3 st");
    expect(formatSemitones(-2)).toBe("−2 st");
    expect(formatSemitones(0)).toBe("0 st");
    expect(formatPercent(0.62)).toBe("62%");
  });
});

describe("decibels", () => {
  it("writes a signed amount with the unit, or without it for a narrow readout", () => {
    expect(formatDb(-8)).toBe("−8 dB");
    expect(formatDb(3)).toBe("+3 dB");
    expect(formatDbNumber(-1.5)).toBe("−1.5");
    expect(formatDbNumber(0)).toBe("0");
  });
});

describe("cents and seconds", () => {
  it("writes cents as a signed whole number with a space before ct", () => {
    expect(formatCents(12)).toBe("+12 ct");
    expect(formatCents(-8.4)).toBe("−8 ct");
    expect(formatCents(0)).toBe("0 ct");
    expect(formatCents(-0.2)).toBe("0 ct");
  });

  it("writes seconds with a point and a space before s", () => {
    expect(formatSeconds(1.5)).toBe("1.5 s");
    expect(formatSeconds(2)).toBe("2 s");
    expect(formatSeconds(1.23456, 3)).toBe("1.235 s");
  });
});
