import { describe, expect, it } from "vitest";
import { clipAudioPlace, gridCuts, hitCuts, sliceAudioClip, slicesToKit, SLICE_FADE_IN, SLICE_FADE_OUT, SLICE_PAD_ENVELOPE } from "./slicing";
import type { Clip } from "./types";

const hit = (seconds: number, strength = 0.9) => ({ seconds, strength, rise_seconds: 0.001, bass: 0.5 });
const clip = (audio: string, start = 2, length = 1): Clip => ({ id: 7, start_bars: start, length_bars: length, notes: [], audio, name: "Break", color: "#e0a030" });

describe("slicing an audio clip", () => {
  it("counts the cuts of each sensitivity before cutting", () => {
    const hits = [hit(0), hit(0.5, 0.9), hit(1, 0.5), hit(1.5, 0.2), hit(1.7, 0.05)];
    const place = { start: 0, end: 2 };
    expect(hitCuts(hits, 0.3, place)).toEqual([0.5]);
    expect(hitCuts(hits, 0.6, place)).toEqual([0.5, 1]);
    expect(hitCuts(hits, 0.9, place)).toEqual([0.5, 1, 1.5]);
  });

  it("keeps every piece of a plain clip where its audio played", () => {
    // 120 BPM, 4/4: a bar is 2 s. The clip plays seconds 1 to 3 of the file.
    const c = clip('trim(file("a.wav"), 1, 3)');
    const place = clipAudioPlace(c.audio!, 10, 120)!;
    const pieces = sliceAudioClip(c, [1.5, 2.25], place, 4);
    expect(pieces.map((p) => [p.start_bars, p.length_bars])).toEqual([[2, 0.25], [2.25, 0.375], [2.625, 0.375]]);
    expect(pieces[1]!.audio).toBe(`fade(trim(file("a.wav"), 1.5, 2.25), ${SLICE_FADE_IN}, ${SLICE_FADE_OUT})`);
    expect(pieces.map((p) => p.name)).toEqual(["Break 1", "Break 2", "Break 3"]);
    expect(pieces.every((p) => p.color === "#e0a030")).toBe(true);
  });

  it("keeps the time map of a clip that follows the tempo in each piece", () => {
    // A loop at 128 BPM: beat 4 is at 1.875 s of the file.
    const c = clip('follow(file("a.wav"), tempo: 128, markers: [{ at: 1.9, beat: 4 }])', 0, 2);
    const place = clipAudioPlace(c.audio!, 3.75, 120)!;
    const pieces = sliceAudioClip(c, [1.9], place, 4, "hits");
    expect(pieces[0]!.start_bars).toBeCloseTo(0, 9);
    expect(pieces[1]!.start_bars).toBeCloseTo(1, 9);
    expect(pieces[1]!.audio).toBe(
      `fade(follow(trim(file("a.wav"), 1.9, 3.75), tempo: 128, markers: [{ at: 0, beat: 0 }, { at: 1.85, beat: 3.947 }], mode: "hits"), ${SLICE_FADE_IN}, ${SLICE_FADE_OUT})`,
    );
  });

  it("cuts on a grid of 16th notes in the clip's beats", () => {
    const place = clipAudioPlace('trim(file("a.wav"), 0, 1)', 10, 120)!;
    expect(gridCuts(place, 0.25)).toEqual([0.125, 0.25, 0.375, 0.5, 0.625, 0.75, 0.875]);
  });

  it("does not slice a clip that plays backwards", () => {
    expect(clipAudioPlace('reverse(file("a.wav"))', 10, 120)).toBeNull();
  });
});

describe("slices to a drum kit", () => {
  it("puts each slice on a pad from C2 up and plays them in their places", () => {
    const c = clip('trim(file("a.wav"), 1, 3)');
    const pieces = sliceAudioClip(c, [1.5, 2.25], clipAudioPlace(c.audio!, 10, 120)!, 4);
    const kit = slicesToKit(pieces, c.start_bars, 120, 4);
    expect(kit.instrument).toBe(
      "kit {\n" +
        `  C2: pad("Slice 1", fade(trim(file("a.wav"), 1, 1.5), 0.001, 0.004) -> ${SLICE_PAD_ENVELOPE}, level: 13.47db, note: C4),\n` +
        `  C#2: pad("Slice 2", fade(trim(file("a.wav"), 1.5, 2.25), 0.001, 0.004) -> ${SLICE_PAD_ENVELOPE}, level: 13.47db, note: C4),\n` +
        `  D2: pad("Slice 3", fade(trim(file("a.wav"), 2.25, 3), 0.001, 0.004) -> ${SLICE_PAD_ENVELOPE}, level: 13.47db, note: C4),\n` +
        "}",
    );
    expect(kit.notes).toEqual([
      { pitch: 36, start_beats: 0, length_beats: 1, velocity: 1 },
      { pitch: 37, start_beats: 1, length_beats: 1.5, velocity: 1 },
      { pitch: 38, start_beats: 2.5, length_beats: 1.5, velocity: 1 },
    ]);
  });

  it("stretches the slices of a clip that follows the tempo to the song's tempo", () => {
    const c = clip('follow(file("a.wav"), tempo: 128)', 0, 2);
    const pieces = sliceAudioClip(c, [1.875], clipAudioPlace(c.audio!, 3.75, 120)!, 4, "hits");
    const kit = slicesToKit(pieces, 0, 120, 4);
    // 1.875 s of the take play in 2 s of the song.
    expect(kit.instrument).toContain('fade(stretch(trim(file("a.wav"), 0, 1.875), 1.067), 0.001, 0.004)');
  });
});
