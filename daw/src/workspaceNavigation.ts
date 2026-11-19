export type ArrangementPresentation = "focused" | "split";
export type WorkspaceEscapeAction = "close-motion" | "defer-to-editor" | "close-mixer" | "leave-song" | "leave-phrase" | "clear-clips" | "clear-tracks" | "stop";

export interface WorkspaceEscapeState {
  motionOpen: boolean; editorOpen: boolean; mixerOpen: boolean; songOpen: boolean;
  phraseSelected: boolean; clipsSelected: boolean; tracksSelected: boolean;
}

/** One dismissal ladder for the workspace. Local editors consume Escape first. */
export function workspaceEscapeAction(state: WorkspaceEscapeState): WorkspaceEscapeAction {
  if (state.motionOpen) return "close-motion";
  if (state.editorOpen) return "defer-to-editor";
  if (state.mixerOpen) return "close-mixer";
  if (state.songOpen) return "leave-song";
  if (state.phraseSelected) return "leave-phrase";
  if (state.clipsSelected) return "clear-clips";
  if (state.tracksSelected) return "clear-tracks";
  return "stop";
}

export function presentationForSongOpen(intent: "default" | "zoom" | "drag" = "default"): ArrangementPresentation {
  return intent === "drag" ? "split" : "focused";
}

/** Text fields own typing shortcuts, but an unconsumed Escape still climbs the workspace dismissal ladder. */
export function workspaceHandlesKey(key: string, textEntryTarget: boolean): boolean {
  return !textEntryTarget || key === "Escape";
}

/** Why the app cannot switch songs right now, or null when it can. */
export function songSwitchBlockedMessage(state: { recording: boolean; sourceDraft: boolean }): string | null {
  if (state.recording) return "Stop recording first.";
  if (state.sourceDraft) return "Apply or discard your source changes first.";
  return null;
}
