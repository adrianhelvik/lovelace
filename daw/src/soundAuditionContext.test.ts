import { describe, expect, it } from "vitest";

import { resolveSoundAuditionContext } from "./soundAuditionContext";
import type { Session } from "./types";

function fixture(): Session {
  return {
    bpm: 120,
    time_signature: [4, 4],
    master_volume: 0.7,
    master_effects: [{ kind: "limiter", params: [0.9] }],
    instruments: [
      { id: 5, name: "Glass", expression: "sine(@pitch) |> lpf(900)", kind: "melodic" },
      { id: 6, name: "Other", expression: "square(@pitch)", kind: "melodic" },
    ],
    patterns: [
      { id: 10, name: "Empty idea", instrument_id: 5, length_beats: 3, notes: [] },
      { id: 11, name: "Glass motif", instrument_id: 5, length_beats: 2.5,
        notes: [{ pitch: 72, start_beats: 0, length_beats: 1, velocity: 0.9,
          expression: { vibrato: { rate: { kind: "hz", value: 5 }, depth: { from: -0.1, to: 0.1, curve: "linear" } } } }] },
      { id: 12, name: "Wrong motif", instrument_id: 6, length_beats: 4,
        notes: [{ pitch: 40, start_beats: 0, length_beats: 1, velocity: 1 }] },
    ],
    tracks: [
      { id: 2, name: "Placed glass", instrument: "old-cache(@pitch)",
        effects: [{ kind: "reverb", params: [0.4] }], sends: [{ bus: "space", gain_db: -6 }],
        clips: [{ id: 20, pattern_id: 11, start_bars: 6, length_bars: 8,
          notes: [{ pitch: 1, start_beats: 0, length_beats: 1, velocity: 1 }] }] },
      { id: 3, name: "Unrelated", instrument: "noise()", clips: [
        { id: 30, start_bars: 0, length_bars: 1, notes: [{ pitch: 22, start_beats: 0, length_beats: 1, velocity: 1 }] },
      ] },
    ],
  };
}

