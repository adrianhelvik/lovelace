import { describe, expect, it } from "vitest";
import { clipEditorTarget, clipIdForEditor, phraseEditorClip, phraseEditorTarget, phraseIdForEditor } from "./editorTarget";
import type { Session } from "./types";

describe("typed editor target", () => {
  it("keeps clip and phrase ids in separate domains even when equal", () => {
    expect(clipIdForEditor(clipEditorTarget(7))).toBe(7);
    expect(phraseIdForEditor(clipEditorTarget(7))).toBeNull();
    expect(phraseIdForEditor(phraseEditorTarget(7))).toBe(7);
    expect(clipIdForEditor(phraseEditorTarget(7))).toBeNull();
  });

  it("projects canonical phrase content without an encoded negative id", () => {
    const session: Session = {
      bpm: 120, time_signature: [4, 4], tracks: [],
      patterns: [{ id: 7, name: "Long", notes: [], length_beats: 8, audio: 'file("x.wav")' }],
    };
    expect(phraseEditorClip(session, 7)).toMatchObject({
      id: 7, pattern_id: 7, length_bars: 2, loop_unit_beats: 8, audio: 'file("x.wav")',
    });
  });
});
