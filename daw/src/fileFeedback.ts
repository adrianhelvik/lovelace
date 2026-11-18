import { showToast } from "./toasts";

export function fileName(path: string): string {
  return path.slice(path.lastIndexOf("/") + 1);
}

/** A second sentence for the file system failures a user can fix, or "". */
function fileProblem(raw: string): string {
  if (/permission denied|read-only file system/i.test(raw)) return " You don't have permission to write there.";
  if (/no such file or directory/i.test(raw)) return " Its folder no longer exists.";
  if (/no space left/i.test(raw)) return " The disk is full.";
  return "";
}

function rawText(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

/** Run one project save. A failure logs the raw error, shows an error toast and
 *  resolves null, the same as a cancelled save dialog. `target` is the file
 *  being written when it is known before the save starts. */
export async function saveOrReport(
  target: string | null,
  save: () => Promise<string | null>,
): Promise<string | null> {
  try {
    return await save();
  } catch (error) {
    console.error("save failed", error);
    const what = target ? fileName(target) : "the project";
    showToast(`Couldn't save ${what}.${fileProblem(rawText(error))}`, "error");
    return null;
  }
}

/** Log an export failure and show it as an error toast. `what` completes
 *  "Couldn't export …", for example "the audio file". */
export function reportExportFailure(what: string, error: unknown): void {
  console.error(`export of ${what} failed`, error);
  showToast(`Couldn't export ${what}.${fileProblem(rawText(error))}`, "error");
}

export interface StatusTicket {
  /** Show the outcome, then clear it after `clearAfterMs`. */
  finish(label: string, clearAfterMs?: number): void;
  clear(): void;
}

/** The short status text in the header. Each `begin` returns a ticket, and a
 *  ticket changes the text only while no later `begin` has replaced it, so a
 *  slow or finished export never clears the label of a newer one. */
export function createStatusLabel(set: (label: string | null) => void) {
  let current = 0;
  function begin(label: string): StatusTicket {
    const mine = ++current;
    set(label);
    const owns = () => current === mine;
    return {
      finish(outcome, clearAfterMs = 4000) {
        if (!owns()) return;
        set(outcome);
        setTimeout(() => { if (owns()) set(null); }, clearAfterMs);
      },
      clear() { if (owns()) set(null); },
    };
  }
  /** Show a label that is already the outcome, then clear it. */
  function flash(label: string, clearAfterMs?: number) {
    begin(label).finish(label, clearAfterMs);
  }
  return { begin, flash };
}