describe("sound audition context", () => {
  it("prefers the explicit shared phrase and uses its canonical expression and notes", () => {
    const result = resolveSoundAuditionContext(fixture(),
      { kind: "shared", instrumentId: 5, phraseId: 11, songId: 7, trackId: 2 }, 7)!;
    expect(result.label).toBe("Glass motif · Placed glass mix");
    expect(result.lengthBeats).toBe(2.5);
    expect(result.session.tracks).toHaveLength(1);
    expect(result.session.tracks[0]?.instrument).toBe("sine(@pitch) |> lpf(900)");
    expect(result.session.tracks[0]?.clips[0]?.notes[0]).toMatchObject({ pitch: 72, expression: { vibrato: expect.any(Object) as object } });
  });

  it("falls back from a stale phrase id and rejects a stale sound id", () => {
    const fallback = resolveSoundAuditionContext(fixture(),
      { kind: "shared", instrumentId: 5, phraseId: 999 }, 7)!;
    expect(fallback.label).toBe("Glass motif · Isolated sound");
    expect(fallback.session.tracks[0]!.id).not.toBe(2);
    expect(resolveSoundAuditionContext(fixture(), { kind: "shared", instrumentId: 999 }, 7)).toBeNull();
  });

  it("uses a labelled four-beat C4 reference when the explicit phrase is empty", () => {
    const result = resolveSoundAuditionContext(fixture(),
      { kind: "shared", instrumentId: 5, phraseId: 10 }, 7)!;
    expect(result).toMatchObject({ label: "Reference · C4 · Isolated sound", lengthBeats: 4 });
    expect(result.session.tracks[0]?.clips[0]?.notes).toEqual([
      { pitch: 60, start_beats: 0, length_beats: 2, velocity: 0.8 },
    ]);
  });

  it("keeps lane FX and sends only for a placement in the active song", () => {
    const placed = resolveSoundAuditionContext(fixture(),
      { kind: "shared", instrumentId: 5, phraseId: 11, songId: 7, trackId: 2 }, 7)!;
    expect(placed.trackId).toBe(2);
    expect(placed.session.tracks[0]).toMatchObject({ effects: [{ kind: "reverb" }], sends: [{ bus: "space" }] });
    expect(placed.session.master_effects).toEqual([{ kind: "limiter", params: [0.9] }]);

    const staleSong = resolveSoundAuditionContext(fixture(),
      { kind: "shared", instrumentId: 5, phraseId: 11, songId: 8, trackId: 2 }, 7)!;
    expect(staleSong.trackId).not.toBe(2);
    expect(staleSong.session.tracks[0]!.effects).toBeUndefined();
    expect(staleSong.session.tracks[0]!.sends).toBeUndefined();
  });

  it("keeps legacy lane audition scoped and ignores shared clips with another sound", () => {
    const session = fixture();
    session.tracks[0]!.clips = [
      { id: 21, pattern_id: 12, start_bars: 0, length_bars: 1, notes: [] },
      { id: 22, name: "Lane riff", start_bars: 2, length_bars: 1,
        notes: [{ pitch: 65, start_beats: 0, length_beats: 1, velocity: 0.7 }] },
    ];
    const result = resolveSoundAuditionContext(session, { kind: "lane", songId: 7, trackId: 2 }, 7)!;
    expect(result.label).toBe("Lane riff");
    expect(result.session.tracks).toHaveLength(1);
    expect(result.session.tracks[0]?.clips[0]?.notes[0]?.pitch).toBe(65);
    expect(resolveSoundAuditionContext(session, { kind: "lane", songId: 8, trackId: 2 }, 7)).toBeNull();
  });

  it("retains ancestor groups and only the buses used by the audition path", () => {
    const session = fixture();
    session.tracks[0]!.group_id = 40;
    session.tracks.push(
      { id: 40, name: "Lead group", instrument: "", clips: [], is_group: true,
        effects: [{ kind: "compressor", params: [0.4] }] },
      { id: 41, name: "Sibling", instrument: "tri(@pitch)", group_id: 40, clips: [
        { id: 410, start_bars: 0, length_bars: 1,
          notes: [{ pitch: 90, start_beats: 0, length_beats: 1, velocity: 1 }] },
      ] },
    );
    session.buses = [
      { id: 9, name: "space", inputs: [2, 41], effects: [{ kind: "reverb", params: [0.5] }] },
      { id: 10, name: "unrelated", inputs: [41] },
    ];
    session.master_mix = [{ bus: "space", gain_db: -2 }, { bus: "unrelated", gain_db: 0 }];
    const result = resolveSoundAuditionContext(session,
      { kind: "shared", instrumentId: 5, phraseId: 11, songId: 7, trackId: 2 }, 7)!;
    expect(result.session.tracks.map(({ id }) => id)).toEqual([2, 40]);
    expect(result.session.tracks[1]).toMatchObject({ is_group: true, effects: [{ kind: "compressor" }], clips: [] });
    expect(result.session.buses).toEqual([{ id: 9, name: "space", inputs: [2], effects: [{ kind: "reverb", params: [0.5] }] }]);
    expect(result.session.master_mix).toEqual([{ bus: "space", gain_db: -2 }]);
  });

  it("uses the reference note instead of an audio-only phrase for a shared sound", () => {
    const session = fixture();
    session.patterns = [{ id: 14, name: "Recording", instrument_id: 5,
      length_beats: 8, notes: [], audio: 'file("voice.wav")' }];
    const result = resolveSoundAuditionContext(session,
      { kind: "shared", instrumentId: 5, phraseId: 14 }, 7)!;
    expect(result.label).toBe("Reference · C4 · Isolated sound");
    expect(result.lengthBeats).toBe(4);
    expect(result.session.tracks[0]!.clips[0]!.audio).toBeUndefined();
  });
});
