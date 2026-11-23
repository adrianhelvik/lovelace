import { describe, expect, it } from "vitest";

import { audioPathsOf, filesFoundBeside, replaceAudioPath } from "./missingFiles";
import type { ProjectDocument } from "./types";

const project = {
  schema_version: 2,
  patterns: [{ id: 1, name: "Vox", notes: [], audio: 'normalize(file("/Takes/vox.wav"))', length_beats: 4 }],
  instruments: [{ id: 1, name: "Kit", expression: 'kit {\n  C2: pad("Kick", file("/Samples/Kicks/Deep \\"808\\".wav"), note: C4),\n  D2: snare(0.58),\n}' }],
  imports: [], graph_synths: [], next_song_id: 2,
  songs: [{ id: 1, name: "Song 1", bpm: 120, time_signature: [4, 4], canvas_position: { x: 0, y: 0 },
    tracks: [{ id: 1, name: "Vox", instrument: "sine(440)", clips: [{ id: 1, start_bars: 0, length_bars: 1, notes: [], audio: 'file("/Takes/vox.wav")' }] }] }],
} as unknown as ProjectDocument;

describe("the audio files of a project", () => {
  it("lists each file a sound, a phrase or a clip plays, once", () => {
    expect(audioPathsOf(project)).toEqual(["/Takes/vox.wav", '/Samples/Kicks/Deep "808".wav']);
  });

  it("points every use of a file at its new place, and nothing else", () => {
    const moved = replaceAudioPath(project, '/Samples/Kicks/Deep "808".wav', "/Moved/Deep 808.wav");
    expect(moved.instruments[0]!.expression).toBe('kit {\n  C2: pad("Kick", file("/Moved/Deep 808.wav"), note: C4),\n  D2: snare(0.58),\n}');
    const vox = replaceAudioPath(project, "/Takes/vox.wav", "/New/vox.wav");
    expect(vox.patterns[0]!.audio).toBe('normalize(file("/New/vox.wav"))');
    expect(vox.songs[0]!.tracks[0]!.clips[0]!.audio).toBe('file("/New/vox.wav")');
    expect(audioPathsOf(vox)).toEqual(["/New/vox.wav", '/Samples/Kicks/Deep "808".wav']);
    expect(replaceAudioPath(project, "/Nowhere.wav", "/x.wav")).toBe(project);
  });

  it("guesses the new place of other missing files from the folder of the file the person found", () => {
    expect(filesFoundBeside("/Moved/Takes/vox.wav", ["/Takes/drums.wav", "C:\\Takes\\bass.wav"])).toEqual([
      { from: "/Takes/drums.wav", to: "/Moved/Takes/drums.wav" },
      { from: "C:\\Takes\\bass.wav", to: "/Moved/Takes/bass.wav" },
    ]);
  });
});
