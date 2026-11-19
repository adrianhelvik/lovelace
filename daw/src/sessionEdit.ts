/** Pure session-tree edits that preserve reference identity.
 *
 *  Every edit here runs inside a pointermove handler — dragging a note or a
 *  clip re-derives the session once per frame. SolidJS `<For>` reconciles by
 *  *reference*, so an edit that mints a fresh object for a track it did not
 *  actually change forces that track's entire lane to be torn down and rebuilt.
 *  Measured on an 8-track / 8-clip / 64-note session (64 bars): a naive
 *  `tracks.map(t => ({...t}))` recreated 6920 of 6920 arrangement DOM elements
 *  per frame — 100% — where identity-preserving edits recreate 865 (12.5%).
 *
 *  Hence {@link mapPreserving}: the one primitive the whole file is built on.
 *  It returns the *input array* when no element changed, which lets the change
 *  signal bubble all the way up — an edit touching one clip leaves every other
 *  track, and the `tracks` array itself, referentially identical.
 */
import type { Clip, EffectSpec, Note, Pattern, Session, Track } from "./types";
import { pruneMacrosForEffectRemoval } from "./macros";

/** `Array.prototype.map`, except it returns `items` itself when `f` returned
 *  every element unchanged. The identity of untouched elements is preserved
 *  regardless, so callers can compare with `===` to decide whether to spread. */
export function mapPreserving<T>(items: T[], f: (item: T) => T): T[] {
  let changed = false;
  const out: T[] = new Array(items.length);
  for (let i = 0; i < items.length; i++) {
    const next = f(items[i]);
    if (next !== items[i]) changed = true;
    out[i] = next;
  }
  return changed ? out : items;
}

/** Replace the clip with `clipId` by `next`. Tracks that hold no such clip come
 *  back referentially identical, as does the session when nothing matched. */
export function updateClipInSession(
  session: Session,
  clipId: number,
  next: Clip,
): Session {
  const tracks = mapPreserving(session.tracks, (t) => {
    const clips = mapPreserving(t.clips, (c) => (c.id === clipId ? next : c));
    return clips === t.clips ? t : { ...t, clips };
  });
  return tracks === session.tracks ? session : { ...session, tracks };
}

/** Propagate an edited clip's notes to its shared {@link Pattern} and re-sync the
 *  denormalised `notes` cache of every other clip that references it — the
 *  edit-once-update-all heart of Tier 1.1. Per-clip overlays (transpose / gain /
 *  fade / loop / mute) are untouched: they compose on top of the shared notes at
 *  emit. The edited clip itself already carries the new notes. */
export function propagatePatternNotes(
  session: Session,
  patternId: number,
  notes: Note[],
): Session {
  const patterns = mapPreserving(
    session.patterns ?? [],
    (p: Pattern) => (p.id === patternId ? { ...p, notes } : p),
  );
  const tracks = mapPreserving(session.tracks, (t) => {
    const clips = mapPreserving(t.clips, (c) =>
      c.pattern_id === patternId ? { ...c, notes } : c,
    );
    return clips === t.clips ? t : { ...t, clips };
  });
  if (patterns === (session.patterns ?? []) && tracks === session.tracks) {
    return session;
  }
  return { ...session, patterns, tracks };
}

/** Write `effects` to track `trackId`, chain-aware (Tier 1.3). If the track is
 *  linked to a shared {@link EffectChain} (`effect_chain_id`), the chain is
 *  updated and every track referencing it has its `effects` cache re-synced —
 *  edit-once-update-all for FX, the chain analogue of {@link propagatePatternNotes}.
 *  Otherwise only the track's own `effects` change. */
