# Lovelace DAW — Sprint 333: Drag-to-reorder mixer strips

This was on the deferred list across the last several "deferred"
sections. Sprint 329 shipped a Move-left / Move-right context-menu
equivalent so reorder was reachable from the mixer at all, but the
canonical DAW gesture (drag the strip's name bar) was missing. This
sprint adds it.

## Behaviour

- **Press the name row** of any mixer strip and drag it horizontally.
  An accent vertical line shows where the strip would land if you drop
  here — sliding the cursor across other strips snaps the line to the
  nearest gap (left half → drop before, right half → drop after).
- Releasing over any other strip moves the dragged track to that slot.
  Drop semantics: the slot is computed on the pre-removal array, so
  "drop on strip 5" lands at index 5; the App-side `handleMoveTrackTo`
  adjusts for the in-place splice.
- The dragged strip dims to 30% opacity so the source is visible (and so
  the user can see where the gap will be when they release).
- Releasing outside the strip row cancels — no move. `dragend` clears
  state even when the browser cancels the drag.
- Touching the inline-rename input is unaffected: the dragstart handler
  bails when the target is an `<input>`, so a name-edit drag selection
  still works.

## Why HTML5 DnD (not pointer events)

Pointer events would mean either:
- Capturing the source's pointer and reading clientX continuously while
  walking the strips array — every interaction in this codebase that does
  cross-element pointer tracking pays the same cost.
- OR using `document.elementFromPoint(e.clientX, e.clientY)` inside the
  move handler.

HTML5 DnD gives us:
- A free "drag target" model (each strip can declare `ondragover` and
  the browser routes events to whichever strip the cursor is over).
- A free drag image (the browser snapshots the source element).
- A free "cancel on Esc / drop outside".

The two downsides — no fine-grained cursor lock, no touch support — are
acceptable here: the mixer is desktop-first, and the strip width (88px)
is wide enough that the default drag image is meaningful.

## Implementation

`daw/src/App.tsx`:
- New `handleMoveTrackTo(trackId, toIndex)` — splice + insert with the
  pre-removal-index adjustment so "drop at slot N" lands correctly even
  when removing from before N. Reuses `history.beginTransaction()` so
  the reorder is a single undo step.

`daw/src/components/Mixer.tsx`:
- New `dragSourceId` / `dropIndex` signals (createSignal added to
  imports).
- New `onMoveTrackTo` prop, wired to the new App-side handler.
- The strips' outer container gets `onDragOver` (preventDefault so the
  drop event fires), `onDragLeave` (clears dropIndex when leaving the
  entire row — `relatedTarget.contains` filter avoids internal-element
  noise), `onDrop` (fires `props.onMoveTrackTo` with the captured ids).
- Each strip wrapper gets `onDragOver` that narrows the dropIndex based
  on cursor-x relative to its rect (left half = i, right half = i+1).
- Each strip's name row gets `draggable`, `onDragStart` (sets dataTransfer
  + dragSourceId; bails on `<input>` targets so rename drags still work),
  `onDragEnd` (clears state).
- An absolutely-positioned accent bar renders at `left = 12px (p-3) +
  dropIndex * 89px (88 strip + 1 gap) - 1px`. `Show`-gated on
  `dragSourceId() != null && dropIndex() != null` so it's invisible when
  not dragging.
- Dragged strip dims to 30% opacity (`opacity-30`) and skips its
  selection ring while in flight.

`daw/src/components/ShortcutsOverlay.tsx`:
- One new line under "Browser & library" — "drag mixer strip name →
  Reorder the strip — an accent line shows the drop position".

No backend / schema / types changes — pure frontend.

## Not done / follow-ups

- The drag image is the strip's full DOM snapshot. Browsers render it
  faithfully but the strip dims (opacity-30) before the screenshot is
  taken, which can look slightly washed out. Could be fixed with
  `setDragImage` to capture a brighter clone, but it's not enough of a
  visual problem to plumb.
- Folder co-move: moving a folder strip doesn't drag its members along.
  Same behaviour as the arrow-key / Move-left / Move-right operations
  (sprints 21, 329). A follow-up sprint could add co-move with an
  Alt-modifier or as the default for folder strips.
- No autoscroll when the cursor pins to the strip container's edge. With
  the current 88px strip width, ~10–12 strips fit on a typical desktop
  screen; users rarely need to scroll mid-drag. Add later if a user with
  a 40-track session asks.
- Mixer-to-arrangement drag (drag a mixer strip to reorder it via the
  arrangement view) isn't covered. They share the same `tracks` array,
  so reorder in the mixer immediately reflects in the arrangement —
  cross-view drag would be cosmetic.
