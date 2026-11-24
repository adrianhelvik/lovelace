import { invoke as tauriInvoke, isTauri } from "@tauri-apps/api/core";

import type { ProjectDocument, Session } from "./types";
import { migrateSessionToProject, projectSongSession } from "./projectDocument";

const RECOVERY_VERSION = 2;
const BROWSER_RECOVERY_KEY = "lovelace-daw:recovery:v2";
const LEGACY_BROWSER_RECOVERY_KEY = "lovelace-daw:recovery:v1";

type Invoke = <T>(command: string, args?: Record<string, unknown>) => Promise<T>;

export interface RecoverableSourceDraft {
  text: string;
  baseline: string;
}

export interface RecoverableRecordingDraft {
  segment_paths: string[];
  target_track_id: number;
  target_song_id?: number;
  sample_rate: number;
  channels: number;
  duration_secs: number;
  start_beat: number;
  latency_hint_ms: number;
}

export interface RecoveryDraft {
  version: 2;
  /** Native storage stamps a monotonic sequence; browser fallback relies on
   * insertion order and does not need to provide one. */
  sequence?: number;
  project: ProjectDocument;
  active_song_id: number;
  project_path: string | null;
  source_draft: RecoverableSourceDraft | null;
  /** Valid WAV segments for an in-flight microphone take. They remain recovery
   * owned until Stop or startup recovery publishes a normal audio clip. */
  recording_draft: RecoverableRecordingDraft | null;
  updated_at_ms: number;
}

export interface RecoveryStore {
  get(): Promise<RecoveryDraft | null>;
  put(draft: RecoveryDraft): Promise<void>;
  clear(): Promise<void>;
}

function browserStorage(): Storage | null {
  try {
    return typeof window === "undefined" ? null : window.localStorage;
  } catch {
    return null;
  }
}

function validRecordingDraft(recordingDraft: unknown): recordingDraft is RecoverableRecordingDraft | null {
  return recordingDraft == null ||
    (typeof recordingDraft === "object" &&
      Array.isArray((recordingDraft as RecoverableRecordingDraft).segment_paths) &&
      (recordingDraft as RecoverableRecordingDraft).segment_paths.length > 0 &&
      (recordingDraft as RecoverableRecordingDraft).segment_paths.every((path) => typeof path === "string") &&
      Number.isInteger((recordingDraft as RecoverableRecordingDraft).target_track_id) &&
      ((recordingDraft as RecoverableRecordingDraft).target_song_id == null || Number.isInteger((recordingDraft as RecoverableRecordingDraft).target_song_id)) &&
      typeof (recordingDraft as RecoverableRecordingDraft).sample_rate === "number" && (recordingDraft as RecoverableRecordingDraft).sample_rate > 0 &&
      typeof (recordingDraft as RecoverableRecordingDraft).channels === "number" && (recordingDraft as RecoverableRecordingDraft).channels > 0 &&
      typeof (recordingDraft as RecoverableRecordingDraft).duration_secs === "number" && (recordingDraft as RecoverableRecordingDraft).duration_secs > 0 &&
      typeof (recordingDraft as RecoverableRecordingDraft).start_beat === "number" &&
      typeof (recordingDraft as RecoverableRecordingDraft).latency_hint_ms === "number");
}

function commonDraftFields(candidate: Record<string, unknown>): boolean {
  const sourceDraft = candidate.source_draft;
  return typeof candidate.updated_at_ms === "number"
    && (candidate.project_path == null || typeof candidate.project_path === "string")
    && (sourceDraft == null || (typeof sourceDraft === "object"
      && typeof (sourceDraft as RecoverableSourceDraft).text === "string"
      && typeof (sourceDraft as RecoverableSourceDraft).baseline === "string"))
    && validRecordingDraft(candidate.recording_draft);
}

function canonicalDraft(value: unknown): RecoveryDraft | null {
  if (value == null || typeof value !== "object") return null;
  const candidate = value as Record<string, unknown>;
  if (!commonDraftFields(candidate)) return null;
  if (candidate.version === 2) {
    const project = candidate.project as ProjectDocument | undefined;
    if (!project || project.schema_version !== 2 || !Array.isArray(project.songs)
      || !Array.isArray(project.patterns) || !Array.isArray(project.instruments)
      || !Array.isArray(project.imports) || !Array.isArray(project.graph_synths)
      || !Number.isInteger(candidate.active_song_id)
      || !project.songs.some((song) => song.id === candidate.active_song_id)
      || ((candidate.recording_draft as RecoverableRecordingDraft | null)?.target_song_id != null
        && !project.songs.some((song) => song.id === (candidate.recording_draft as RecoverableRecordingDraft).target_song_id))) return null;
    return { ...(candidate as unknown as RecoveryDraft), recording_draft: (candidate.recording_draft as RecoverableRecordingDraft | null) ?? null };
  }
  if (candidate.version === 1) {
    const session = candidate.session as Session | undefined;
    if (!session || !Array.isArray(session.tracks)) return null;
    const project = migrateSessionToProject(session);
    const [song] = project.songs;
    if (!song) return null;
    const recording = (candidate.recording_draft as RecoverableRecordingDraft | null) ?? null;
    return {
      version: 2, sequence: typeof candidate.sequence === "number" ? candidate.sequence : undefined,
      project, active_song_id: song.id,
      project_path: candidate.project_path as string | null,
      source_draft: (candidate.source_draft as RecoverableSourceDraft | null) ?? null,
      recording_draft: recording ? { ...recording, target_song_id: recording.target_song_id ?? song.id } : null,
      updated_at_ms: candidate.updated_at_ms as number,
    };
  }
  return null;
}

