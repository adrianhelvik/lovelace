import type { Note } from "../types";

export type NoteMotionKind = "vibrato" | "tremolo" | "bend";
export interface NoteMotionBrushPreview {
  source: Note;
  kind: NoteMotionKind;
  targets: Set<number>;
  x: number;
  y: number;
}

interface NoteMotionBrushOptions {
  getNotes: () => Note[];
  getSelection: () => ReadonlySet<number>;
  getNoteElements: () => Iterable<HTMLElement>;
  onPreview: (preview: NoteMotionBrushPreview | null) => void;
  onBeginEdit?: () => void;
  onCommit: (update: (notes: Note[]) => Note[]) => void;
}

export function createNoteMotionBrush(options: NoteMotionBrushOptions) {
  let cancelCurrent: (() => void) | undefined;

  const cancel = () => cancelCurrent?.();

  const start = (event: PointerEvent, sourceIndex: number, kind: NoteMotionKind) => {
    event.preventDefault();
    event.stopPropagation();
    if (event.button !== 0) return;
    cancel();
    const original = options.getNotes();
    const source = original[sourceIndex];
    if (!source?.expression?.[kind]) return;
    const doc = (event.currentTarget as HTMLElement).ownerDocument;
    const owner = doc.defaultView!;
    const origin = { x: event.clientX, y: event.clientY };
    const targets = new Set<number>();
    options.onPreview({ source, kind, targets: new Set(), ...origin });

    const move = (next: PointerEvent) => {
      if (next.pointerId !== event.pointerId) return;
      targets.clear();
      // Only the current drop target previews the expression. Traversed notes
      // never accumulate, and releasing over empty space cancels the copy.
      const elements = Array.from(options.getNoteElements());
      const hit = typeof doc.elementFromPoint === "function"
        ? doc.elementFromPoint(next.clientX, next.clientY)?.closest<HTMLElement>("[data-note-index]")
        : elements.reverse().find((element) => {
            const rect = element.getBoundingClientRect();
            return next.clientX >= rect.left && next.clientX < rect.right && next.clientY >= rect.top && next.clientY < rect.bottom;
          });
      // Use the visible hit, not a note hidden behind another editor or outside
      // its scroll viewport. The geometry fallback supports non-layout hosts.
      const index = hit && elements.includes(hit) ? Number(hit.dataset.noteIndex) : sourceIndex;
      if (index !== sourceIndex) {
        const selected = options.getSelection();
        const group = selected.has(index) ? selected : new Set([index]);
        for (const target of group) if (target !== sourceIndex) targets.add(target);
      }
      options.onPreview({ source, kind, targets: new Set(targets), x: next.clientX, y: next.clientY });
    };
    const cleanup = () => {
      owner.removeEventListener("pointermove", move);
      owner.removeEventListener("pointerup", end);
      owner.removeEventListener("pointercancel", cancelGesture);
      owner.removeEventListener("blur", cancelGesture);
      owner.removeEventListener("keydown", key, true);
      options.onPreview(null);
      cancelCurrent = undefined;
    };
    const cancelGesture = () => cleanup();
    const key = (next: KeyboardEvent) => {
      if (next.key !== "Escape") return;
      next.preventDefault();
      next.stopImmediatePropagation();
      cleanup();
    };
    const end = (next: PointerEvent) => {
      if (next.pointerId !== event.pointerId) return;
      move(next);
      cleanup();
      if (!targets.size || options.getNotes() !== original) return;
      options.onBeginEdit?.();
      options.onCommit((notes) => notes.map((note, index) => targets.has(index)
        ? { ...note, expression: { ...note.expression, [kind]: structuredClone(source.expression![kind]) } }
        : note));
    };
    cancelCurrent = cleanup;
    owner.addEventListener("pointermove", move);
    owner.addEventListener("pointerup", end);
    owner.addEventListener("pointercancel", cancelGesture);
    owner.addEventListener("blur", cancelGesture);
    owner.addEventListener("keydown", key, true);
  };

  return { start, cancel };
}
