// The frontend half of the native menu bar (daw/src-tauri/src/menu.rs).
//
// A click on a menu item arrives as `menu://action` with the item's id. An
// item with a keyboard shortcut presses that shortcut on the page, so it runs
// exactly what the key runs, in the arrangement and in the piano roll. Items
// without a shortcut call a handler.
//
// The Edit menu holds the system's own text items while a text field has
// focus. This module tells the menu when that changes.

import { invoke as tauriInvoke } from "@tauri-apps/api/core";
import { listen as tauriListen } from "@tauri-apps/api/event";
import { isTextEntry } from "./keyTarget";

interface Chord {
  key: string;
  mod?: boolean;
  shift?: boolean;
}

/** The in-app shortcut of each menu item that has one. The accelerators in
 *  menu.rs show the same keys. */
const SHORTCUTS: Record<string, Chord> = {
  new: { key: "n", mod: true },
  open: { key: "o", mod: true },
  save: { key: "s", mod: true },
  "save-as": { key: "S", mod: true, shift: true },
  "export-audio": { key: "b", mod: true },
  undo: { key: "z", mod: true },
  redo: { key: "Z", mod: true, shift: true },
  cut: { key: "x", mod: true },
  copy: { key: "c", mod: true },
  paste: { key: "v", mod: true },
  duplicate: { key: "d", mod: true },
  delete: { key: "Backspace" },
  "select-all": { key: "a", mod: true },
  "view-source": { key: "L", mod: true, shift: true },
};

export interface MenuHandlers {
  openDemo: () => void;
  exportStems: () => void;
  exportMidi: () => void;
  toggleMixer: () => void;
  togglePatch: () => void;
  toggleMixCheck: () => void;
  toggleSounds: () => void;
  showShortcuts: () => void;
  openAudioSettings: () => void;
  openRecent: (path: string) => void;
}

const isMac = () => typeof navigator !== "undefined" && /Mac|iPhone|iPad/.test(navigator.platform);

/** Press `chord` on the page. The keydown starts at `document.body`, so the
 *  app's shortcuts run even while a text field has focus. */
function press(chord: Chord) {
  const mod = chord.mod === true;
  document.body.dispatchEvent(new KeyboardEvent("keydown", {
    key: chord.key,
    metaKey: mod && isMac(),
    ctrlKey: mod && !isMac(),
    shiftKey: chord.shift === true,
    bubbles: true,
    cancelable: true,
  }));
}

export function runMenuAction(action: string, handlers: MenuHandlers): void {
  const chord = SHORTCUTS[action];
  if (chord) {
    press(chord);
    return;
  }
  switch (action) {
    case "open-demo": handlers.openDemo(); break;
    case "export-stems": handlers.exportStems(); break;
    case "export-midi": handlers.exportMidi(); break;
    case "view-mixer": handlers.toggleMixer(); break;
    case "view-patch": handlers.togglePatch(); break;
    case "view-mix-check": handlers.toggleMixCheck(); break;
    case "view-sounds": handlers.toggleSounds(); break;
    case "audio-settings": handlers.openAudioSettings(); break;
    case "view-shortcuts":
    case "help-shortcuts": handlers.showShortcuts(); break;
  }
}

export function windowTitle(projectName: string, edited: boolean): string {
  return `${projectName}${edited ? " (edited)" : ""} — Lovelace`;
}

interface Bridge {
  invoke: (command: string, args: Record<string, unknown>) => Promise<unknown>;
  listen: (event: string, handler: (event: { payload: string }) => void) => Promise<() => void>;
}

/** Run menu clicks, and keep the Edit menu in step with the focused element.
 *  Resolves to a function that disconnects both. */
export async function connectMenuBar(
  handlers: MenuHandlers,
  bridge: Bridge = { invoke: tauriInvoke, listen: tauriListen },
): Promise<() => void> {
  let editing = false;
  const report = (next: boolean) => {
    if (next === editing) return;
    editing = next;
    void bridge.invoke("menu_set_text_editing", { editing: next }).catch(() => {});
  };
  const onFocusIn = (event: FocusEvent) => report(isTextEntry(event.target));
  const onFocusOut = (event: FocusEvent) => report(isTextEntry(event.relatedTarget));
  // A focused field can leave the page without a focusout, so a key press
  // checks again before the menu sees the key.
  const onKeyDown = () => report(isTextEntry(document.activeElement));
  document.addEventListener("focusin", onFocusIn);
  document.addEventListener("focusout", onFocusOut);
  window.addEventListener("keydown", onKeyDown, true);

  const registrations = [
    bridge.listen("menu://action", (event) => runMenuAction(event.payload, handlers)),
    bridge.listen("menu://open-recent", (event) => handlers.openRecent(event.payload)),
  ];
  const removePage = () => {
    document.removeEventListener("focusin", onFocusIn);
    document.removeEventListener("focusout", onFocusOut);
    window.removeEventListener("keydown", onKeyDown, true);
  };
  const settled = await Promise.allSettled(registrations);
  const unlisten = settled.flatMap((result) => result.status === "fulfilled" ? [result.value] : []);
  const refused = settled.find((result) => result.status === "rejected");
  // When the backend refuses one menu event, the menu does not work, so every
  // listener goes, the registered ones included.
  if (refused) {
    removePage();
    unlisten.forEach((stop) => stop());
    throw refused.reason;
  }
  return () => {
    removePage();
    unlisten.forEach((stop) => stop());
  };
}