/** Native builds use the alternating, synced recovery files. The browser shell
 * keeps the same UX contract in localStorage so restart workflows remain
 * exercisable without pretending localStorage is the desktop durability path. */
export function createRecoveryStore(
  native = isTauri(),
  invokeImpl: Invoke = tauriInvoke,
  storage: Storage | null = browserStorage(),
): RecoveryStore {
  if (native) {
    return {
      get: () => invokeImpl<RecoveryDraft | null>("recovery_get"),
      put: (draft) => invokeImpl<void>("recovery_put", { draft }),
      clear: () => invokeImpl<void>("recovery_clear"),
    };
  }

  // Each method runs inside a promise executor, so a storage failure (a full
  // quota, blocked storage) rejects the returned promise like the native store does.
  return {
    get: () => new Promise<RecoveryDraft | null>((resolve) => {
      try {
        const raw = storage?.getItem(BROWSER_RECOVERY_KEY) ?? storage?.getItem(LEGACY_BROWSER_RECOVERY_KEY);
        if (!raw) return resolve(null);
        const parsed: unknown = JSON.parse(raw);
        resolve(canonicalDraft(parsed));
      } catch {
        resolve(null);
      }
    }),
    put: (draft) => new Promise<void>((resolve) => {
      storage?.setItem(BROWSER_RECOVERY_KEY, JSON.stringify(draft));
      storage?.removeItem(LEGACY_BROWSER_RECOVERY_KEY);
      resolve();
    }),
    clear: () => new Promise<void>((resolve) => {
      storage?.removeItem(BROWSER_RECOVERY_KEY);
      storage?.removeItem(LEGACY_BROWSER_RECOVERY_KEY);
      resolve();
    }),
  };
}

export interface RecoveryWriter {
  /** Replace the desired recovery state after a quiet editing window. `null`
   * means the project is safely saved and any prior draft should be removed. */
  schedule(draft: RecoveryDraft | null): void;
  /** Persist the latest desired state immediately, after any in-flight write. */
  flush(): Promise<void>;
  /** Cancel a pending snapshot and remove both recovery slots in write order. */
  clear(): Promise<void>;
  dispose(): void;
}

/** Debounced and serialized so an older slow snapshot can never finish after a
 * newer clear. This ordering is as important as the backend's atomic slots. */
export function createRecoveryWriter(
  store: RecoveryStore,
  delayMs = 750,
  reportError: (error: unknown) => void = (error) =>
    console.error("recovery snapshot failed", error),
): RecoveryWriter {
  let desired: RecoveryDraft | null | undefined;
  let timer: ReturnType<typeof setTimeout> | undefined;
  let tail: Promise<void> = Promise.resolve();

  function cancelTimer() {
    if (timer !== undefined) clearTimeout(timer);
    timer = undefined;
  }

  function enqueue(next: RecoveryDraft | null): Promise<void> {
    const write = () => (next == null ? store.clear() : store.put(next));
    const result = tail.then(write, write);
    tail = result.catch(() => {});
    return result;
  }

  function schedule(next: RecoveryDraft | null) {
    desired = next;
    cancelTimer();
    timer = setTimeout(() => {
      timer = undefined;
      void enqueue(next).catch(reportError);
    }, delayMs);
  }

  return {
    schedule,
    flush() {
      cancelTimer();
      return desired === undefined ? tail : enqueue(desired);
    },
    clear() {
      desired = null;
      cancelTimer();
      return enqueue(null);
    },
    dispose() {
      cancelTimer();
    },
  };
}

export function recoveryDraft(
  source: ProjectDocument | Session,
  projectPath: string | null,
  sourceDraft: RecoverableSourceDraft | null,
  now = Date.now(),
  recordingDraft: RecoverableRecordingDraft | null = null,
  activeSongId?: number,
): RecoveryDraft {
  const project = "schema_version" in source && source.schema_version === 2
    ? source
    : migrateSessionToProject(source as Session);
  const activeSong = project.songs.find(({ id }) => id === activeSongId) ?? project.songs[0];
  if (!activeSong) throw new Error("A project to recover needs at least one song.");
  return {
    version: RECOVERY_VERSION,
    project,
    active_song_id: activeSong.id,
    project_path: projectPath,
    source_draft: sourceDraft,
    recording_draft: recordingDraft,
    updated_at_ms: now,
  };
}

export function recoverySession(draft: RecoveryDraft): Session {
  const [first] = draft.project.songs;
  const session = projectSongSession(draft.project, draft.active_song_id)
    ?? (first && projectSongSession(draft.project, first.id));
  if (!session) throw new Error("A recovered project needs at least one song.");
  return session;
}
