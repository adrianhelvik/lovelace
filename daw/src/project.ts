import { migrateSessionToProject, normalizeProjectDocument } from "./projectDocument";
import { invoke } from "@tauri-apps/api/core";
import { open as openDialog, save as saveDialog } from "@tauri-apps/plugin-dialog";

import type { EffectSpec, Note, ProjectDocument, Session } from "./types";
import type { AudioPeaks } from "./types";
import { fileExtension, fileFilter, type ExportFormat, type ExportOptions, type ExportReport, type LoudnessReport } from "./exportSettings";
import type { Profile, Report } from "./mixCheck";

let cachedExtension: string | null = null;

// The bundled demo song "Copper Sunrise", for use outside Tauri. It is the
// same song as `default_session()` in src-tauri/src/project.rs, which the app
// loads. Read the comments there for why each sound is set the way it is.
// New projects start blank.
const n = (pitch: number, start: number, len: number, vel: number): Note => ({
  pitch,
  start_beats: start,
  length_beats: len,
  velocity: vel,
});
const fx = (kind: string, params: number[]): EffectSpec => ({ kind, params, enabled: true });
/** A length in beats as seconds at 124 BPM, to a tenth of a millisecond. */
const beats = (count: number) => Math.round((count * 60) / 124 * 10_000) / 10_000;

