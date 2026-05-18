# Lovelace DAW — Sprint 320: Step-mode paint drag

Step mode (auto-on with drum view) accepted one cell per click. Every other
DAW step sequencer (FL Studio, Logic Step Sequencer, Bitwig drum machine,
Maschine, Renoise…) lets you hold and drag across a row to lay down a
flurry of cells in one gesture. This sprint adds that.

## Behaviour

- In step mode, pressing on an **empty** cell adds it (unchanged) **and**
  enters paint-add mode: every fresh cell the cursor enters along the drag
  path gets a 1-cell note. Cells that already contain notes are skipped —
  the gesture is purely additive, no toggle.
- Pressing on a **filled** cell removes it (unchanged) **and** enters
  paint-remove mode: every fresh filled cell the cursor enters has its
  notes removed. Empty cells along the path are skipped.
- The paint mode is **fixed at press time** — once you start adding, the
  drag stays additive even when crossing filled cells; once you start
  removing, you can only erase. (Without this lock, dragging diagonally
  across a half-full row would oscillate cell-by-cell.)
- A `touched` cell-key set means each cell is visited at most once per
  drag, so cursor wiggle inside one cell doesn't churn.
- Chord mode interacts the obvious way: each touched cell stamps the whole
  chord (chord mode is disabled in drum view, which is the typical paint
  use-case, but the path is preserved for melodic step mode).
- Outside step mode, behaviour is unchanged — the existing
  click-then-resize drag handles fresh notes, marquee selection handles
  Shift-drag, etc.

## Why fixed-mode

The first instinct is "toggle every cell crossed". That makes diagonal
drags chaotic on a row with existing hits: cells alternately appear and
disappear with each pixel of cursor movement. Locking the mode to the
first cell's state means a single drag is always coherent — either
laying down a beat or wiping it out — which is what every other DAW
does and what users expect.

## Undo / coalescing

`SessionHistory.setSession` already coalesces edits within 400ms into one
history entry. A drag emits many `commitNotes` calls, but they all collapse
into a single undo step — same as the existing move/resize drags.

## Implementation

`daw/src/components/PianoRoll.tsx`:

- New `Drag` variant `{ kind: "stepPaint"; mode: "add"|"remove"; touched:
  Set<string> }`.
- New helpers next to `snap` / `minLength`:
  - `cellKey(pitch, cellIdx)` — `"${pitch}:${cellIdx}"`.
  - `beatToCellIdx(beat)` — `Math.round(beat * gridDenom)`.
  - `noteIndicesAtCell(pitch, cellIdx)` — finds notes whose
    `start_beats` lies within half a cell of the cell's left edge
    (tolerates fp drift).
- `onGridPointerDown` step-mode branch: after the initial cell is added,
  set `drag = { stepPaint, mode: "add", touched: { firstKey(s) } }` and
  call `setPointerCapture`. (Previously: `return` immediately.)
- `onNotePointerDown` step-mode branch: after the clicked note is removed,
  set `drag = { stepPaint, mode: "remove", touched: { thatKey } }` and
  call `setPointerCapture`. (Previously: `return` immediately.)
- `onPointerMove` gains a `stepPaint` branch: walks the cell under the
  cursor, stamps a chord, and for each pitch checks `touched` + the cell
  occupancy to decide whether to add a 1-cell note or filter out the
  existing one(s). All mutations go through `commitNotes` so undo coalesces.

No backend, schema, or types changes — pure piano-roll input.

## Not done / follow-ups

- No velocity-paint dimension. A common Maschine-style enhancement is to
  bias velocity by cursor Y inside the cell, but cells are 12px tall in our
  layout — too noisy. Velocity tools already cover the bulk pass.
- The note length on painted cells is always `1 / gridDenom()`. We could
  match the most recently created note's length, but in step mode "one
  cell per beat-subdivision" is the canonical assumption.
- No visible drag-trail preview — the cells appear as they're committed.
  A ghosted preview-on-hover would be nice but the immediate-commit path
  is fast enough that it feels indistinguishable in practice.
