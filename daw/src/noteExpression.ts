import type {
  Note,
  NoteExpression,
  NoteExpressionCurve,
  NoteExpressionRange,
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
  return finish(note, { ...(note.expression ?? {}), bend: reconcileEndpoints(bend, note.expression?.bend) });
}

export function withPeriodicExpression(
  note: Note,
  kind: "vibrato" | "tremolo",
  expression: PeriodicNoteExpression | undefined,
): Note {
  const next = expression && { ...expression, depth: reconcileEndpoints(expression.depth, note.expression?.[kind]?.depth)! };
  return finish(note, { ...(note.expression ?? {}), [kind]: next });
}

/** Keep legacy endpoint knobs from leaving an authoritative point array stale. */
function reconcileEndpoints(range: NoteExpressionRange | undefined, previous: NoteExpressionRange | undefined) {
  if (range && previous && range.points === previous.points &&
      (range.from !== previous.from || range.to !== previous.to)) {
    return withExpressionEndpoints(range, range.from, range.to);
  }
  return range;
}

export function withExpressionPoints(
  range: NoteExpressionRange,
  points: ReadonlyArray<{ position: number; value: number }>,
): NoteExpressionRange {
  const unique = new Map<number, number>();
  for (const point of points) {
    if (Number.isFinite(point.position) && Number.isFinite(point.value)) {
      unique.set(Math.max(0, Math.min(1, point.position)), point.value);
    }
  }
  const sorted = [...unique].sort(([a], [b]) => a - b).map(([position, value]) => ({ position, value }));
  const first = sorted[0];
  const last = sorted[sorted.length - 1];
  if (sorted.length < 2 || !first || !last) return { ...range, points: undefined };
  const normalized = [
    ...(first.position > 0 ? [{ position: 0, value: first.value }] : []),
    ...sorted,
    ...(last.position < 1 ? [{ position: 1, value: last.value }] : []),
  ];
  return { ...range, from: first.value, to: last.value, points: normalized };
}

export function withExpressionEndpoints(range: NoteExpressionRange, from: number, to: number): NoteExpressionRange {
  if (!range.points || range.points.length < 2) return { ...range, from, to };
  const normalized = withExpressionPoints(range, range.points);
  if (!normalized.points) return { ...range, from, to, points: undefined };
  return withExpressionPoints({ ...range, from, to }, normalized.points.map((point, index, points) =>
    index === 0 ? { ...point, value: from } : index === points.length - 1 ? { ...point, value: to } : point));
}

export function expressionValueAt(range: NoteExpressionRange, t: number): number {
  const x = Math.max(0, Math.min(1, t));
  const points = range.points ?? [];
  const first = points[0];
  const last = points[points.length - 1];
  if (points.length < 2 || !first || !last) return range.from + (range.to - range.from) * curveAt(range.curve, x);
  if (x <= first.position) return first.value;
  let a = first;
  for (const b of points.slice(1)) {
    if (x <= b.position) {
      const progress = b.position > a.position ? (x - a.position) / (b.position - a.position) : 1;
      return a.value + (b.value - a.value) * curveAt(range.curve, progress);
    }
    a = b;
  }
  return last.value;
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
