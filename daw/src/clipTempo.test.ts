import { describe, expect, it } from "vitest";
import { followForDrop, followLengthBeats, scaleFollowTempo, type BeatAnalysis } from "./clipTempo";
import { clipTimeMap, parseSampleEdit, setSampleFollow } from "./warp";

const loop = (bpm: number, seconds: number, confidence = 0.8, downbeat = 0): BeatAnalysis => ({
  duration_seconds: seconds,
  hits: [],
  tempo: { bpm, confidence, bar_seconds: 240 / bpm, first_downbeat_seconds: downbeat },
});

describe("the default for a dropped file", () => {
  it("follows the tempo for a confident loop of two bars", () => {
    expect(followForDrop(loop(128, 3.75), 4)).toEqual({ tempo: 128, markers: [] });
  });

  it("plays a one-shot as recorded", () => {
    expect(followForDrop(loop(128, 0.9), 4)).toBeNull();
  });

  it("plays a file without a tempo as recorded", () => {
    expect(followForDrop({ duration_seconds: 8, hits: [], tempo: null }, 4)).toBeNull();
  });

  it("plays a loop the detector is unsure of as recorded", () => {
    expect(followForDrop(loop(128, 3.75, 0.35), 4)).toBeNull();
  });

  it("starts the clip on the first downbeat after silence", () => {
    expect(followForDrop(loop(128, 3.83, 0.8, 0.08), 4)).toEqual({ tempo: 128, markers: [{ at: 0.08, beat: 0 }] });
  });
});

describe("a clip that follows the tempo", () => {
  it("lasts as many beats as the audio holds at the clip's tempo", () => {
    expect(followLengthBeats({ tempo: 128, markers: [] }, 3.75)).toBeCloseTo(8, 9);
    expect(followLengthBeats({ tempo: 128, markers: [{ at: 0.08, beat: 0 }] }, 3.83)).toBeCloseTo(8, 9);
  });

  it("doubles or halves its tempo and keeps its markers on the same audio", () => {
    const doubled = scaleFollowTempo({ tempo: 64, markers: [{ at: 0.5, beat: 0.5 }] }, 2);
    expect(doubled).toEqual({ tempo: 128, markers: [{ at: 0.5, beat: 1 }] });
  });

  it("is written as follow() and read back", () => {
    const audio = setSampleFollow('fade(trim(file("a.wav"), 0, 4), 0, 0.01)', { tempo: 128, markers: [{ at: 0.08, beat: 0 }], mode: "hits" });
    expect(audio).toBe('fade(follow(trim(file("a.wav"), 0, 4), tempo: 128, markers: [{ at: 0.08, beat: 0 }], mode: "hits"), 0, 0.01)');
    expect(parseSampleEdit(audio)?.follow).toEqual({ tempo: 128, markers: [{ at: 0.08, beat: 0 }], mode: "hits" });
    expect(setSampleFollow(audio, null)).toBe('fade(trim(file("a.wav"), 0, 4), 0, 0.01)');
  });

  it("maps clip time to file time at the song's tempo", () => {
    const map = clipTimeMap('follow(trim(file("a.wav"), 1, 4.75), tempo: 128)', 10, 120);
    expect(map).not.toBeNull();
    // Beat 4 plays 2 s into the clip at 120 BPM. At 128 BPM it is 1.875 s
    // into the trimmed audio, so 2.875 s into the file.
    expect(map!.toFile(2)).toBeCloseTo(2.875, 9);
    expect(map!.toClip(2.875)).toBeCloseTo(2, 9);
    expect(map!.length).toBeCloseTo(4, 9);
    expect(clipTimeMap('follow(file("a.wav"), tempo: 128)', 10)).toBeNull();
  });
});
