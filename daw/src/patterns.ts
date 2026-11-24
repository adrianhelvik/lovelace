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
    const arr: unknown = JSON.parse(raw);
    if (!Array.isArray(arr)) return [];
    // Light sanity check — drop anything that isn't a recognisable pattern.
    return arr.filter(
      (item: unknown): item is UserPattern => {
        if (!item || typeof item !== "object") return false;
        const p = item as Partial<UserPattern>;
        return typeof p.name === "string" && Array.isArray(p.notes) &&
          typeof p.length_bars === "number" && typeof p.saved_at === "number";
      },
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

/** Save a pattern under a new name. A name that another pattern already has
 *  is refused, so a save never replaces it. */
export function addUserPattern(
  name: string,
  notes: Note[],
  lengthBars: number,
): { patterns: UserPattern[] } | { error: string } {
  const trimmed = name.trim();
  if (trimmed === "") return { error: "Enter a name." };
  if (notes.length === 0) return { error: "This clip has no notes to save." };
  const all = readAll();
  const taken = patternNameTaken(all, trimmed);
  if (taken) return { error: taken };
  // Normalise so the earliest note starts at beat 0 — applying the pattern
  // then anchors the group at the start of the target clip.
  const minStart = Math.min(...notes.map((n) => n.start_beats));
  const normalised = notes.map((n) => ({ ...n, start_beats: n.start_beats - minStart }));
  all.push({
    name: trimmed,
    notes: normalised,
    length_bars: Math.max(1, Math.ceil(lengthBars)),
    saved_at: Date.now(),
  });
  writeAll(all);
  return { patterns: loadUserPatterns() };
}

/** Remove a pattern by name. Silent on missing names. */
export function removeUserPattern(name: string): UserPattern[] {
  const all = readAll().filter((p) => p.name !== name);
  writeAll(all);
  return loadUserPatterns();
}

/** The message to show when `name` already belongs to a pattern other than
 *  `except`, or null when the name is free. */
export function patternNameTaken(patterns: readonly UserPattern[], name: string, except?: string): string | null {
  const trimmed = name.trim();
  return trimmed !== except && patterns.some((p) => p.name === trimmed)
    ? `A saved phrase called "${trimmed}" already exists. Choose another name.`
    : null;
}

/** Rename a pattern in place, keeping its notes and save time. A name that
 *  another pattern already has is refused, so a rename never replaces it. */
export function renameUserPattern(
  oldName: string,
  newName: string,
): { patterns: UserPattern[] } | { error: string } {
  const trimmed = newName.trim();
  const all = readAll();
  const error = trimmed === "" ? "Enter a name." : patternNameTaken(all, trimmed, oldName);
  if (error) return { error };
  writeAll(all.map((p) => (p.name === oldName ? { ...p, name: trimmed } : p)));
  return { patterns: loadUserPatterns() };
}
