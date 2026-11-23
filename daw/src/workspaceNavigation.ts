export type ArrangementPresentation = "focused" | "split";
export type WorkspaceEscapeAction = "leave-field" | "close-motion" | "defer-to-editor" | "close-mixer" | "hide-curves" | "leave-song" | "leave-phrase" | "clear-clips" | "clear-tracks" | "stop";

export interface WorkspaceEscapeState {
  /** A text field has the focus and did not keep the Escape for itself. */
  fieldFocused: boolean;
  motionOpen: boolean; editorOpen: boolean; mixerOpen: boolean; songOpen: boolean;
  phraseSelected: boolean; clipsSelected: boolean; tracksSelected: boolean;
  /** A lane in the song shows an automation curve over its clips. */
  curveShown?: boolean;
}

/** What one Escape does in the workspace. It closes the innermost thing only:
 *  a text field's edit, then an open panel, then a selection in the view in
 *  front, then that view. Menus and popovers take their Escape before this. */
export function workspaceEscapeAction(state: WorkspaceEscapeState): WorkspaceEscapeAction {
  if (state.fieldFocused) return "leave-field";
  if (state.motionOpen) return "close-motion";
  if (state.editorOpen) return "defer-to-editor";
  // The Mixer covers the arrangement. Its strips show the track selection,
  // and clips are out of sight.
  if (state.mixerOpen) return state.tracksSelected ? "clear-tracks" : "close-mixer";
  // A curve lies over the clips, in front of them and their selection.
  if (state.songOpen && state.curveShown) return "hide-curves";
  if (state.clipsSelected) return "clear-clips";
  if (state.tracksSelected) return "clear-tracks";
  if (state.songOpen) return "leave-song";
  if (state.phraseSelected) return "leave-phrase";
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