function buildFallbackDemo(): Session {
  const padNotes: Note[] = [
    n(53, 0, 4, 0.62), n(56, 0, 4, 0.62), n(60, 0, 4, 0.62),
    n(49, 4, 4, 0.62), n(53, 4, 4, 0.62), n(56, 4, 4, 0.62),
    n(56, 8, 4, 0.62), n(60, 8, 4, 0.62), n(63, 8, 4, 0.62),
    n(51, 12, 4, 0.62), n(55, 12, 4, 0.62), n(58, 12, 4, 0.62),
  ];

  const arpBar = (start: number, t: [number, number, number, number]): Note[] => {
    const seq = [t[0], t[1], t[2], t[3], t[2], t[1], t[0], t[1]];
    return seq.map((p, i) => n(p, start + i * 0.5, 0.5, i % 2 === 0 ? 0.5 : 0.42));
  };
  const arpNotes: Note[] = [
    ...arpBar(0, [65, 68, 72, 77]),
    ...arpBar(4, [61, 65, 68, 73]),
    ...arpBar(8, [68, 72, 75, 80]),
    ...arpBar(12, [63, 67, 70, 75]),
  ];

  const bassBar = (start: number, root: number): Note[] =>
    [0.5, 1.5, 2.5, 3.5].map((o) => n(root, start + o, 0.5, 0.9));
  const bassNotes: Note[] = [...bassBar(0, 41), ...bassBar(4, 37), ...bassBar(8, 44), ...bassBar(12, 39)];

  const subNotes: Note[] = [n(29, 0, 4, 0.95), n(25, 4, 4, 0.95), n(32, 8, 4, 0.95), n(27, 12, 4, 0.95)];

  const kickNotes: Note[] = [n(36, 0, 0.5, 0.98), n(36, 1, 0.5, 0.85), n(36, 2, 0.5, 0.9), n(36, 3, 0.5, 0.85)];
  const hatNotes: Note[] = [n(72, 0.5, 0.25, 0.5), n(72, 1.5, 0.25, 0.55), n(72, 2.5, 0.25, 0.5), n(72, 3.5, 0.25, 0.6)];

  const leadNotes: Note[] = [
    // First phrase (bars 0–3).
    n(72, 0, 1, 0.9), n(70, 1, 0.5, 0.72), n(68, 1.5, 0.5, 0.8), n(72, 2, 1, 0.85), n(68, 3, 1, 0.7),
    n(65, 4, 1.5, 0.92), n(68, 5.5, 0.5, 0.68), n(73, 6, 1, 0.98), n(72, 7, 1, 0.8),
    n(75, 8, 1, 0.96), n(72, 9, 0.5, 0.74), n(68, 9.5, 0.5, 0.8), n(70, 10, 1, 0.86), n(68, 11, 1, 0.7),
    n(65, 12, 2, 0.9), n(68, 14, 1, 0.7), n(72, 15, 1, 0.86),
    // Second phrase (bars 4–7), a register higher, peaking on A♭5.
    n(75, 16, 1, 0.88), n(77, 17, 1, 0.95), n(72, 18, 0.5, 0.72), n(68, 18.5, 0.5, 0.8), n(72, 19, 1, 0.82),
    n(73, 20, 1.5, 0.9), n(77, 21.5, 0.5, 0.7), n(80, 22, 1, 0.98), n(77, 23, 1, 0.8),
    n(75, 24, 1, 0.92), n(72, 25, 0.5, 0.7), n(75, 25.5, 0.5, 0.82), n(68, 26, 1, 0.85), n(72, 27, 1, 0.72),
    n(70, 28, 2, 0.9), n(68, 30, 1, 0.68), n(65, 31, 1, 0.86),
  ];

  const padFilter: EffectSpec = {
    ...fx("lpf", [2000, 0.2]),
    param_automation: { 0: [{ beat: 0, value: 600 }, { beat: 16, value: 2000 }] },
  };
  const duck = (target: number, amount_db: number, attack_ms: number, release_ms: number) => ({
    trigger: "t_1", target: `t_${target}`, amount_db, attack_ms, release_ms, modified: true,
  });

  return {
    bpm: 124,
    time_signature: [4, 4],
    master_volume: 1,
    swing: 0,
    title: "Copper Sunrise",
    master_effects: [fx("compress", [-21, 2, 0.01, 0.15, 13.5]), fx("limit", [-2.5, 0.05])],
    ducks: [duck(3, -8, 4, 190), duck(8, -12, 2, 120)],
    tracks: [
      {
        id: 1, name: "Kick", instrument: "kick(0.5)", volume: 0.9, color: "#e8563f",
        clips: [{ id: 10, start_bars: 2, length_bars: 14, loop: true, notes: kickNotes }],
      },
      {
        id: 2, name: "Bass", instrument: "saw(@pitch) -> lpf(300 + @velocity*900, 0.45) -> adsr(0.002, 0.22, 0.25, 0.06)",
        effects: [fx("hpf", [70, 0.1]), fx("drive", [0.25])], volume: 0.72, color: "#d99a3a",
        clips: [{ id: 20, start_bars: 4, length_bars: 12, loop: true, notes: bassNotes }],
      },
      {
        id: 8, name: "Sub", instrument: "sine(@pitch) -> adsr(0.01, 0.1, 1.0, 0.08)", volume: 0.14, color: "#8a5a2a",
        clips: [{ id: 80, start_bars: 4, length_bars: 12, loop: true, notes: subNotes }],
      },
      {
        id: 3, name: "Pad", instrument: "supersaw(@pitch, 7, 18, 0.8) -> adsr(0.45, 0.8, 0.85, 1.4)",
        effects: [fx("hpf", [180, 0.1]), padFilter, fx("chorus", [0.6, 3.0, 0.3]), fx("reverb", [0.62, 0.45, 0.3])],
        volume: 0.75, automation: { volume: [{ beat: 0, value: 0.5 }, { beat: 16, value: 0.75 }] },
        color: "#6a8cc7",
        clips: [{ id: 30, start_bars: 0, length_bars: 16, loop: true, notes: padNotes }],
      },
      {
        id: 4, name: "Lead", instrument: "saw(@pitch) -> lpf(2000 + @velocity*4000, 0.3) -> adsr(0.01, 0.35, 0.7, 0.25)",
        effects: [fx("chorus", [0.5, 2.5, 0.25]), fx("delay", [beats(0.75), 0.3, 0.22]), fx("reverb", [0.5, 0.4, 0.25])],
        volume: 0.95, pan: -0.1, color: "#c77dbb",
        clips: [{ id: 40, start_bars: 8, length_bars: 8, loop: false, notes: leadNotes }],
      },
      {
        id: 5, name: "Arp", instrument: "square(@pitch) -> lpf_env(1200, 4500, 0.3) -> adsr(0.002, 0.2, 0.0, 0.1)",
        effects: [fx("hpf", [400, 0.1]), fx("delay", [beats(0.375), 0.3, 0.22]), fx("reverb", [0.5, 0.4, 0.3])],
        volume: 1.4, pan: 0.3, color: "#5fb98e",
        clips: [{ id: 50, start_bars: 0, length_bars: 16, loop: true, notes: arpNotes }],
      },
      {
        id: 6, name: "Hats", instrument: "hat(0.08)", effects: [fx("lpf", [14000, 0.1])],
        volume: 1.45, pan: -0.25, swing: 0.12, color: "#9aa0a6",
        clips: [{ id: 60, start_bars: 2, length_bars: 14, loop: true, notes: hatNotes }],
      },
    ],
  };
}

