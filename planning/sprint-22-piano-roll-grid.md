# Lovelace DAW — Sprint 22: Piano-roll grid setting

A `Grid` dropdown in the piano-roll header — 1/4, 1/8, 1/16, 1/32, 1/64 (note
values; a 1/4 note = one beat) — controls note add/move/resize snapping and the
sub-beat divider density. Default 1/16. Previously the snap was a hardcoded
`SNAP_DENOMINATOR = 16` (which actually meant 1/16 *of a beat* = a 1/64 note,
despite a comment claiming "sixteenth note") — now it's `gridSubdivisions`
(subdivisions per beat) with a sane 1/16-note default. The setting is UI state
in `App.tsx` (persists across opening different clips), not saved in the project.

## Implementation

- `daw/src/components/PianoRoll.tsx`: `gridSubdivisions` / `onChangeGrid` props;
  `snap`/`minLength`/`totalSubBeats`/`minorSnaps` derive from it; `GRID_OPTIONS`
  exported; a `<select>` in the header.
- `daw/src/App.tsx`: `gridSubdivisions` signal (default 4 = 1/16 note), threaded.

## Not done / follow-ups

- The arrangement clip snap is still a separate hardcoded 1/4 bar (not unified
  with the piano-roll grid).
- No triplet grid (1/8T etc.).
- No "snap off" — the finest (1/64) is effectively free placement.