export function applyTrackEffects(
  session: Session,
  trackId: number,
  effects: EffectSpec[],
): Session {
  const track = session.tracks.find((t: Track) => t.id === trackId);
  const cid = track?.effect_chain_id;
  if (cid != null) {
    const chains = mapPreserving(session.effect_chains ?? [], (c) =>
      c.id === cid ? { ...c, effects } : c,
    );
    const tracks = mapPreserving(session.tracks, (t) =>
      t.effect_chain_id === cid ? { ...t, effects } : t,
    );
    return { ...session, effect_chains: chains, tracks };
  }
  const tracks = mapPreserving(session.tracks, (t) =>
    t.id === trackId ? { ...t, effects } : t,
  );
  return tracks === session.tracks ? session : { ...session, tracks };
}

/** True when two note lists differ in any musical field (Tier 1.1). Used to
 *  decide whether a clip edit is a *note* edit (propagates to its shared
 *  pattern) vs an overlay edit (transpose / gain / fade — stays per-clip).
 *
 *  Field-wise with a reference-equality fast path, not `JSON.stringify`. During
 *  a drag only the moved notes are fresh objects, so the `a[i] === b[i]` check
 *  short-circuits nearly every note — which makes this *faster* on longer
 *  lists, where stringifying got linearly worse (500 notes: 1.30 ms → <1 µs).
 *
 *  Open-ended attributes use a key-wise comparison; the small typed expression
 *  object is compared only after the scalar fast path. */
export function notesDiffer(a: readonly Note[], b: readonly Note[]): boolean {
  if (a === b) return false;
  if (a.length !== b.length) return true;
  for (let i = 0; i < a.length; i++) {
    const x = a[i];
    const y = b[i];
    if (x === y) continue;
    if (
      x.pitch !== y.pitch ||
      x.start_beats !== y.start_beats ||
      x.length_beats !== y.length_beats ||
      x.velocity !== y.velocity ||
      // `muted` is optional; absent and false mean the same thing.
      (x.muted ?? false) !== (y.muted ?? false)
    ) {
      return true;
    }
    if (attributesDiffer(x.attributes, y.attributes)) return true;
    if (JSON.stringify(x.expression ?? {}) !== JSON.stringify(y.expression ?? {})) return true;
  }
  return false;
}

function attributesDiffer(
  x: Record<string, number> | undefined,
  y: Record<string, number> | undefined,
): boolean {
  if (x === y) return false;
  // Absent and empty mean the same thing — a note with no extra attributes.
  const xe = x === undefined || Object.keys(x).length === 0;
  const ye = y === undefined || Object.keys(y).length === 0;
  if (xe && ye) return false;
  if (xe !== ye) return true;
  const xk = Object.keys(x!);
  const yk = Object.keys(y!);
  if (xk.length !== yk.length) return true;
  for (const k of xk) {
    if (!Object.prototype.hasOwnProperty.call(y!, k)) return true;
    if (x![k] !== y![k]) return true;
  }
  return false;
}

/** Replace a track's effect chain as one structural edit: an effect added,
 *  removed, moved or replaced. The chain is written through
 *  {@link applyTrackEffects}, so a shared chain updates every track that uses
 *  it. Macro mappings that pointed at a removed effect go, and later mappings
 *  shift down so they keep their effect. An effect counts as removed when its
 *  object is no longer in `effects`. The track's effect automation view
 *  closes, because its `fx:<i>:<j>` key may now point at another effect. */
export function replaceTrackEffectChain(session: Session, trackId: number, effects: EffectSpec[]): Session {
  const previous = session.tracks.find((t) => t.id === trackId);
  const kept = new Set(effects);
  const removed = (previous?.effects ?? []).map((fx, i) => (kept.has(fx) ? -1 : i)).filter((i) => i >= 0);
  const next = applyTrackEffects(session, trackId, effects);
  return {
    ...next,
    tracks: next.tracks.map((t) => {
      if (t.id !== trackId) return t;
      let macros = t.macros;
      if (macros?.length && removed.length) {
        // Highest index first, so each removal's shift stays valid.
        for (const index of [...removed].sort((a, b) => b - a)) macros = pruneMacrosForEffectRemoval(macros!, index);
      }
      return {
        ...t,
        macros,
        automation_view: t.automation_view?.startsWith("fx:") ? undefined : t.automation_view,
      };
    }),
  };
}
