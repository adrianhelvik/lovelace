// Arrangement-scope time edits — the "ripple" operations every linear DAW has:
// insert blank time, delete a span and close the gap, and duplicate a span.
// They work on whole bars (the loop region is bar-snapped, and that's our
// "time selection"); clips that straddle an edge are split there.
//
// Pure functions over `Session` — no history / transport coupling. The notes
// of a split clip are partitioned by *start* (a note straddling the cut goes
// with the left half and is truncated at emit time, same rule `handleSplitClip`
// uses). A clip's `loop` / `transpose` / `gain` / `name` / `color` / `muted`
// ride along on every piece.

import type { Clip, Session } from "./types";

const EPS = 1e-9;

function nextId(existing: number[]): number {
  return existing.length === 0 ? 1 : Math.max(...existing) + 1;
}

function allClipIds(session: Session): number[] {
  return session.tracks.flatMap((t) => t.clips.map((c) => c.id));
}

function sortClips(clips: Clip[]): Clip[] {
  return [...clips].sort((a, b) => a.start_bars - b.start_bars);
}

/** Split `clip` at `splitBars` *relative to the clip's own start* (caller must
 *  ensure `0 < splitBars < clip.length_bars`). The left half keeps the clip's
 *  id; the right half gets `rightId` and starts `splitBars` later. */
function splitClipRel(
  clip: Clip,
  splitBars: number,
  beatsPerBar: number,
  rightId: number,
): [Clip, Clip] {
  const splitBeats = splitBars * beatsPerBar;
  const left: Clip = {
    ...clip,
    length_bars: splitBars,
    notes: clip.notes
      .filter((n) => n.start_beats < splitBeats - 1e-6)
      .map((n) => ({ ...n })),
  };
  const right: Clip = {
    ...clip,
    id: rightId,
    start_bars: clip.start_bars + splitBars,
    length_bars: clip.length_bars - splitBars,
    notes: clip.notes
      .filter((n) => n.start_beats >= splitBeats - 1e-6)
      .map((n) => ({ ...n, start_beats: n.start_beats - splitBeats })),
  };
  return [left, right];
}

/** The slice of `clip` covering absolute bars `[fromBar, toBar)`, re-based to
 *  start at `fromBar` (so it can be re-placed elsewhere). Used by
 *  `duplicateTime`. Notes are taken by start position. */
function sliceClip(
  clip: Clip,
  fromBar: number,
  toBar: number,
  beatsPerBar: number,
): Clip {
  const relStartBeats = (fromBar - clip.start_bars) * beatsPerBar;
  const relEndBeats = (toBar - clip.start_bars) * beatsPerBar;
  return {
    ...clip,
    start_bars: fromBar,
    length_bars: toBar - fromBar,
    notes: clip.notes
      .filter((n) => n.start_beats >= relStartBeats - 1e-6 && n.start_beats < relEndBeats - 1e-6)
      .map((n) => ({ ...n, start_beats: n.start_beats - relStartBeats })),
  };
}

function withMarkers(session: Session, markers: Session["markers"]): Session {
  return { ...session, markers: markers && markers.length > 0 ? markers : undefined };
}

/** Menu labels for the ripple ops over bars `[from, to)` (`from`/`to` 0-based,
 *  shown 1-based; plural-aware). Shared by the lane and ruler context menus so
 *  the wording stays in one place. */
export function timeRangeLabels(
  from: number,
  to: number,
): { insert: string; duplicate: string; delete: string } {
  const span = to - from;
  const bars = `${span} bar${span === 1 ? "" : "s"}`;
  return {
    insert: `Insert ${bars} of space at bar ${from + 1}`,
    duplicate: `Duplicate bars ${from + 1}–${to}`,
    delete: `Delete bars ${from + 1}–${to} (close gap)`,
  };
}

/** Insert `widthBars` of blank time at bar `atBar`: clips that start at/after
 *  `atBar` shift right; a clip straddling `atBar` is split there and only its
 *  right piece moves; markers at/after `atBar` shift right. No-op when
 *  `widthBars <= 0`. */
export function insertSilence(session: Session, atBar: number, widthBars: number): Session {
  if (widthBars <= EPS) return session;
  const bpb = session.time_signature[0];
  let freshId = nextId(allClipIds(session));
  const tracks = session.tracks.map((t) => {
    const out: Clip[] = [];
    for (const c of t.clips) {
      const start = c.start_bars;
      const end = c.start_bars + c.length_bars;
      if (start >= atBar - EPS) {
        out.push({ ...c, start_bars: start + widthBars });
      } else if (end > atBar + EPS) {
        const [l, r] = splitClipRel(c, atBar - start, bpb, freshId++);
        out.push(l, { ...r, start_bars: r.start_bars + widthBars });
      } else {
        out.push(c);
      }
    }
    return { ...t, clips: sortClips(out) };
  });
  const markers = (session.markers ?? []).map((m) =>
    m.bar >= atBar - EPS ? { ...m, bar: m.bar + widthBars } : m,
  );
  return withMarkers({ ...session, tracks }, markers);
}