const FALLBACK_DEMO: Session = buildFallbackDemo();

function blankSession(): Session {
  return {
    bpm: 120,
    time_signature: [4, 4],
    master_volume: 1,
    master_pan: 0,
    swing: 0,
    metronome_volume: 0.5,
    tracks: [],
  };
}

async function projectExtension(): Promise<string> {
  if (cachedExtension !== null) return cachedExtension;
  try {
    cachedExtension = await invoke<string>("project_extension");
  } catch {
    cachedExtension = "lvld";
  }
  return cachedExtension;
}

/** What the app was asked to open at startup: the demo song or a project
 *  file. Null when it was started without a request. */
export type StartupRequest = { kind: "demo" } | { kind: "project"; path: string };

export async function startupRequest(): Promise<StartupRequest | null> {
  try {
    return await invoke<StartupRequest | null>("startup_request");
  } catch {
    return null;
  }
}

export async function newProject(): Promise<Session> {
  try {
    return await invoke<Session>("new_project_session");
  } catch {
    // Outside Tauri (e.g. plain dev-browser visit) — keep the same blank-New
    // contract as the desktop shell.
    return blankSession();
  }
}

/** Load the bundled composition explicitly. It demonstrates Lovelace without
 * making the user delete someone else's music before starting their own. */
export async function demoProject(): Promise<Session> {
  try {
    return await invoke<Session>("demo_project_session");
  } catch {
    return JSON.parse(JSON.stringify(FALLBACK_DEMO));
  }
}

/** Tagged result of `openProject`. `session` covers native projects,
 *  imported MIDI, and imported `.lace` scripts (all three produce a Session
 *  ready to load). The `.lace` import is lossy on concepts the Session can't
 *  model — see `lace_import.rs` on the Rust side. */
export type OpenResult = { kind: "project"; project: ProjectDocument; path: string | null };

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
    return { kind: "project", project: migrateSessionToProject(session), path: null };
  }
  if (lower.endsWith(".mid") || lower.endsWith(".midi")) {
    const session = await invoke<Session>("import_midi", { path: result });
    return { kind: "project", project: migrateSessionToProject(session), path: null };
  }
  const project = await invoke<ProjectDocument>("open_project", { path: result });
  return { kind: "project", project: normalizeProjectDocument(project), path: result };
}

/** Render a `.lace` file end-to-end and play it through the DAW's audio
 *  engine. The current Session is untouched. Throws on render error. */
export async function auditionLace(path: string): Promise<void> {
  // Its start comes after a render, so it needs a number reserved now.
  const serial = await invoke<number>("transport_reserve");
  await invoke("audition_lace", { path, serial });
}

/** A file name for a save dialog: `name` with the extension `ext`. A saved
 *  project's extension is dropped first. Characters a file name cannot hold
 *  become a dash, and an empty name becomes "Untitled". */
