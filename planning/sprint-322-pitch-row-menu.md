# Lovelace DAW — Sprint 322: Per-pitch context menu on the piano-keys lane

The piano-keys column on the left of the piano roll was display-only —
right-clicking a row got the browser's default menu. Every other DAW
puts row-scoped operations there (FL Studio's step sequencer, Ableton's
drum rack, Bitwig's drum machine). This sprint reclaims that surface.

## Behaviour

Right-clicking any pitch row opens a menu scoped to that pitch (within
the current clip):

- A header row reads `C3 — 4 notes` (or `Kick (C2) — 8 notes` in drum
  view), disabled, just for context.
- **Select all on this pitch** — replaces the selection with every note
  on that pitch. (Mirrors the existing note-context menu entry, but
  reachable without an existing note.)
- **Mute / Unmute all on this pitch** — flips `muted` on every note on
  that pitch. The label reads "Unmute…" when every existing note is
  already muted.
- **Fill row** chip strip with `1/4 1/8 1/16 1/32` — stamps a note at the
  given rate across the whole clip span on this pitch. Cells already
  occupied by a user note are skipped (gap-fill, not overwrite). New
  notes inherit velocity 0.8 and length = rate (so the row looks like a
  continuous gate; FL Studio convention).
- **Clear N notes on this pitch** — danger-tinted; deletes every note on
  that pitch and clears the selection.

Items that would no-op (Select / Mute / Clear when the row is empty) are
hidden — only Fill is always shown, since "fill an empty row" is the
typical drum-view use case.

## Why these ops, in this order

The menu walks "look → adjust → bulk-edit":

- *Select* and *Mute* leave the notes in place — non-destructive.
- *Fill* adds notes — additive.
- *Clear* deletes everything — last, danger-tinted.

Drum view re-uses the same handler unchanged; the label just substitutes
the kit-lane name. "Clear all kicks" is the workflow that motivated the
sprint.

## Implementation

`daw/src/components/PianoKeys.tsx`:
- New `onPitchContextMenu?: (pitch: number, e: MouseEvent) => void` prop.
- Each row wires `onContextMenu={(e) => props.onPitchContextMenu?.(p, e)}`.
  When the prop is omitted (no current consumer, but kept for symmetry)
  the row falls back to the browser menu — same as today.

`daw/src/components/PianoRoll.tsx`:
- `noteIndicesOnPitch(pitch)` — every note on that pitch (muted or not).
- `fillRow(pitch, rateBeats)` — gap-fill stamp across the clip span. The
  occupied check uses `rateBeats / 2` as the cell tolerance, matching
  step-mode's `noteIndicesAtCell` style.
- `onPitchContextMenu(pitch, e)` — builds the menu shown above; reuses
  the existing `setNotesMuted` / `commitNotes` / `setSelection` helpers
  so undo / coalescing works the usual way.
- `PianoKeys` call now passes `onPitchContextMenu={onPitchContextMenu}`.

No backend, schema, or types changes.

## Not done / follow-ups

- No "Fill on offbeats" / "Fill skipping every other" variants. Could be
  modeled as a `Fill: 1/4-off 1/8-off …` strip but the polyrhythm needs
  are rare enough; the chop / shift tools already cover them.
- The menu always operates on **the current clip**. A producer might
  want "clear this pitch across all clips on this track" — that'd be a
  separate, scarier "scope: clip / track / song" toggle. Skipped.
- Fill velocity is fixed at 0.8. We could match the most recently created
  note's velocity, but for drum view that's almost always 0.8 anyway.
