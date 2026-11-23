import { describe, expect, it } from "vitest";
import { trackEffectCount } from "./effectCount";
import { appendSoundExpressionEffect } from "./soundExpressionEffects";
import { trackPanelView } from "./trackPanel";
import type { Session } from "./types";

function session(soundExpression: string): Session {
  return {
    bpm: 120, time_signature: [4, 4],
    instruments: [{ id: 1, name: "Saw Bass", expression: soundExpression, kind: "melodic" }],
    patterns: [{ id: 1, name: "Phrase 1", notes: [], length_beats: 16, instrument_id: 1 }],
    tracks: [{ id: 1, name: "Saw Bass 1", instrument: soundExpression, clips: [{ id: 1, start_bars: 0, length_bars: 4, notes: [], pattern_id: 1 }] }],
  };
}

describe("trackEffectCount", () => {
  it("counts a reverb added inside the track's sound", () => {
    const current = session(appendSoundExpressionEffect("saw(@pitch)", "reverb"));
    expect(trackEffectCount(current, current.tracks[0]!)).toBe(1);
  });

  it("adds the effects on the track to those in its sound", () => {
    const current = session(appendSoundExpressionEffect("saw(@pitch)", "reverb"));
    current.tracks[0]!.effects = [{ kind: "delay", params: [] }, { kind: "chorus", params: [], enabled: false }];
    expect(trackEffectCount(current, current.tracks[0]!)).toBe(3);
  });

  it("agrees with the rows the Track panel lists for the track", () => {
    const current = session(appendSoundExpressionEffect("saw(@pitch)", "reverb"));
    current.tracks[0]!.effects = [{ kind: "delay", params: [] }];
    const view = trackPanelView(current, { kind: "track", trackId: 1 }, { name: "Saw Bass", expression: current.instruments![0]!.expression });
    expect(trackEffectCount(current, current.tracks[0]!)).toBe(view.soundRows.length + view.ownRows.length);
  });
});
