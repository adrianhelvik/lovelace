/** The longest piece of a raw error a message quotes. */
const MAX_QUOTE = 140;

function rawText(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

/**
 * A second part for a "Couldn't …" message: why it failed and what to do,
 * from the error the action received. It starts with a space, so a caller
 * writes `Couldn't save the project.${failureReason(error)}`.
 */
export function failureReason(error: unknown): string {
  const raw = rawText(error).trim();
  // The browser refuses a copy to the clipboard while the window has no focus.
  if ((error instanceof Error && error.name === "NotAllowedError") || /document is not focused|clipboard/i.test(raw)) {
    return " The browser did not allow it. Click in the window and try again.";
  }
  // The page runs outside the Lovelace app, so the bridge to the engine is missing.
  if (/reading 'invoke'|__TAURI|ipc\.localhost|not running in tauri/i.test(raw)) {
    return " This browser has no Lovelace engine. Open the project in the Lovelace app.";
  }
  if (/permission denied|read-only file system/i.test(raw)) return " You don't have permission to write there.";
  if (/no such file or directory/i.test(raw)) return " Its folder no longer exists.";
  if (/no space left/i.test(raw)) return " The disk is full.";
  if (!raw) return " Try again.";
  const quote = raw.length > MAX_QUOTE ? `${raw.slice(0, MAX_QUOTE - 1)}…` : raw.replace(/\.+$/, "");
  return ` The error says: "${quote}". Try again.`;
}
