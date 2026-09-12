import { describe, expect, it } from "vitest";
import { presentationForSongOpen, workspaceEscapeAction, type WorkspaceEscapeState } from "./workspaceNavigation";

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
});