export function suggestedFileName(name: string, ext: string): string {
  const stem = name
    .trim()
    .replace(/\.(lvld|json|lace)$/i, "")
    .replace(/[\/\\:*?"<>|]/g, "-")
    .trim();
  return `${stem || "Untitled"}.${ext}`;
}

/** `name` is the project's name, suggested as the file name. */
export async function saveProjectAs(
  project: ProjectDocument,
  name: string,
): Promise<{ path: string } | null> {
  const ext = await projectExtension();
  const path = await saveDialog({
    defaultPath: suggestedFileName(name, ext),
    filters: [{ name: "Lovelace DAW project", extensions: [ext] }],
  });
  if (!path) return null;
  await invoke("save_project", { project, path });
  return { path };
}

export async function saveProjectTo(project: ProjectDocument, path: string): Promise<void> {
  await invoke("save_project", { project, path });
}

/** Bounce the session to a WAV file. When `range` is given (`[startBeat,
 *  endBeat]` in beats) only those bars are written; otherwise the whole song.
 *  `name` is suggested as the file name. */
export async function bounceToWav(
  session: Session,
  range: [number, number] | null,
  name: string,
): Promise<{ path: string } | null> {
  const path = await saveDialog({
    defaultPath: suggestedFileName(range ? `${name} (loop region)` : name, "wav"),
    filters: [{ name: "WAV Audio", extensions: ["wav"] }],
  });
  if (!path) return null;
  const [startBeat, endBeat] = range ?? [0, 0];
  await invoke("bounce_session", { session, path, startBeat, endBeat });
  return { path };
}

/** Ask where to write the mix, with the extension and file type of `format`.
 *  Resolves null when the dialog is cancelled. */
export async function pickExportPath(name: string, format: ExportFormat): Promise<string | null> {
  return await saveDialog({
    defaultPath: suggestedFileName(name, fileExtension(format)),
    filters: [fileFilter(format)],
  });
}

/** Ask for the folder the stems go to. Resolves null when cancelled. */
export async function pickStemsFolder(): Promise<string | null> {
  const dir = await openDialog({ directory: true, title: "Choose a folder for the stems" });
  return !dir || Array.isArray(dir) ? null : dir;
}

/** Write the mix to `path`. `range` is `[startBeat, endBeat]`, or null for
 *  the whole song. */
export async function exportMix(
  session: Session,
  path: string,
  range: [number, number] | null,
  options: ExportOptions,
): Promise<ExportReport> {
  const [startBeat, endBeat] = range ?? [0, 0];
  return await invoke<ExportReport>("bounce_session", { session, path, startBeat, endBeat, options });
}

/** Write one file per track to `dir`, always the whole song. */
export async function exportStemsWithOptions(
  session: Session,
  dir: string,
  options: ExportOptions,
): Promise<ExportReport[]> {
  return await invoke<ExportReport[]>("export_stems_report", { session, dir, options });
}

/** Measure the mix as an export would write it, over `range` or the whole
 *  song. */
export async function measureLoudness(
  session: Session,
  range: [number, number] | null,
): Promise<LoudnessReport> {
  return await invoke<LoudnessReport>("measure_session_loudness", range
    ? { session, startBeat: range[0], endBeat: range[1] }
    : { session });
}

/** Render the song as the app plays it and measure it: loudness, peaks,
 *  tone, stereo, stems and the checks. It takes several seconds. Without a
 *  profile the engine uses streaming. */
export async function analyzeSession(
  session: Session,
  profile: string | null,
  referencePath: string | null,
): Promise<Report> {
  const args: Record<string, unknown> = { session };
  if (profile) args.profile = profile;
  if (referencePath) args.referencePath = referencePath;
  return await invoke<Report>("analyze_session", args);
}

/** The delivery profiles a mix check can use. */
export async function loadAnalysisProfiles(): Promise<Profile[]> {
  return await invoke<Profile[]>("analysis_profiles");
}

/** The file types the load dialogs for samples and audio clips offer. */
export const AUDIO_FILE_FILTERS = [{ name: "Audio", extensions: ["wav", "mp3"] }];
/** A wavetable is read as single-cycle frames, which an MP3 encoder's padding
 *  would shift, so its dialog offers WAV only. */
export const WAVETABLE_FILE_FILTERS = [{ name: "WAV Audio", extensions: ["wav"] }];

async function pickOneFile(filters: { name: string; extensions: string[] }[]): Promise<string | null> {
  const result = await openDialog({ multiple: false, directory: false, filters });
  if (!result || typeof result !== "string") return null;
  return result;
}

/** Open the file dialog for picking a WAV or MP3 file to use as a sample or
 *  an audio clip. Returns the absolute path, or `null` if the dialog was
 *  cancelled. */
export function pickSampleFile(): Promise<string | null> {
  return pickOneFile(AUDIO_FILE_FILTERS);
}

/** Open the file dialog for picking a reference track for a mix check.
 *  Returns the absolute path, or `null` if the dialog was cancelled. */
export function pickReferenceFile(): Promise<string | null> {
  return pickOneFile(AUDIO_FILE_FILTERS);
}

/** Open the file dialog for picking a WAV file to use as a wavetable. Returns
 *  the absolute path, or `null` if the dialog was cancelled. */
export function pickWavetableFile(): Promise<string | null> {
  return pickOneFile(WAVETABLE_FILE_FILTERS);
}

/** Read the audio file (WAV or MP3) at `path` and return its duration in
 *  seconds. Returns `null` on any error (bad path, unsupported format) — callers
 *  should treat that as "duration unknown" rather than re-throwing. */
export async function readAudioDuration(path: string): Promise<number | null> {
  try {
    return await invoke<number>("read_audio_duration", { path });
  } catch (_) {
    return null;
  }
}

/** Read the peak envelope of the audio file (WAV or MP3) at `path`, downsampled to `buckets` points.
 *  Each value is the per-bucket absolute-max amplitude, clamped to [0, 1].
 *  Returns separate L/R lanes for a stereo source (`right` is set) and a single
 *  lane for mono (`right` is `null`). Returns `null` on any error (callers fall
 *  back to no waveform). */
export async function readAudioPeaks(
  path: string,
  buckets: number,
): Promise<AudioPeaks | null> {
  try {
    return await invoke<AudioPeaks>("read_audio_peaks", { path, buckets });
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

/** Cumulative durable prefix of a microphone take. Each path is a complete WAV
 * segment, so the alternating recovery slots can safely retain the previous
 * prefix while the newest one is published. */
export interface RecordCheckpoint {
  segment_paths: string[];
  sample_rate: number;
  channels: number;
  duration_secs: number;
  start_beat: number;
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

/** Drain the newest bounded portion of the active capture to recovery storage.
 * Returns `null` while the count-in has not produced any keepable frames yet. */
export async function checkpointRecording(): Promise<RecordCheckpoint | null> {
  return await invoke<RecordCheckpoint | null>("checkpoint_recording");
}

/** Deliberately abort an active capture and remove its recovery segments. */
export async function cancelRecording(): Promise<string[]> {
  return await invoke<string[]>("cancel_recording");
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

/** Promote a recovered segment prefix into a normal durable take. */
export async function recoverRecordingCheckpoints(
  segmentPaths: string[],
  startBeat: number,
  dir: string | null,
): Promise<RecordResult> {
  return await invoke<RecordResult>("recover_recording_checkpoints", {
    segmentPaths,
    startBeat,
    dir,
  });
}

/** Delete recovery-only segments after both rotating Session slots reference
 * the promoted/final WAV. The backend constrains every path to its private
 * checkpoint directory. */
export async function deleteRecordingCheckpoints(
  segmentPaths: string[],
): Promise<void> {
  if (segmentPaths.length === 0) return;
  await invoke("delete_recording_checkpoints", { segmentPaths });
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

/** `name` is suggested as the file name. */
export async function exportMidi(
  session: Session,
  name: string,
): Promise<{ path: string } | null> {
  const path = await saveDialog({
    defaultPath: suggestedFileName(name, "mid"),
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
): Promise<{ project: ProjectDocument; path: string }> {
  const project = await invoke<ProjectDocument>("open_project", { path });
  return { project: normalizeProjectDocument(project), path };
}
