# Lovelace DAW — Sprint 325: Middle-click pan in the piano roll

Sprint 324 added middle-click drag panning to the arrangement viewport
but deferred the piano roll to keep that sprint a one-file change. This
sprint completes the gesture coverage.

## Behaviour

- **Middle-click + drag** anywhere inside the piano-roll scroll area
  pans the viewport (counter-scroll horizontally for time, vertically
  for pitch). Same gesture, same semantics as sprint 324.
- Note interactions are unchanged. Left-click on the grid still creates
  notes (or paints in step mode); left-click on an existing note still
  selects / moves / resizes; Shift+drag still marquee-selects.
- The horizontal pan immediately re-syncs the sticky piano-keys column
  via the existing `onScroll` → `syncKeysScroll` plumbing, so the keys
  follow the pitch axis.

## Why pan state lives outside the `Drag` union

The Drag union (`move | resize | velocity | velRamp | marquee |
stepPaint`) represents *content* edits — each variant has a `setDrag`
counterpart and gets cleared by the same `onPointerUp` reset. Pan is a
*viewport* gesture: no notes change, no history entries get coalesced.
It also has to coexist with hover-pitch tracking (which runs while
`drag()` is null) without blocking it. A separate `panStart: { … } |
null` ref keeps the two concerns from leaking into each other.

## Implementation

`daw/src/components/PianoRoll.tsx`:

- New `panStart` ref next to the `gridRef` declaration.
- `onPanPointerDown(e)`: early-return on `e.button !== 1`; otherwise
  records the pointer + scroll position and captures the pointer.
- `onPointerMove` gets a short pan branch *before* the existing
  drag-state dispatch — when `panStart` is set, scroll counter-tracks
  the cursor and the function returns. Hover-pitch and the drag
  state-machine see no change.
- `onPointerUp` clears `panStart` alongside the existing drag / marquee
  clears.
- The scroll container's `onPointerDown` is now wired to
  `onPanPointerDown` (it previously only had `onPointerMove` /
  `onPointerUp` / `onPointerCancel`).

The inner grid content (`gridContentRef`) keeps its own
`onPointerDown={onGridPointerDown}` handler, which early-returns on
`e.button !== 0` — so middle-click bubbles up to the scroll
container's pan handler without firing a stray content interaction.

No backend, schema, or types changes — pure event-handler addition.

## Not done / follow-ups

- The Mixer view doesn't really scroll (the strips fit on screen at
  typical track counts), so middle-click pan there would be cosmetic.
  Skipped.
- No cursor change to "grabbing" during pan. Same reasoning as sprint
  324 — browsers don't lock the cursor on middle-button drags, and a
  body-class swap is more plumbing than the visual upgrade justifies.
