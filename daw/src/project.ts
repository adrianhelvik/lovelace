import { invoke } from "@tauri-apps/api/core";
import { open as openDialog, save as saveDialog } from "@tauri-apps/plugin-dialog";

import type { Session } from "./types";

let cachedExtension: string | null = null;

const FALLBACK_DEFAULT: Session = {
  bpm: 120,
  time_signature: [4, 4],
  tracks: [
    {
      id: 1,
      name: "lead",
      instrument: "saw(@pitch) -> lpf(1000, 0.5)",
      clips: [
        {
          id: 1,
          start_bars: 0,
          length_bars: 1,
          notes: [
            { pitch: 60, start_beats: 0, length_beats: 1, velocity: 0.8 },
            { pitch: 64, start_beats: 1, length_beats: 1, velocity: 0.8 },
            { pitch: 67, start_beats: 2, length_beats: 2, velocity: 0.8 },
          ],
        },
      ],
    },
  ],
};

async function projectExtension(): Promise<string> {
  if (cachedExtension !== null) return cachedExtension;
  try {
    cachedExtension = await invoke<string>("project_extension");
  } catch {
    cachedExtension = "lvld";
  }
  return cachedExtension;
}

export async function newProject(): Promise<Session> {
  try {
    return await invoke<Session>("new_project_session");
  } catch {
    // Outside Tauri (e.g. plain dev-browser visit) — fall back to a default
    return JSON.parse(JSON.stringify(FALLBACK_DEFAULT));
  }
}

/** Open a project file, or import a MIDI file. For a `.mid`/`.midi` pick the
 *  returned `path` is `null` — the imported session is "untitled" until saved
 *  as a project. */
export async function openProject(): Promise<
  { session: Session; path: string | null } | null
> {
  const ext = await projectExtension();
  const result = await openDialog({
    multiple: false,
    directory: false,
    filters: [
      { name: "Lovelace DAW project", extensions: [ext] },
      { name: "MIDI file", extensions: ["mid", "midi"] },
    ],
  });
  if (!result || typeof result !== "string") return null;
  const lower = result.toLowerCase();
  if (lower.endsWith(".mid") || lower.endsWith(".midi")) {
    const session = await invoke<Session>("import_midi", { path: result });
    return { session, path: null };
  }
  const session = await invoke<Session>("open_project", { path: result });
  return { session, path: result };
}

export async function saveProjectAs(
  session: Session,
): Promise<{ path: string } | null> {
  const ext = await projectExtension();
  const path = await saveDialog({
    defaultPath: `untitled.${ext}`,
    filters: [{ name: "Lovelace DAW project", extensions: [ext] }],
  });
  if (!path) return null;
  await invoke("save_project", { session, path });
  return { path };
}

export async function saveProjectTo(session: Session, path: string): Promise<void> {
  await invoke("save_project", { session, path });
}

/** Bounce the session to a WAV file. When `range` is given (`[startBeat,
 *  endBeat]` in beats) only those bars are written; otherwise the whole song. */
export async function bounceToWav(
  session: Session,
  range?: [number, number] | null,
): Promise<{ path: string } | null> {
  const path = await saveDialog({
    defaultPath: range ? "bounce-region.wav" : "bounce.wav",
    filters: [{ name: "WAV Audio", extensions: ["wav"] }],
  });
  if (!path) return null;
  const [startBeat, endBeat] = range ?? [0, 0];
  await invoke("bounce_session", { session, path, startBeat, endBeat });
  return { path };
}

/** Render each (non-folder) track to its own WAV in a folder the user picks.
 *  Returns the written paths, or `null` if the dialog was cancelled. */
export async function exportStems(
  session: Session,
): Promise<{ dir: string; files: string[] } | null> {
  const dir = await openDialog({ directory: true, title: "Choose a folder for the stems" });
  if (!dir || Array.isArray(dir)) return null;
  const files = await invoke<string[]>("export_stems", { session, dir });
  return { dir, files };
}

export async function exportMidi(
  session: Session,
): Promise<{ path: string } | null> {
  const path = await saveDialog({
    defaultPath: "export.mid",
    filters: [{ name: "Standard MIDI File", extensions: ["mid"] }],
  });
  if (!path) return null;
  await invoke("export_midi", { session, path });
  return { path };
}

/** Recently-opened-projects list. Persisted on the Tauri side. Returns `[]`
 *  when running outside Tauri (the IPC throws). Most-recent first. */
export async function getRecents(): Promise<string[]> {
  try {
    return await invoke<string[]>("recents_get");
  } catch {
    return [];
  }
}

/** Push `path` to the front of the recents list (dedup + cap server-side).
 *  Returns the new list, or `null` if running outside Tauri. */
export async function pushRecent(path: string): Promise<string[] | null> {
  try {
    return await invoke<string[]>("recents_push", { path });
  } catch {
    return null;
  }
}

/** Open a project at a known path (no file dialog). Used by the recents menu. */
export async function openProjectAt(
  path: string,
): Promise<{ session: Session; path: string }> {
  const session = await invoke<Session>("open_project", { path });
  return { session, path };
}
