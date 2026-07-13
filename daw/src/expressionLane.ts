// Expression-lane value mapping for the piano roll's bottom strip (sprint 591).
//
// The strip used to draw velocity only; it now draws any per-note expression:
// velocity, pan, or an arbitrary custom note attribute (Tier 1.2). All three
// share one interaction (bar-drag + shift-drag ramp), so the differences are
// isolated here as pure functions:
//
//   laneDisplay(note, lane) → 0..1   (how tall the bar is; 0 = strip floor)
//   laneWrite(note, lane, v) → Note  (a new note with the drawn value applied)
//
// Keeping this pure (no Solid, no DOM) makes the lane maths unit-testable and
// keeps PianoRoll focused on interaction.

import type { Note } from "./types";

/** A lane is one of the two runtime-honoured expressions, or a custom numeric
 *  attribute addressed by name. `velocity` is the note's own typed field; every
 *  other lane reads/writes `note.attributes[name]`. */
export type ExpressionLane =
  | { kind: "velocity" }
  | { kind: "pan" }
  | { kind: "attr"; name: string };

export const VELOCITY_LANE: ExpressionLane = { kind: "velocity" };
export const PAN_LANE: ExpressionLane = { kind: "pan" };

/** Human label for the lane selector. */
export function laneLabel(lane: ExpressionLane): string {
  switch (lane.kind) {
    case "velocity":
      return "velocity";
    case "pan":
      return "pan";
    case "attr":
      return lane.name;
  }
}

/** Stable key for comparing lanes (selector value, dedup). */
export function laneKey(lane: ExpressionLane): string {
  return lane.kind === "attr" ? `attr:${lane.name}` : lane.kind;
}

/** Parse a selector value produced by {@link laneKey} back into a lane. */
export function laneFromKey(key: string): ExpressionLane {
  if (key === "velocity") return VELOCITY_LANE;
  if (key === "pan") return PAN_LANE;
  if (key.startsWith("attr:")) return { kind: "attr", name: key.slice(5) };
  return VELOCITY_LANE;
}

/** The custom attribute lanes present on a clip's notes — every numeric
 *  attribute except `pan` (which has its own dedicated lane). Sorted for a
 *  stable selector order. */
export function customAttrLanes(notes: readonly Note[]): ExpressionLane[] {
  const names = new Set<string>();
  for (const n of notes) {
    for (const k of Object.keys(n.attributes ?? {})) {
      if (k !== "pan" && k !== "velocity") names.add(k);
    }
  }
  return [...names].sort().map((name) => ({ kind: "attr" as const, name }));
}

const clamp01 = (v: number) => Math.max(0, Math.min(1, v));

/** Read a note's value for `lane` mapped into the strip's 0..1 display space
 *  (0 = strip floor, 1 = strip ceiling).
 *
 *  - velocity: already 0..1.
 *  - pan: stored −1..+1; displayed as (pan+1)/2 so centre (0) sits mid-strip,
 *    hard-left (−1) at the floor, hard-right (+1) at the ceiling.
 *  - attr: a plain 0..1 magnitude (custom attributes are drawn like velocity);
 *    values outside 0..1 are clamped for display only. */
export function laneDisplay(note: Note, lane: ExpressionLane): number {
  switch (lane.kind) {
    case "velocity":
      return clamp01(note.velocity);
    case "pan":
      return clamp01(((note.attributes?.pan ?? 0) + 1) / 2);
    case "attr":
      return clamp01(note.attributes?.[lane.name] ?? 0);
  }
}

/** Set / clear one attribute on a note, dropping an emptied map so a plain note
 *  round-trips byte-identically. */
function withAttr(note: Note, key: string, value: number | undefined): Note {
  const attrs: Record<string, number> = { ...(note.attributes ?? {}) };
  if (value === undefined) delete attrs[key];
  else attrs[key] = value;
  return { ...note, attributes: Object.keys(attrs).length ? attrs : undefined };
}

/** Apply a drawn 0..1 strip value `v01` to a note for `lane`, returning a new
 *  note (inverse of {@link laneDisplay}).
 *
 *  Pan maps 0..1 back to −1..+1; a value within a hair of centre clears the
 *  attribute so a centred note stays attribute-free (matching the old number
 *  input). Custom attributes store the raw 0..1 magnitude. */
export function laneWrite(note: Note, lane: ExpressionLane, v01: number): Note {
  const v = clamp01(v01);
  switch (lane.kind) {
    case "velocity":
      return { ...note, velocity: v };
    case "pan": {
      const pan = v * 2 - 1;
      return withAttr(note, "pan", Math.abs(pan) < 1e-9 ? undefined : pan);
    }
    case "attr":
      return withAttr(note, lane.name, v);
  }
}
