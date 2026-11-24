// The audio files a project plays, and moving them. Song text refers to an
// audio file as `file("…")`, in a sound, a phrase's audio or a clip's audio.
// When a file was moved, the person points at its new place, and every
// `file("…")` of the old path then names the new one.

import type { ProjectDocument } from "./types";

/** A `file("…")` call with its string, which may hold `\"` and `\\`. */
const FILE_CALL = /file\(\s*"((?:[^"\\]|\\.)*)"\s*\)/g;

const unescape = (text: string) => text.replace(/\\(.)/g, "$1");
const escape = (path: string) => path.replace(/\\/g, "\\\\").replace(/"/g, '\\"');

/** Every string inside `value`, with a way to replace it. */
function mapStrings<T>(value: T, change: (text: string) => string): T {
  if (typeof value === "string") return change(value) as T;
  if (Array.isArray(value)) {
    let changed = false;
    const items: unknown[] = value;
    const next = items.map((item) => {
      const mapped = mapStrings(item, change);
      if (mapped !== item) changed = true;
      return mapped;
    });
    return (changed ? next : value) as T;
  }
  if (value && typeof value === "object") {
    let changed = false;
    const next: Record<string, unknown> = {};
    for (const [key, item] of Object.entries(value as Record<string, unknown>)) {
      const mapped = mapStrings(item, change);
      if (mapped !== item) changed = true;
      next[key] = mapped;
    }
    return (changed ? next : value) as T;
  }
  return value;
}

/** The paths of the audio files `project` plays, each once, in the order
 *  they appear. */
export function audioPathsOf(project: ProjectDocument): string[] {
  const paths = new Set<string>();
  mapStrings(project, (text) => {
    for (const [, path = ""] of text.matchAll(FILE_CALL)) paths.add(unescape(path));
    return text;
  });
  return [...paths];
}

/** `project` with every `file("from")` changed to `file("to")`. The same
 *  object when no text names `from`. */
export function replaceAudioPath(project: ProjectDocument, from: string, to: string): ProjectDocument {
  return mapStrings(project, (text) => {
    if (!text.includes("file(")) return text;
    const next = text.replace(FILE_CALL, (call, quoted: string) => (unescape(quoted) === from ? `file("${escape(to)}")` : call));
    return next === text ? text : next;
  });
}

const fileName = (path: string) => path.slice(Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\")) + 1);

/** Where the other `missing` files would be if they moved with the file now
 *  found at `found`: the same name in the same folder. */
export function filesFoundBeside(found: string, missing: readonly string[]): { from: string; to: string }[] {
  const slash = Math.max(found.lastIndexOf("/"), found.lastIndexOf("\\"));
  const folder = found.slice(0, slash + 1);
  return missing.filter((path) => path !== found).map((from) => ({ from, to: folder + fileName(from) }));
}
