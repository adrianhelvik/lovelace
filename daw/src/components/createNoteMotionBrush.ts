import type { Note } from "../types";

export type NoteMotionKind = "vibrato" | "tremolo" | "bend";
export interface NoteMotionBrushPreview {
  source: Note;
  kind: NoteMotionKind;
  targets: Set<number>;
  x: number;
  y: number;
}

export function segmentIntersectsRect(
  from: { x: number; y: number },
  to: { x: number; y: number },
  rect: Pick<DOMRect, "left" | "right" | "top" | "bottom">,
): boolean {
  let lo = 0;
  let hi = 1;
  for (const [start, delta, min, max] of [
    [from.x, to.x - from.x, rect.left, rect.right],
    [from.y, to.y - from.y, rect.top, rect.bottom],
  ]) {
    if (delta === 0) {
      if (start < min || start > max) return false;
    } else {
      const a = (min - start) / delta;
      const b = (max - start) / delta;
      lo = Math.max(lo, Math.min(a, b));
      hi = Math.min(hi, Math.max(a, b));
    }
  }
  return lo <= hi;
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
    let previous = { x: event.clientX, y: event.clientY };
    const targets = new Set<number>();
    options.onPreview({ source, kind, targets: new Set(), ...previous });

    const move = (next: PointerEvent) => {
      if (next.pointerId !== event.pointerId) return;
      for (const element of options.getNoteElements()) {
        const index = Number(element.dataset.noteIndex);
        if (index === sourceIndex || !segmentIntersectsRect(previous, next, element.getBoundingClientRect())) continue;
        const selected = options.getSelection();
        const group = selected.has(index) ? selected : new Set([index]);
        for (const target of group) if (target !== sourceIndex) targets.add(target);
      }
      previous = { x: next.clientX, y: next.clientY };
      options.onPreview({ source, kind, targets: new Set(targets), ...previous });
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
