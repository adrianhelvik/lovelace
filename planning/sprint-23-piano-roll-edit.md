# Lovelace DAW — Sprint 23: Piano-roll edit helpers

- **Arrow-key nudge** — with a note selected: ←/→ move its start by one grid
  cell, ↑/↓ transpose by a semitone (Shift+↑/↓ = an octave), clamped to the
  pitch range and `start ≥ 0`. (`preventDefault` so the page doesn't scroll.)
- **Quantize button** in the piano-roll header — snaps every note's start *and*
  length to the current grid (length floored to one grid cell).

Both purely piano-roll-local, frontend-only.

## Implementation

- `daw/src/components/PianoRoll.tsx`: `nudgeSelected`, `quantizeNotes`,
  arrow-key branches in `onKeyDown`, a `Quantize` chip-button next to `Close`.

## Not done / follow-ups

- No multi-note selection (nudge/quantize only act on the single selected note,
  except Quantize which acts on all notes — it's a clip-wide operation).
- No "quantize strength" (full snap only).
