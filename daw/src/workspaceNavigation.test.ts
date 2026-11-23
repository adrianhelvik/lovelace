import { describe, expect, it } from "vitest";
import { presentationForSongOpen, songSwitchBlockedMessage, workspaceEscapeAction, workspaceHandlesKey, type WorkspaceEscapeState } from "./workspaceNavigation";

const base: WorkspaceEscapeState = { fieldFocused: false, motionOpen: false, editorOpen: false, mixerOpen: false, songOpen: false, phraseSelected: false, clipsSelected: false, tracksSelected: false };

describe("Escape closes the innermost thing only", () => {
  it("hides a curve over the lanes before it clears the clips under it or leaves the song", () => {
    expect(workspaceEscapeAction({ ...base, songOpen: true, curveShown: true, clipsSelected: true })).toBe("hide-curves");
    expect(workspaceEscapeAction({ ...base, songOpen: true, curveShown: true, editorOpen: true })).toBe("defer-to-editor");
  });

  it("leaves a text field before it closes the Mixer or the song", () => {
    expect(workspaceEscapeAction({ ...base, fieldFocused: true, mixerOpen: true, songOpen: true })).toBe("leave-field");
  });

  it("clears a selection in the arrangement before it leaves the song", () => {
    expect(workspaceEscapeAction({ ...base, songOpen: true, clipsSelected: true, tracksSelected: true })).toBe("clear-clips");
    expect(workspaceEscapeAction({ ...base, songOpen: true, tracksSelected: true })).toBe("clear-tracks");
    expect(workspaceEscapeAction({ ...base, songOpen: true })).toBe("leave-song");
  });

  it("clears the selected strips in the Mixer before it closes the Mixer", () => {
    expect(workspaceEscapeAction({ ...base, mixerOpen: true, songOpen: true, tracksSelected: true, clipsSelected: true })).toBe("clear-tracks");
    expect(workspaceEscapeAction({ ...base, mixerOpen: true, songOpen: true, clipsSelected: true })).toBe("close-mixer");
  });

  it("leaves the song before it clears the canvas's phrase selection", () => {
    expect(workspaceEscapeAction({ ...base, songOpen: true, phraseSelected: true })).toBe("leave-song");
    expect(workspaceEscapeAction({ ...base, phraseSelected: true })).toBe("leave-phrase");
  });
});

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
