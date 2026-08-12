import { afterEach, describe, expect, it, vi } from "vitest";

import { createPhraseAuditionScheduler } from "./phraseAudition";

afterEach(() => vi.useRealTimers());

describe("Browser phrase audition", () => {
  it("plays chords and repeated pitches on the musical clock", () => {
    vi.useFakeTimers();
    const states: number[][] = [];
    const phrase = createPhraseAuditionScheduler((voices) =>
      states.push([...voices.keys()].sort((a, b) => a - b)),
    );

    const duration = phrase.play(
      [
        { pitch: 60, start_beats: 0, length_beats: 1, velocity: 0.8 },
        { pitch: 64, start_beats: 0, length_beats: 1, velocity: 0.7 },
        { pitch: 60, start_beats: 1, length_beats: 0.5, velocity: 0.9 },
      ],
      120,
      4,
    );

    vi.advanceTimersByTime(0);
    expect(states[states.length - 1]).toEqual([60, 64]);
    vi.advanceTimersByTime(500);
    expect(states.slice(-2)).toEqual([[], [60]]);
    expect(states[states.length - 1]).toEqual([60]);
    vi.advanceTimersByTime(250);
    expect(states[states.length - 1]).toEqual([]);
    expect(duration).toBe(750);
  });

  it("cancels every future event and falls back for an empty clip", () => {
    vi.useFakeTimers();
    const states: number[][] = [];
    const phrase = createPhraseAuditionScheduler((voices) =>
      states.push([...voices.keys()]),
    );

    phrase.play([], 120, 4, 67);
    vi.advanceTimersByTime(0);
    expect(states[states.length - 1]).toEqual([67]);
    phrase.stop();
    expect(states[states.length - 1]).toEqual([]);
    vi.runAllTimers();
    expect(states[states.length - 1]).toEqual([]);
  });
});
