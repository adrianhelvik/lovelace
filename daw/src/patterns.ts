import type { Note } from "./types";

/** A reusable MIDI pattern — a snapshot of a clip's notes, normalised so the
 *  earliest note starts at beat 0. Persists across sessions via localStorage.
 *  Distinct from `presets` (which stores instrument expressions). */
export interface UserPattern {
  /** Human-friendly name shown in menus. Unique per user store. */
  name: string;
  /** Snapshot of the notes — already normalised so the earliest note is at 0. */
  notes: Note[];
  /** Suggested length in bars when applying this pattern to a clip (so the
   *  caller can resize the host clip to fit). Rounded up to a whole bar. */
  length_bars: number;
  /** Wall-clock when it was saved (ms since epoch). Used to sort newest-first
   *  in pickers — UI cosmetics only. */
  saved_at: number;
}

const KEY = "lovelace-daw:userPatterns:v1";

function readAll(): UserPattern[] {
  try {
    const raw = window.localStorage?.getItem(KEY);
    if (!raw) return [];
    const arr = JSON.parse(raw);
    if (!Array.isArray(arr)) return [];
    // Light sanity check — drop anything that isn't a recognisable pattern.
    return arr.filter(
      (p) =>
        p && typeof p.name === "string" && Array.isArray(p.notes) &&
        typeof p.length_bars === "number" && typeof p.saved_at === "number",
    );
  } catch {
    return [];
  }
}

function writeAll(patterns: UserPattern[]): void {
  try {
    window.localStorage?.setItem(KEY, JSON.stringify(patterns));
  } catch {
    // quota / unavailable storage — silent.
  }
}

/** Newest-first list of user-saved patterns. */
export function loadUserPatterns(): UserPattern[] {
  return readAll().sort((a, b) => b.saved_at - a.saved_at);
}

/** Save / replace a pattern. Names are unique — saving twice with the same
 *  name overwrites the older one. Returns the new full list (newest-first). */
export function addUserPattern(name: string, notes: Note[], lengthBars: number): UserPattern[] {
  const trimmed = name.trim();
  if (trimmed === "" || notes.length === 0) return loadUserPatterns();
  // Normalise so the earliest note starts at beat 0 — applying the pattern
  // then anchors the group at the start of the target clip.
  const minStart = Math.min(...notes.map((n) => n.start_beats));
  const normalised = notes.map((n) => ({ ...n, start_beats: n.start_beats - minStart }));
  const entry: UserPattern = {
    name: trimmed,
    notes: normalised,
    length_bars: Math.max(1, Math.ceil(lengthBars)),
    saved_at: Date.now(),
  };
  const all = readAll().filter((p) => p.name !== trimmed);
  all.push(entry);
  writeAll(all);
  return loadUserPatterns();
}

/** Remove a pattern by name. Silent on missing names. */
export function removeUserPattern(name: string): UserPattern[] {
  const all = readAll().filter((p) => p.name !== name);
  writeAll(all);
  return loadUserPatterns();
}
