import { describe, expect, it } from "vitest";
import { duplicateDistance } from "./duplicateDistance";

describe("duplicateDistance", () => {
  it("repeats a selection inside one beat a beat later", () => {
    expect(duplicateDistance(0, 0.25, 4)).toBe(1);
    expect(duplicateDistance(0.5, 1, 4)).toBe(1);
    expect(duplicateDistance(0, 1, 4)).toBe(1);
  });

  it("repeats two beats of a 4/4 bar two beats later", () => {
    expect(duplicateDistance(0, 2, 4)).toBe(2);
    expect(duplicateDistance(0.5, 2, 4)).toBe(2);
  });

  it("repeats a selection inside one bar a bar later", () => {
    expect(duplicateDistance(0.5, 4, 4)).toBe(4);
    expect(duplicateDistance(0, 3, 4)).toBe(4);
  });

  it("repeats longer selections after a doubling number of bars", () => {
    expect(duplicateDistance(0, 5, 4)).toBe(8);
    expect(duplicateDistance(0, 8, 4)).toBe(8);
    expect(duplicateDistance(0, 9, 4)).toBe(16);
  });

  it("uses only beat counts that divide the bar, so 3/4 goes from one beat to a bar", () => {
    expect(duplicateDistance(0, 2, 3)).toBe(3);
    expect(duplicateDistance(0, 4, 3)).toBe(6);
    expect(duplicateDistance(0, 1.5, 6)).toBe(2);
    expect(duplicateDistance(0, 2.5, 6)).toBe(6);
  });

  it("ignores float error at a unit boundary", () => {
    expect(duplicateDistance(0.1, 0.1 + 1 + 1e-12, 4)).toBe(1);
  });
});