/** Delete bars `[fromBar, toBar)`: material at/after `toBar` shifts left by the
 *  width; clips overlapping the cut lose that span (and split in two when they
 *  straddle both edges); markers inside the cut clamp to `fromBar`, those
 *  at/after `toBar` shift left. Returns the new session and the set of clip ids
 *  that survived (so the caller can prune its selection). */
export function deleteTime(
  session: Session,
  fromBar: number,
  toBar: number,
): { session: Session; survivingClipIds: Set<number> } {
  const width = toBar - fromBar;
  if (width <= EPS) return { session, survivingClipIds: new Set(allClipIds(session)) };
  const bpb = session.time_signature[0];
  let freshId = nextId(allClipIds(session));
  const surviving = new Set<number>();
  const tracks = session.tracks.map((t) => {
    const out: Clip[] = [];
    for (const c of t.clips) {
      const s0 = c.start_bars;
      const e0 = c.start_bars + c.length_bars;
      if (e0 <= fromBar + EPS) {
        out.push(c); // entirely before the cut
      } else if (s0 >= toBar - EPS) {
        out.push({ ...c, start_bars: s0 - width }); // entirely after — shift left
      } else if (s0 < fromBar - EPS && e0 > toBar + EPS) {
        // straddles both edges → two pieces, the gap removed between them
        const [l, rest] = splitClipRel(c, fromBar - s0, bpb, freshId++);
        const [, r] = splitClipRel(rest, toBar - fromBar, bpb, freshId++);
        out.push(l, { ...r, start_bars: r.start_bars - width });
      } else if (s0 < fromBar - EPS) {
        // overlaps only the front of the cut → keep [s0, fromBar)
        const [l] = splitClipRel(c, fromBar - s0, bpb, freshId++);
        out.push(l);
      } else if (e0 > toBar + EPS) {
        // overlaps only the back → keep [toBar, e0), shifted left to fromBar
        const [, r] = splitClipRel(c, toBar - s0, bpb, freshId++);
        out.push({ ...r, start_bars: r.start_bars - width });
      }
      // else: entirely inside the cut → dropped
    }
    for (const c of out) surviving.add(c.id);
    return { ...t, clips: sortClips(out) };
  });
  const markers = (session.markers ?? []).map((m) => {
    if (m.bar >= toBar - EPS) return { ...m, bar: m.bar - width };
    if (m.bar > fromBar + EPS) return { ...m, bar: fromBar };
    return m;
  });
  return { session: withMarkers({ ...session, tracks }, markers), survivingClipIds: surviving };
}

/** Duplicate bars `[fromBar, toBar)` and insert the copy at `toBar`, pushing
 *  later material right by the width (so the copy slots in cleanly). Returns
 *  the new session and the ids of the freshly created clips. */
export function duplicateTime(
  session: Session,
  fromBar: number,
  toBar: number,
): { session: Session; newClipIds: number[] } {
  const width = toBar - fromBar;
  if (width <= EPS) return { session, newClipIds: [] };
  const bpb = session.time_signature[0];

  // 1. Build the duplicated slices from the *original* timeline (ids assigned
  //    after the gap opens so they can't collide with insertSilence's splits).
  const dupPerTrack: Clip[][] = session.tracks.map((t) => {
    const adds: Clip[] = [];
    for (const c of t.clips) {
      const s0 = c.start_bars;
      const e0 = c.start_bars + c.length_bars;
      const lo = Math.max(s0, fromBar);
      const hi = Math.min(e0, toBar);
      if (hi <= lo + EPS) continue; // doesn't touch the range
      const slice = sliceClip(c, lo, hi, bpb);
      adds.push({ ...slice, start_bars: slice.start_bars + width });
    }
    return adds;
  });

  // 2. Open `width` blank bars at `toBar`.
  const opened = insertSilence(session, toBar, width);

  // 3. Assign fresh ids to the duplicates and merge them in.
  let freshId = nextId(allClipIds(opened));
  const newClipIds: number[] = [];
  const tracks = opened.tracks.map((t, ti) => {
    const adds = (dupPerTrack[ti] ?? []).map((c) => {
      const withId = { ...c, id: freshId++ };
      newClipIds.push(withId.id);
      return withId;
    });
    return adds.length > 0 ? { ...t, clips: sortClips([...t.clips, ...adds]) } : t;
  });
  return { session: { ...opened, tracks }, newClipIds };
}
