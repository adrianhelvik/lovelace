// The Files tab of the browser asks the backend for folders the person added
// and the audio files in them (daw/src-tauri/src/file_browser.rs). The page
// refers to a file by the id of its added folder and its path inside it. The
// backend refuses any path that leaves the folder.

import { invoke as tauriInvoke } from "@tauri-apps/api/core";

export interface FileFolder {
  id: number;
  /** The folder's own name, like "Kicks". */
  name: string;
  /** The whole path, to show where the folder is. */
  path: string;
  /** False when the folder is gone or cannot be read. */
  found: boolean;
}

export interface AudioFile {
  name: string;
  /** The path inside the added folder, with `/` between the parts. */
  relative: string;
  /** The whole path on disk. Song text refers to the file by it. */
  path: string;
}

export interface FolderListing {
  folders: { name: string; relative: string }[];
  files: AudioFile[];
}

export interface FileSearchResult {
  files: (AudioFile & { folder: number })[];
  /** True when more files match than the search returns. */
  more: boolean;
}

export interface AudioFileInfo {
  seconds: number;
  channels: number;
  /** The loudest sample of each part of the file, from 0 to 1. */
  peaks: number[];
}

export interface FileBrowserApi {
  folders: () => Promise<FileFolder[]>;
  /** Open the system's folder dialog. Null when the person cancels. */
  addFolder: () => Promise<FileFolder | null>;
  /** The folders that are left. */
  removeFolder: (id: number) => Promise<FileFolder[]>;
  list: (folder: number, relative: string) => Promise<FolderListing>;
  search: (query: string) => Promise<FileSearchResult>;
  info: (folder: number, relative: string, buckets: number) => Promise<AudioFileInfo>;
}

/** The drag type of an audio file dragged out of the Files tab. Its data is
 *  the file's whole path. */
export const AUDIO_FILE_MIME = "application/x-lovelace-audio-file";

/** The audio file a drag carries, or null for any other drag. */
export function draggedAudioFile(data: DataTransfer | null): string | null {
  if (!data || !Array.from(data.types).includes(AUDIO_FILE_MIME)) return null;
  return data.getData(AUDIO_FILE_MIME) || null;
}

/** Whether a drag carries an audio file. During a drag over a target, the
 *  page can see the types but not the data. */
export function dragHasAudioFile(data: DataTransfer | null): boolean {
  return !!data && Array.from(data.types).includes(AUDIO_FILE_MIME);
}

type Invoke = <T>(command: string, args?: Record<string, unknown>) => Promise<T>;

export function tauriFileBrowser(invoke: Invoke = tauriInvoke): FileBrowserApi {
  return {
    folders: () => invoke<FileFolder[]>("file_folders"),
    addFolder: () => invoke<FileFolder | null>("file_folder_add"),
    removeFolder: (id) => invoke<FileFolder[]>("file_folder_remove", { id }),
    list: (folder, relative) => invoke<FolderListing>("file_folder_list", { id: folder, relative }),
    search: (query) => invoke<FileSearchResult>("file_search", { query }),
    info: (folder, relative, buckets) => invoke<AudioFileInfo>("file_info", { id: folder, relative, buckets }),
  };
}

/** A small made-up folder for the page in a plain browser, where there is no
 *  backend, so the tab can be seen. Its files cannot be played. */
export function demoFileBrowser(): FileBrowserApi {
  const tree: Record<string, string[]> = {
    "": ["Hats/", "Kicks/", "Loops/", "Clap Tight.wav", "Snare 808.aif"],
    "Kicks": ["Kick 1.wav", "Kick 2.wav", "Kick 10 Deep.wav", "Kick Short.flac"],
    "Hats": ["Hat Closed.wav", "Hat Open.wav"],
    "Loops": ["Break 174.wav", "Groove 120.mp3"],
  };
  let folders: FileFolder[] = [{ id: 1, name: "Drum samples", path: "/Users/you/Music/Drum samples", found: true }];
  const root = "/Users/you/Music/Drum samples";
  const file = (relative: string): AudioFile => ({ name: relative.slice(relative.lastIndexOf("/") + 1), relative, path: `${root}/${relative}` });
  const all = Object.entries(tree).flatMap(([dir, names]) =>
    names.filter((name) => !name.endsWith("/")).map((name) => file(dir ? `${dir}/${name}` : name)));
  return {
    folders: () => Promise.resolve(folders),
    addFolder: () => Promise.resolve(null),
    removeFolder: (id) => Promise.resolve(folders = folders.filter((folder) => folder.id !== id)),
    list: (_folder, relative) => {
      const names = tree[relative] ?? [];
      const join = (name: string) => (relative ? `${relative}/${name}` : name);
      return Promise.resolve({
        folders: names.filter((name) => name.endsWith("/")).map((name) => ({ name: name.slice(0, -1), relative: join(name.slice(0, -1)) })),
        files: names.filter((name) => !name.endsWith("/")).map((name) => file(join(name))),
      });
    },
    search: (query) => {
      const words = query.toLowerCase().split(/\s+/).filter(Boolean);
      return Promise.resolve({ files: all.filter((f) => words.every((word) => f.name.toLowerCase().includes(word))).map((f) => ({ ...f, folder: 1 })), more: false });
    },
    info: (_folder, relative, buckets) => {
      const seed = [...relative].reduce((sum, c) => sum + c.charCodeAt(0), 0);
      const seconds = relative.startsWith("Loops/") ? 4 + (seed % 5) : 0.2 + (seed % 9) / 10;
      const decay = relative.startsWith("Loops/") ? 0 : 6;
      return Promise.resolve({
        seconds, channels: 1,
        peaks: Array.from({ length: buckets }, (_, i) => {
          const t = i / buckets;
          const body = 0.55 + 0.4 * Math.abs(Math.sin((i + seed) * 1.7));
          return Math.min(1, body * Math.exp(-decay * t));
        }),
      });
    },
  };
}

/** The length of a file as a musician reads it: "0.42 s", "12.5 s", "1:05". */
export function formatFileLength(seconds: number): string {
  if (!Number.isFinite(seconds) || seconds < 0) return "";
  if (seconds < 10) return `${seconds.toFixed(2)} s`;
  if (seconds < 60) return `${seconds.toFixed(1)} s`;
  const whole = Math.round(seconds);
  return `${Math.floor(whole / 60)}:${String(whole % 60).padStart(2, "0")}`;
}
