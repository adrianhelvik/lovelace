# Lovelace DAW — Sprint 21: Track reorder & duplicate

A hover-reveal toolbar on each track header: `↑` `↓` move the track within the
stack (disabled at the ends), `⧉` duplicates it, `×` removes it (the existing
confirm-then-remove). Frontend-only — the emitter doesn't depend on track order,
and a duplicated track gets fresh track and clip ids, a `"<name> copy"` name,
and deep-copied notes/effects; it's inserted right after the original.

## Implementation

- `daw/src/App.tsx`: `handleMoveTrack(trackId, ±1)` (swap in `session.tracks`),
  `handleDuplicateTrack(trackId)` (deep copy + fresh ids + splice after);
  both transactional. Threaded via `onMoveTrack` / `onDuplicateTrack`.
- `daw/src/components/Arrangement.tsx`: passes `isLast` + the move/duplicate
  callbacks to `TrackHeader`.
- `daw/src/components/TrackHeader.tsx`: the hover toolbar replaces the lone `×`.

## Not done / follow-ups

- No drag-to-reorder (uses ↑/↓ buttons — Ableton uses drag).
- No track color override (still index-based; `TRACK_COLORS[idx % 6]`).
- No undo-group naming ("Duplicate track" etc. are just generic undo steps).
