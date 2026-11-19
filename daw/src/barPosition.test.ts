import { describe, expect, it } from "vitest";
import { barAt, keepBarAndBeat, parseBarPosition } from "./barPosition";

describe("parseBarPosition reads what the transport shows as bar.beat.tick", () => {
  it("reads a bar alone as its first beat", () => {
    expect(parseBarPosition("1", 4)).toBe(0);
    expect(parseBarPosition("5", 4)).toBe(16);
  });

  it("counts beats from 1, like the transport position box", () => {
    expect(parseBarPosition("5.1", 4)).toBe(16);
    expect(parseBarPosition("5.2", 4)).toBe(17);
    expect(parseBarPosition("3.3", 3)).toBe(8);
  });

  it("reads two-digit beats and ticks", () => {
    expect(parseBarPosition("2.10", 12)).toBe(21);
    expect(parseBarPosition("5.1.12", 4)).toBe(16.5);
  });

  it("ignores spaces around the input", () => {
    expect(parseBarPosition(" 5.2 ", 4)).toBe(17);
  });

  it("refuses input that is not a position", () => {
    expect(parseBarPosition("", 4)).toBeNull();
    expect(parseBarPosition("abc", 4)).toBeNull();
    expect(parseBarPosition("0", 4)).toBeNull();
    expect(parseBarPosition("5.0", 4)).toBeNull();
    expect(parseBarPosition("-2", 4)).toBeNull();
  });
});

describe("keepBarAndBeat", () => {
  it("keeps the position when the bar length does not change", () => {
    expect(keepBarAndBeat(10.5, 4, 4)).toBe(10.5);
  });

  it("keeps the bar and the beat in the bar", () => {
    // Bar 3 beat 3 of 4/4, then of 3/4.
    expect(keepBarAndBeat(10, 4, 3)).toBe(8);
    // Bar 2 beat 2 of 3/4, then of 4/4.
    expect(keepBarAndBeat(4, 3, 4)).toBe(5);
  });

  it("stays in the same bar when the beat does not exist in the shorter bar", () => {
    // Bar 1 beat 4 of 4/4 has no beat 4 in 3/4: it goes to beat 3 of bar 1,
    // not to beat 1 of bar 2.
    expect(keepBarAndBeat(3, 4, 3)).toBe(2);
    // Halfway through beat 4 of bar 3 goes halfway through beat 3 of bar 3.
    expect(keepBarAndBeat(11.5, 4, 3)).toBe(8.5);
  });
});

describe("barAt", () => {
  it("is the bar under the pointer, counted from 0", () => {
    expect(barAt(2.7)).toBe(2);
    expect(barAt(2.1)).toBe(2);
    expect(barAt(3)).toBe(3);
  });

  it("is bar 0 before the song start", () => {
    expect(barAt(-0.5)).toBe(0);
  });
});
