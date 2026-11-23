import { describe, expect, it } from "vitest";
import { occurrencePreview } from "./occurrencePreview";
import type { ProjectDocument } from "./types";

const project = (): ProjectDocument => ({ schema_version: 2, next_song_id: 2, patterns: [{ id: 4, name: "Melody",
  notes: [{ pitch: 60, start_beats: 0, length_beats: 1, velocity: 1 }], length_beats: 4, instrument_id: 9 }],
  instruments: [{ id: 9, name: "Lead", expression: "saw(@pitch)", kind: "melodic" }], imports: [], graph_synths: [],
  songs: [{ id: 1, name: "First", canvas_position: { x: 0, y: 0 }, bpm: 112, time_signature: [3, 4],
    effect_chains: [{ id: 3, effects: [{ kind: "reverb", params: [] }] }],
    tracks: [{ id: 7, name: "Lead", instrument: "sine(@pitch)", effect_chain_id: 3, group_id: 8,
      clips: [{ id: 20, start_bars: 4, length_bars: 2, pattern_id: 4, notes: [], transpose: 5,
        gain: 0.4, loop: true, fade_in_beats: 1, fade_out_beats: 2 }] },
      { id: 8, name: "Group", instrument: "", is_group: true, clips: [], volume: 0.5 }] }],
  loose_placements: [{ id: 1, canvas_position: { x: 10, y: 20 }, beats_per_bar: 4, source_song_id: 1, source_track_id: 7,
    clip: { id: 21, start_bars: 0, length_bars: 2, pattern_id: 4, notes: [], transpose: -3, gain: 0.8, fade_out_beats: 1 } }] });

describe("occurrence preview", () => {
  it("retains song track, group, FX and all selected clip transforms while zeroing only start", () => {
    const source = project();
    source.songs[0]!.tempo_changes = [{ bar: 3, bpm: 86 }];
    const result = occurrencePreview(source, { kind: "song", songId: 1, trackId: 7, clipId: 20 }, 1)!;
    expect(result).toMatchObject({ trackId: 7, phraseId: 4, name: "Melody", lengthBeats: 6 });
    expect(result.session.bpm).toBe(86);
    expect(result.session.tracks[0]).toMatchObject({ group_id: 8, effect_chain_id: 3, clips: [{ id: 1, start_bars: 0,
      length_bars: 2, transpose: 5, gain: 0.4, loop: true, fade_in_beats: 1, fade_out_beats: 2 }] });
    expect(result.session.tracks[1]?.is_group).toBe(true);
  });

  it("converts loose duration across meters and rejects missing provenance instead of changing sound", () => {
    const source = project();
    const result = occurrencePreview(source, { kind: "loose", id: 1 }, 1)!;
    expect(result.lengthBeats).toBe(8);
    expect(result.session.tracks[0]?.clips[0]).toMatchObject({ length_bars: 8 / 3, transpose: -3, gain: 0.8, fade_out_beats: 1 });
    source.songs[0]!.tracks.splice(0, 1);
    expect(occurrencePreview(source, { kind: "loose", id: 1 }, 1)).toBeNull();
  });

  it("creates a sound-backed track for a new free phrase", () => {
    const source = project();
    source.loose_placements![0] = { ...source.loose_placements![0]!, source_song_id: undefined, source_track_id: undefined };
    const result = occurrencePreview(source, { kind: "loose", id: 1 }, 1)!;
    expect(result.session.tracks[result.session.tracks.length - 1]?.instrument).toBe("saw(@pitch)");
  });
});
