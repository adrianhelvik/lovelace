import { describe, expect, it } from "vitest";
import type { Note, Session } from "./types";
import { reconcilePhraseEdits } from "./phraseReconcile";
const note = (pitch: number): Note => ({ pitch, start_beats: 0, length_beats: 1, velocity: .8 });
function fixture(): Session {
  const notes = [note(60), { ...note(64), start_beats: 2 }];
  return { bpm: 120, time_signature: [4, 4],
    instruments: [{ id: 7, name: "Sine", expression: "sine(@pitch)", kind: "melodic" }],
    patterns: [{ id: 1, name: "Source", notes, length_beats: 4, instrument_id: 7 }],
    tracks: [{ id: 1, name: "Lane", instrument: "sine(@pitch)", clips: [
      { id: 1, pattern_id: 1, start_bars: 0, length_bars: 1, notes },
      { id: 2, pattern_id: 1, start_bars: 2, length_bars: 1, notes },
    ] }] };
}
describe("legacy edits in phrase workspace", () => {
  it("propagates direct note edits to the phrase and untouched sibling caches", () => {
    const before = fixture();
    const notes = [note(72)];
    const after = { ...before, tracks: [{ ...before.tracks[0]!, clips: before.tracks[0]!.clips.map((clip) => clip.id === 1 ? { ...clip, notes } : clip) }] };
    const result = reconcilePhraseEdits(before, after);
    expect(result.patterns![0]!.notes).toEqual(notes);
    expect(result.tracks[0]!.clips[1]!.notes).toEqual(notes);
  });
  it("preserves divergent simultaneous edits instead of letting the first overwrite the others", () => {
    const before = fixture();
    before.tracks[0]!.clips.push({ ...before.tracks[0]!.clips[0]!, id: 3, start_bars: 6 });
    before.tracks[0]!.clips[0]!.length_bars = 4;
    const after = { ...before, tracks: [{ ...before.tracks[0]!, clips: before.tracks[0]!.clips.map((clip) =>
      clip.id === 3 ? clip : { ...clip, start_bars: clip.start_bars + 2, notes: [note(clip.id === 1 ? 72 : 67)] }) }] };
    const result = reconcilePhraseEdits(before, after);
    const clips = result.tracks[0]!.clips;
    expect(clips[0]!.notes).toEqual([note(72)]);
    expect(clips[1]!.notes).toEqual([note(67)]);
    expect(clips[2]!.pattern_id).toBe(1);
    expect(new Set(clips.map((clip) => clip.pattern_id)).size).toBe(3);
    expect(result.patterns![0]!.notes).toEqual(before.patterns![0]!.notes);
    expect(result.patterns!.find((phrase) => phrase.id === clips[0]!.pattern_id)!.length_beats).toBe(4);
    expect(clips[0]!.loop_unit_beats).toBe(4);
    expect(clips[0]!.length_bars).toBe(4);
  });
  it("separates structural edits before propagating note-only edits in the same batch", () => {
    const before = fixture();
    before.tracks[0]!.clips[1]!.length_bars = 4;
    const after = { ...before, tracks: [{ ...before.tracks[0]!, clips: [
      { ...before.tracks[0]!.clips[0]!, length_bars: .5, notes: [note(67)] },
      { ...before.tracks[0]!.clips[1]!, notes: [note(72)] },
    ] }] };
    const result = reconcilePhraseEdits(before, after);
    const clips = result.tracks[0]!.clips;
    expect(clips[0]!.pattern_id).not.toBe(1);
    expect(clips[0]!.notes).toEqual([note(67)]);
    expect(clips[0]!.loop_unit_beats).toBe(2);
    expect(clips[1]!.pattern_id).toBe(1);
    expect(result.patterns![0]!.notes).toEqual([note(72)]);
    expect(result.patterns![0]!.length_beats).toBe(4);
  });
  it("keeps identical simultaneous content edits shared", () => {
    const before = fixture();
    const notes = [note(72)];
    const after = { ...before, tracks: [{ ...before.tracks[0]!, clips: before.tracks[0]!.clips.map((clip) => ({ ...clip, notes })) }] };
    const result = reconcilePhraseEdits(before, after);
    expect(result.patterns).toHaveLength(1);
    expect(result.patterns![0]!.notes).toEqual(notes);
    expect(result.tracks[0]!.clips.every((clip) => clip.pattern_id === 1)).toBe(true);
  });
  it("respects a phrase-aware edit over stale placement caches", () => {
    const before = fixture();
    const after = { ...before, patterns: [{ ...before.patterns![0]!, notes: [note(72)] }] };
    expect(reconcilePhraseEdits(before, after).patterns![0]!.notes[0]!.pitch).toBe(72);
  });
  it("forks split pieces without changing a sibling's complete source", () => {
    const before = fixture();
    const source = before.tracks[0]!.clips[0]!;
    const left = { ...source, length_bars: .5, notes: [source.notes[0]!] };
    const right = { ...source, id: 3, start_bars: .5, length_bars: .5, notes: [{ ...source.notes[1]!, start_beats: 0 }] };
    const after = { ...before, tracks: [{ ...before.tracks[0]!, clips: [left, before.tracks[0]!.clips[1]!, right] }] };
    const result = reconcilePhraseEdits(before, after);
    expect(result.patterns![0]!.notes).toEqual(source.notes);
    expect(new Set(result.tracks[0]!.clips.map((clip) => clip.pattern_id)).size).toBe(3);
    expect(result.patterns!.find((phrase) => phrase.id === result.tracks[0]!.clips[2]!.pattern_id)!.notes).toEqual(right.notes);
  });
  it("does not fork an unchanged duplicated placement", () => {
    const before = fixture();
    const after = { ...before, tracks: [{ ...before.tracks[0]!, clips: [...before.tracks[0]!.clips, { ...before.tracks[0]!.clips[0]!, id: 3, start_bars: 4 }] }] };
    expect(reconcilePhraseEdits(before, after).patterns).toHaveLength(1);
  });
  it("forks a left-edge note trim while preserving the original sibling", () => {
    const before = fixture();
    const source = before.tracks[0]!.clips[0]!;
    const trimmed = { ...source, start_bars: .5, length_bars: .5,
      notes: [{ ...source.notes[1]!, start_beats: 0 }] };
    const after = { ...before, tracks: [{ ...before.tracks[0]!, clips: [trimmed, before.tracks[0]!.clips[1]!] }] };
    const result = reconcilePhraseEdits(before, after);
    expect(result.patterns![0]!.notes).toEqual(source.notes);
    expect(result.tracks[0]!.clips[1]!.pattern_id).toBe(1);
    const variation = result.patterns!.find((phrase) => phrase.id === result.tracks[0]!.clips[0]!.pattern_id)!;
    expect(variation.id).not.toBe(1);
    expect(variation.notes).toEqual(trimmed.notes);
    expect(variation.length_beats).toBe(2);
    expect(result.tracks[0]!.clips[0]!.loop_unit_beats).toBe(2);
  });
  it("keeps geometry-only moves and repeats linked", () => {
    const before = fixture();
    const after = { ...before, tracks: [{ ...before.tracks[0]!, clips: before.tracks[0]!.clips.map((clip) =>
      ({ ...clip, start_bars: clip.start_bars + 2, length_bars: 4, loop: true })) }] };
    const result = reconcilePhraseEdits(before, after);
    expect(result.patterns).toHaveLength(1);
    expect(result.tracks[0]!.clips.every((clip) => clip.pattern_id === 1)).toBe(true);
  });
  it("puts an audio trim into a private canonical phrase so rendering retains the window", () => {
    const before = fixture();
    const sourceAudio = 'file("take.wav")';
    const trimmedAudio = 'file("take.wav") |> window(1.0, 2.0)';
    before.patterns![0]!.audio = sourceAudio;
    before.patterns![0]!.notes = [];
    before.tracks[0]!.clips = before.tracks[0]!.clips.map((clip) => ({ ...clip, audio: sourceAudio, notes: [] }));
    const after = { ...before, tracks: [{ ...before.tracks[0]!, clips: before.tracks[0]!.clips.map((clip) =>
      clip.id === 1 ? { ...clip, audio: trimmedAudio, start_bars: .5, length_bars: .5 } : clip) }] };
    const result = reconcilePhraseEdits(before, after);
    const trimmed = result.tracks[0]!.clips[0]!;
    const authority = result.patterns!.find((phrase) => phrase.id === trimmed.pattern_id)!;
    expect(authority.audio).toBe(trimmedAudio);
    expect(authority.length_beats).toBe(2);
    expect(trimmed.loop_unit_beats).toBe(2);
    expect(result.patterns![0]!.audio).toBe(sourceAudio);
    expect(result.tracks[0]!.clips[1]!.pattern_id).toBe(1);
    expect(result.tracks[0]!.clips[1]!.audio).toBe(sourceAudio);
  });
  it("forks audio content changes even when the placement geometry is unchanged", () => {
    const before = fixture();
    const after = { ...before, tracks: [{ ...before.tracks[0]!, clips: before.tracks[0]!.clips.map((clip) =>
      clip.id === 1 ? { ...clip, audio: 'file("take.wav")', notes: [] } : clip) }] };
    const result = reconcilePhraseEdits(before, after);
    const authority = result.patterns!.find((phrase) => phrase.id === result.tracks[0]!.clips[0]!.pattern_id)!;
    expect(authority.audio).toBe('file("take.wav")');
    expect(authority.notes).toEqual([]);
    expect(result.patterns![0]!.notes).toEqual(before.patterns![0]!.notes);
  });
  it("respects an explicit phrase audio edit over stale placement caches", () => {
    const before = fixture();
    const after = { ...before, patterns: [{ ...before.patterns![0]!, audio: 'file("canonical.wav")' }] };
    const result = reconcilePhraseEdits(before, after);
    expect(result.patterns).toHaveLength(1);
    expect(result.patterns![0]!.audio).toBe('file("canonical.wav")');
  });
  it("assigns a lane sound change to the selected phrase without editing the global sound", () => {
    const before = fixture();
    before.patterns!.push({ ...before.patterns![0]!, id: 2 });
    before.tracks[0]!.clips[1]!.pattern_id = 2;
    const after = { ...before, tracks: [{ ...before.tracks[0]!, instrument: "saw(@pitch)" }] };
    const result = reconcilePhraseEdits(before, after, 2);
    expect(result.instruments![0]!.expression).toBe("sine(@pitch)");
    expect(result.patterns![0]!.instrument_id).toBe(7);
    const selected = result.patterns![1]!;
    expect(result.instruments!.find((sound) => sound.id === selected.instrument_id)!.expression).toBe("saw(@pitch)");
  });
});
