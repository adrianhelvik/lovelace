import { describe, expect, it } from "vitest";

import { prepareFileAudition } from "./fileAudition";

describe("hearing an audio file from the Files tab", () => {
  it("plays the file once from its start, on a track of its own", () => {
    const audition = prepareFileAudition("/Samples/Kicks/Deep \"808\".wav", 0.4, 0);
    expect(audition.kind).toBe("audio");
    expect(audition.session.tracks).toHaveLength(1);
    const [track] = audition.session.tracks;
    expect(track!.clips).toEqual([expect.objectContaining({ start_bars: 0, audio: 'file("/Samples/Kicks/Deep \\"808\\".wav")' })]);
    expect(track!.volume).toBe(1);
  });

  it("gives the preview room for the whole file", () => {
    for (const seconds of [0.2, 3, 12, 95]) {
      const { session, maxBeats } = prepareFileAudition("/a.wav", seconds, 0);
      const clip = session.tracks[0]!.clips[0]!;
      const clipSeconds = clip.length_bars * session.time_signature[0] * 60 / session.bpm;
      expect(clipSeconds).toBeCloseTo(seconds, 6);
      // The preview stops after `maxBeats`, and never after more than 8.
      expect(maxBeats).toBeLessThanOrEqual(8);
      expect(maxBeats * 60 / session.bpm).toBeGreaterThanOrEqual(seconds);
    }
  });

  it("plays at the preview level", () => {
    expect(prepareFileAudition("/a.wav", 1, -6).session.tracks[0]!.volume).toBeCloseTo(0.501, 3);
  });
});
