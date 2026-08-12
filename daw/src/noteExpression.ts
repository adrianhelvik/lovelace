import type {
  Note,
  NoteExpression,
  NoteExpressionCurve,
  NoteExpressionRange,
  NoteExpressionRate,
  PeriodicNoteExpression,
} from "./types";

export type {
  NoteExpressionCurve,
  NoteExpressionRange,
  NoteExpressionRate,
  PeriodicNoteExpression,
} from "./types";

export type NoteExpressions = NoteExpression;

export function readNoteExpressions(note: Note): NoteExpressions {
  return note.expression ?? {};
}

function finish(note: Note, expression: NoteExpression): Note {
  const empty = !expression.bend && !expression.vibrato && !expression.tremolo;
  return { ...note, expression: empty ? undefined : expression };
}

export function withBend(note: Note, bend: NoteExpressionRange | undefined): Note {
  return finish(note, { ...(note.expression ?? {}), bend });
}

export function withPeriodicExpression(
  note: Note,
  kind: "vibrato" | "tremolo",
  expression: PeriodicNoteExpression | undefined,
): Note {
  return finish(note, { ...(note.expression ?? {}), [kind]: expression });
}

export const DEFAULT_BEND: NoteExpressionRange = { from: 0, to: 7, curve: "ease_in" };
export const DEFAULT_VIBRATO: PeriodicNoteExpression = {
  rate: { kind: "beats", value: 0.5 },
  depth: { from: 0, to: 30, curve: "ease_in" },
};
export const DEFAULT_TREMOLO: PeriodicNoteExpression = {
  rate: { kind: "beats", value: 0.5 },
  depth: { from: 0, to: 0.65, curve: "linear" },
};

export function curveAt(curve: NoteExpressionCurve, t: number): number {
  const x = Math.max(0, Math.min(1, t));
  switch (curve) {
    case "ease_in": return x * x;
    case "ease_out": return 1 - (1 - x) * (1 - x);
    case "ease_in_out": return x * x * (3 - 2 * x);
    default: return x;
  }
}
