# Lovelace DAW — Sprint 321: Per-note ratchet from the context menu

The "Chop" tool in the piano-roll Notes popover splits each target note into
N equal pieces (sprint 90). Reaching it is a four-click journey from a
note: pop the Notes ▾ menu, find Chop, set the count, fire. Bitwig and
Maschine put the same operation on the note's right-click menu — single
gesture from note to ratchet. This sprint mirrors that.

## Behaviour

- Right-clicking a note now shows a `Ratchet note` (or `Ratchet N notes`
  for a multi-selection) button strip with `×2 ×3 ×4 ×6 ×8`. Clicking a
  count splits every selected note into that many equal back-to-back
  pieces in place, inheriting pitch, velocity, and `muted` from the
  source note.
- Notes whose split would produce sub-`1/256β` pieces are left untouched
  (a guard already used by `chopNotes`).
- The freshly-made pieces become the new selection, so a follow-up
  context-menu operation (Mute, Delete, Ratchet again) targets them.
- The existing Notes-popover "Chop" entry still works and now shares the
  same code path.

## Why the chosen counts

`×2 ×3 ×4 ×6 ×8` covers the common ratchets:
- ×2 / ×4 / ×8 — power-of-two snare rolls and hi-hat ratchets.
- ×3 — triplet ratchet from a quarter or eighth note.
- ×6 — triplet over a half-beat / sextuplet.

`×5 ×7` are rare enough to leave for the popover's free-form numeric
field. Same upper bound as Chop (16) — anything denser is better done by
adjusting `Roll` rate.

## Implementation

`daw/src/components/PianoRoll.tsx`:

- Extracted the splitting loop from `chopNotes` into a new helper
  `ratchetNotes(indices, n)` — same logic, takes a count and an explicit
  index set instead of the implicit popover target. `chopNotes` is now a
  one-liner over it.
- `onNoteContextMenu` gained a `menuButtons` row between the
  pitch-selection helper and Delete:
  ```
  Ratchet note   ×2 ×3 ×4 ×6 ×8
  ```
  (`menuButtons` is the same chip-strip primitive used by sprint 129's
   transpose row.)
- `menuButtons` added to the `contextMenu` import list.

No backend, schema, or types changes — purely a TS context-menu addition.

## Not done / follow-ups

- No "Ratchet with decreasing velocity" variant (e.g. roll-out). The
  existing velocity tools in the Notes popover (Fade in/out, sprint 88)
  can be applied after the ratchet to get the same effect.
- The button strip doesn't reflect the most-recent count (no "last used"
  hint). Cheap to add later if there's wear-pattern data.
- No keyboard shortcuts. Could bind `R` to "ratchet ×2 selected" but
  `R` is currently free and feels too generic for one count.
