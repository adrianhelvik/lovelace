import { describe, expect, it } from "vitest";
import { presentationForSongOpen, songSwitchBlockedMessage, workspaceEscapeAction, workspaceHandlesKey, type WorkspaceEscapeState } from "./workspaceNavigation";

const base: WorkspaceEscapeState = { motionOpen: false, editorOpen: false, mixerOpen: false, songOpen: false, phraseSelected: false, clipsSelected: false, tracksSelected: false };

describe("workspace navigation", () => {
  it("focuses direct song navigation and preserves the canvas for a drag", () => {
    expect(presentationForSongOpen("default")).toBe("focused");
    expect(presentationForSongOpen("zoom")).toBe("focused");
    expect(presentationForSongOpen("drag")).toBe("split");
  });
  it("dismisses the nearest app-owned surface before leaving the song", () => {
    expect(workspaceEscapeAction({ ...base, songOpen: true, mixerOpen: true, phraseSelected: true })).toBe("close-mixer");
    expect(workspaceEscapeAction({ ...base, songOpen: true, phraseSelected: true })).toBe("leave-song");
    expect(workspaceEscapeAction({ ...base, editorOpen: true, songOpen: true })).toBe("defer-to-editor");
  });
  it("lets an unconsumed Escape leave a focused text target without stealing typing shortcuts", () => {
    expect(workspaceHandlesKey("Escape", true)).toBe(true);
    expect(workspaceHandlesKey("Backspace", true)).toBe(false);
    expect(workspaceHandlesKey("Space", false)).toBe(true);
  });
  it("says in plain words what to finish before switching songs", () => {
    expect(songSwitchBlockedMessage({ recording: true, sourceDraft: false })).toBe("Stop recording first.");
    expect(songSwitchBlockedMessage({ recording: true, sourceDraft: true })).toBe("Stop recording first.");
    expect(songSwitchBlockedMessage({ recording: false, sourceDraft: true })).toBe("Apply or discard your source changes first.");
    expect(songSwitchBlockedMessage({ recording: false, sourceDraft: false })).toBeNull();
  });
});
