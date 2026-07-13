import { invoke } from "@tauri-apps/api/core";
import { open as openDialog, save as saveDialog } from "@tauri-apps/plugin-dialog";

import type { Session, WavPeaks } from "./types";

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

/** Tagged result of `openProject`. `session` covers native projects,
 *  imported MIDI, and imported `.lace` scripts (all three produce a Session
 *  ready to load). The `.lace` import is lossy on concepts the Session can't
 *  model — see `lace_import.rs` on the Rust side. */
export type OpenResult = { kind: "session"; session: Session; path: string | null };

/** Show the open-file dialog and resolve the user's choice. */
export async function openProject(): Promise<OpenResult | null> {
  const ext = await projectExtension();
  const result = await openDialog({
    multiple: false,
    directory: false,
    filters: [
      { name: "Lovelace DAW project", extensions: [ext] },
      { name: "Lovelace script", extensions: ["lace"] },
      { name: "MIDI file", extensions: ["mid", "midi"] },
    ],
  });
  if (!result || typeof result !== "string") return null;
  const lower = result.toLowerCase();
  if (lower.endsWith(".lace")) {
    // `.lace` imports as a new untitled session — the file is the source
    // material, but the DAW edits a (lossy) snapshot of it. Round-tripping
    // back to the original `.lace` is not supported.
    const session = await invoke<Session>("import_lace", { path: result });
    return { kind: "session", session, path: null };
  }
  if (lower.endsWith(".mid") || lower.endsWith(".midi")) {
    const session = await invoke<Session>("import_midi", { path: result });
    return { kind: "session", session, path: null };
  }
  const session = await invoke<Session>("open_project", { path: result });
  return { kind: "session", session, path: result };
}

/** Render a `.lace` file end-to-end and play it through the DAW's audio
 *  engine. The current Session is untouched. Throws on render error. */
export async function auditionLace(path: string): Promise<void> {
  await invoke("audition_lace", { path });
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

/** Open the file dialog for picking a sample (.wav) to use as an instrument.
 *  Returns the absolute path, or `null` if the dialog was cancelled. */
export async function pickSampleFile(): Promise<string | null> {
  const result = await openDialog({
    multiple: false,
    directory: false,
    filters: [{ name: "WAV Audio", extensions: ["wav"] }],
  });
  if (!result || typeof result !== "string") return null;
  return result;
}

/** Read the WAV header at `path` and return its duration in seconds.
 *  Returns `null` on any error (bad path, unsupported format) — callers
 *  should treat that as "duration unknown" rather than re-throwing. */
export async function readWavDuration(path: string): Promise<number | null> {
  try {
    return await invoke<number>("read_wav_duration", { path });
  } catch (_) {
    return null;
  }
}

/** Read a WAV's peak envelope at `path`, downsampled to `buckets` points.
 *  Each value is the per-bucket absolute-max amplitude, clamped to [0, 1].
 *  Returns separate L/R lanes for a stereo source (`right` is set) and a single
 *  lane for mono (`right` is `null`). Returns `null` on any error (callers fall
 *  back to no waveform). */
export async function readWavPeaks(
  path: string,
  buckets: number,
): Promise<WavPeaks | null> {
  try {
    return await invoke<WavPeaks>("read_wav_peaks", { path, buckets });
  } catch (_) {
    return null;
  }
}

/** Input device format reported when microphone capture starts (sprint 567). */
export interface RecordInfo {
  sample_rate: number;
  channels: number;
}

/** Result of stopping a microphone capture: the written WAV plus what the
 *  frontend needs to place and size an audio clip. */
export interface RecordResult {
  path: string;
  sample_rate: number;
  channels: number;
  duration_secs: number;
  /** Transport beat where recording began — where the clip should land. */
  start_beat: number;
  /** Round-trip latency compensation in ms — currently always 0 (see the
   *  sprint-567 doc's "Latency" section). */
  latency_hint_ms: number;
}

/** Begin capturing from the default microphone. `startBeat` is the transport
 *  position where the take should land. `countInSecs` (sprint 569) is the
 *  metronome-only count-in before the take: the input stream opens immediately
 *  and the backend trims that many seconds off the front so the take begins at
 *  `startBeat`. Pass 0 (the default) for no count-in. */
export async function startRecording(
  startBeat: number,
  countInSecs = 0,
  device: string | null = null,
): Promise<RecordInfo> {
  return await invoke<RecordInfo>("start_recording", { startBeat, countInSecs, device });
}

/** One selectable audio input, for the Rec-button device picker (sprint 572). */
export interface InputDevice {
  name: string;
  is_default: boolean;
}

/** Enumerate the host's audio input devices (name + default flag). Returns an
 *  empty list outside the Tauri shell / on enumeration failure. */
export async function listInputDevices(): Promise<InputDevice[]> {
  try {
    return await invoke<InputDevice[]>("list_input_devices");
  } catch {
    return [];
  }
}

/** Start the lightweight input-monitoring stream so the meter shows live level
 *  while a track is armed. `device` picks the input by name (or default). */
export async function startInputMeter(device: string | null): Promise<void> {
  try {
    await invoke("start_input_meter", { device });
  } catch {
    /* no mic / no Tauri bridge — the meter just stays flat */
  }
}

/** Stop the input-monitoring stream. */
export async function stopInputMeter(): Promise<void> {
  try {
    await invoke("stop_input_meter");
  } catch {
    /* nothing running */
  }
}

/** Enable/disable input monitoring — passthrough of the armed track's input to
 *  the output so a singer hears themselves through the DAW (sprint 575).
 *  Default OFF (feedback risk on laptop speakers). */
export async function setInputMonitoring(enabled: boolean): Promise<void> {
  try {
    await invoke("set_input_monitoring", { enabled });
  } catch {
    /* no Tauri bridge — nothing to toggle */
  }
}

/** Poll the current input peak (linear 0..1+). 0 when nothing is monitoring. */
export async function getInputLevel(): Promise<number> {
  try {
    return await invoke<number>("get_input_level");
  } catch {
    return 0;
  }
}

/** Enumerate the host's MIDI input ports (names) for the Rec-button port picker
 *  (sprint 573). Returns an empty list outside Tauri / on enumeration failure. */
export async function listMidiInputs(): Promise<string[]> {
  try {
    return await invoke<string[]>("list_midi_inputs");
  } catch {
    return [];
  }
}

/** Start listening for live MIDI on `port` (or the first available). The backend
 *  forwards note events over the `midi://event` Tauri event. Returns the name of
 *  the port that actually opened, or `null` if none could be opened (no ports /
 *  no Tauri bridge) — callers treat that as "no live MIDI". */
export async function startMidiInput(port: string | null): Promise<string | null> {
  try {
    return await invoke<string>("start_midi_input", { port });
  } catch {
    return null;
  }
}

/** Stop the live MIDI-input listener (close the port). */
export async function stopMidiInput(): Promise<void> {
  try {
    await invoke("stop_midi_input");
  } catch {
    /* nothing listening / no Tauri bridge */
  }
}

/** Stop the in-progress capture and write it to a WAV. `dir` co-locates the
 *  file with the saved project when available; pass `null` to let the backend
 *  use its per-user recordings folder. */
export async function stopRecording(dir: string | null): Promise<RecordResult> {
  return await invoke<RecordResult>("stop_recording", { dir });
}

/** Directory portion of a saved project path, for co-locating recordings.
 *  Returns `null` for an unsaved project (no path) or a bare filename. */
export function projectDir(path: string | null): string | null {
  if (!path) return null;
  const slash = Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\"));
  return slash > 0 ? path.slice(0, slash) : null;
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
