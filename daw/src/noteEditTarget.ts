export type NoteEditScope = "selected" | "all";

export interface NoteEditTarget {
  scope: NoteEditScope;
  indices: ReadonlySet<number>;
  count: number;
  label: string;
}

export function defaultNoteEditScope(selection: ReadonlySet<number>): NoteEditScope {
  return selection.size === 0 ? "all" : "selected";
}

export function resolveNoteEditTarget(
  scope: NoteEditScope,
  selection: ReadonlySet<number>,
  noteCount: number,
): NoteEditTarget {
  const indices = scope === "all"
    ? new Set(Array.from({ length: noteCount }, (_, index) => index))
    : new Set([...selection].filter((index) => index >= 0 && index < noteCount));
  const count = indices.size;
  return { scope, indices, count, label: `${scope === "all" ? "All" : "Selected"} ${count} note${count === 1 ? "" : "s"}` };
}
