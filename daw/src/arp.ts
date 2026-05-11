// Arpeggiator: a destructive piano-roll transform that turns chords into
// stepped note sequences. Pure note-data manipulation — no backend.

import type { Note } from "./types";

export type ArpDirection = "up" | "down" | "updown" | "downup" | "played" | "random";

export interface ArpOptions {
  /** Step length, in beats (1.0 = a quarter note). */
  rate: number;
  direction: ArpDirection;
  /** How many octaves the pattern spans (1 = just the chord's own octave). */
  octaves: number;
  /** Fraction of `rate` each note sounds for (0..1]. 1 = legato. */
  gate: number;
}

export const ARP_RATES: Array<{ label: string; beats: number }> = [
  { label: "1/4", beats: 1.0 },
  { label: "1/8", beats: 0.5 },
  { label: "1/8T", beats: 1 / 3 },
  { label: "1/16", beats: 0.25 },
  { label: "1/16T", beats: 1 / 6 },
  { label: "1/32", beats: 0.125 },
];

export const ARP_DIRECTIONS: Array<{ value: ArpDirection; label: string }> = [
  { value: "up", label: "Up" },
  { value: "down", label: "Down" },
  { value: "updown", label: "Up-down" },
  { value: "downup", label: "Down-up" },
  { value: "played", label: "As played" },
  { value: "random", label: "Random" },
];

// Only gate values whose resulting note lengths are clean musical fractions
// for every rate above (so the emitted `.lace` always parses).
export const ARP_GATES: Array<{ label: string; value: number }> = [
  { label: "50%", value: 0.5 },
  { label: "100%", value: 1.0 },
];

const EPS = 1e-9;

/** Split notes into "chords" — maximal groups whose time intervals overlap
 *  transitively (sorted by start). A lone note is its own group. */
function groupChords(notes: Note[]): Note[][] {
  const sorted = [...notes].sort((a, b) => a.start_beats - b.start_beats);
  const groups: Note[][] = [];
  let cur: Note[] = [];
  let curEnd = -Infinity;
  for (const n of sorted) {
    const end = n.start_beats + n.length_beats;
    if (cur.length === 0 || n.start_beats < curEnd - EPS) {
      cur.push(n);
      curEnd = Math.max(curEnd, end);
    } else {
      groups.push(cur);
      cur = [n];
      curEnd = end;
    }
  }
  if (cur.length > 0) groups.push(cur);
  return groups;
}

/** The pitch order for one full cycle of the arpeggio, given the chord's
 *  unique ascending pitches, an octave count, and a direction. (For "random"
 *  this is just the octave-expanded pool; callers pick at random.) */
function arpSequence(
  ascending: number[],
  playedOrder: number[],
  octaves: number,
  dir: ArpDirection,
): number[] {
  const oct = Math.max(1, Math.round(octaves));
  // Octave-expanded ascending pool.
  const pool: number[] = [];
  for (let o = 0; o < oct; o++) for (const p of ascending) pool.push(p + 12 * o);
  if (pool.length === 0) return [];
  switch (dir) {
    case "up":
      return pool;
    case "down":
      return [...pool].reverse();
    case "updown": {
      // up, then back down without repeating the turn-around endpoints
      const down = [...pool].slice(1, pool.length - 1).reverse();
      return pool.length <= 2 ? pool : [...pool, ...down];
    }
    case "downup": {
      const up = [...pool].reverse();
      const back = [...pool].slice(1, pool.length - 1);
      return pool.length <= 2 ? up : [...up, ...back];
    }
    case "played": {
      // input order, replicated per octave
      const out: number[] = [];
      for (let o = 0; o < oct; o++) for (const p of playedOrder) out.push(p + 12 * o);
      return out;
    }
    case "random":
      return pool; // caller indexes randomly
  }
}

/** Given the notes to arpeggiate, return the notes that should replace them.
 *  Notes are grouped into chords; each chord is stepped at `rate` over its own
 *  span. Returns `[]` if there's nothing to do. */
export function arpeggiate(notes: Note[], opts: ArpOptions): Note[] {
  const rate = Math.max(1 / 64, opts.rate);
  const gateLen = Math.max(1 / 256, opts.gate * rate);
  const out: Note[] = [];
  for (const group of groupChords(notes)) {
    const start = Math.min(...group.map((n) => n.start_beats));
    const end = Math.max(...group.map((n) => n.start_beats + n.length_beats));
    const ascending = Array.from(new Set(group.map((n) => n.pitch))).sort((a, b) => a - b);
    const playedOrder = Array.from(
      new Set(
        [...group]
          .sort((a, b) => a.start_beats - b.start_beats || a.pitch - b.pitch)
          .map((n) => n.pitch),
      ),
    );
    const avgVel =
      group.reduce((s, n) => s + n.velocity, 0) / Math.max(1, group.length);
    const seq = arpSequence(ascending, playedOrder, opts.octaves, opts.direction);
    if (seq.length === 0) continue;
    for (let step = 0; step < 100_000; step++) {
      const t = start + step * rate;
      if (t >= end - EPS) break;
      const pitch =
        opts.direction === "random"
          ? seq[Math.floor(Math.random() * seq.length)]!
          : seq[step % seq.length]!;
      const len = Math.min(gateLen, end - t);
      if (len <= EPS) break;
      out.push({
        pitch: Math.max(0, Math.min(127, pitch)),
        start_beats: t,
        length_beats: len,
        velocity: Math.max(0, Math.min(1, avgVel)),
      });
    }
  }
  return out;
}
