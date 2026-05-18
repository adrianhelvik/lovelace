# Lovelace DAW — Sprint 329: Mixer-strip Move-left / Move-right

The arrangement track-header context menu has "Move up" / "Move down"
entries (the per-±1 reorder API). The mixer strip's context menu had
instruments / FX / mute / solo / colour but no reorder. Reaching reorder
from the mixer meant flipping back to the arrangement, which is a UX
gap — mixer users tend to live in the mixer. Drag-to-reorder is a
bigger sprint; this one ships the small win.

## Behaviour

- Right-clicking a mixer strip (both regular and group strips) now shows
  **Move left** / **Move right** entries. They call the same
  `handleMoveTrack(trackId, ±1)` the arrangement uses, so the swap is
  one-to-one consistent with the existing keyboard / hover path.
- The buttons disable when the strip is at the start (Move left) or
  end (Move right) of `props.tracks`. The disabled state matches the
  existing "Move up / down" entries in the arrangement track header.
- The arrangement updates simultaneously — both views share `Session.tracks`
  ordering. A user reordering in the mixer sees the arrangement re-stack
  in real time.

## Why not drag-to-reorder

Drag-to-reorder would be the canonical DAW interaction (Ableton's pull-
the-name-bar), but it carries non-trivial UX work: insertion-point
indicator, drop-target highlighting, edge-of-list autoscroll, and the
edge case where a folder's members ride along. This sprint defers that
and ships the keyboard / menu equivalent so the feature is reachable
from the mixer at all.

## Implementation

`daw/src/components/Mixer.tsx`:

- New `onMoveTrack: (trackId: number, delta: -1 | 1) => void` prop in
  the `Props` interface, with a docstring linking it to the arrangement
  handler.
- The strip's context menu builder gained two `menuItem` entries
  (regular-track and group-track branches each get them) sitting after
  the colour swatches and before the ungroup entry. `disabled:` is wired
  to the `i` index from the surrounding `Index` so the boundary cases
  are handled.

`daw/src/App.tsx`:
- `<Mixer …>` call gains `onMoveTrack={handleMoveTrack}`. `handleMoveTrack`
  already exists from sprint 21.

No backend / schema / types changes.

## Not done / follow-ups

- The classical drag-to-reorder gesture. Deferred again — listed in the
  follow-ups for a future sprint.
- Folder co-move: moving a folder strip doesn't drag its members along
  (they stay where they are and the folder slot just swaps with its
  neighbour). The arrangement's "Move up / down" has the same behaviour;
  fixing it is a separate sprint with a clear scope.
- No range-move ("Move N tracks left by K"). The single-strip reorder
  covers the typical "ugh, this should be next to that" gesture; a
  multi-select reorder would require a different drag model.
