# Lovelace DAW — Sprint 335: Multi-clip resize follows the drag

Dragging the right edge of a clip in the arrangement resized just that
clip, even when several clips were part of the selection. Ableton and
Bitwig both fan the resize delta out across a multi-selection so the
group keeps its relative shape — e.g. selecting a chorus of three
matching 2-bar clips and extending one to 4 bars stretches all three
to 4. We didn't. This sprint matches that.

## Behaviour

- If the dragged clip is part of a multi-selection (`selectedClipIds()`
  contains it and `size > 1`), the resize **delta** (`newLengthBars -
  baseLen`) fans out: every selected clip's `length_bars` is bumped by
  the same delta. Relative lengths are preserved.
- If the dragged clip is **not** in the selection, or the selection is
  size 1, the old behaviour kicks in: resize only that clip.
- Every clip clamps to a minimum of `0.25` bars individually — so
  shrinking a group can't bring any clip past the floor.
- Left-edge resize (sprint 117) is **not** fanned. The left edge moves
  notes inside the clip to preserve absolute timeline positions, which
  is more delicate than a right-edge length change; group-left-resize
  would need a separate sprint to think through the note-clipping
  semantics.

## Why delta, not "match the dragged length"

Two policies exist:
- **Match length**: every selected clip gets the dragged clip's new
  length. Useful when normalizing clip lengths.
- **Delta**: every selected clip gets `+delta` bars. Preserves relative
  shape.

Producers expressed a preference for delta-resize because relative
shape is more often meaningful (intros are intentionally shorter than
choruses). Match-length is already covered by the sprint-258 "Match
lengths to first" context-menu command.

## Implementation

`daw/src/App.tsx`:

- `handleResizeClip(clipId, newLengthBars)` now:
  - reads the dragged clip's current `length_bars` via
    `findClipAndTrackIndex` to compute `delta`.
  - checks `selectedClipIds()` for `fanOut = ids.has(clipId) && ids.size
    > 1`.
  - the inner `setSession` map clamps each clip's new length to
    `Math.max(0.25, …)`.

No history wrapper needed — the existing drag's history coalescing
(`COALESCE_MS`) collapses the entire drag into one undo step.

No backend / schema / types changes.

## Not done / follow-ups

- Group-left-resize: same delta fan-out for the left edge, including
  the note-shift semantics. Worth a separate sprint with explicit
  thought about what happens to clips whose new start would be negative.
- Hard floor: a group resize that would push some clip below 0.25 bars
  clamps that clip individually; others move by the full delta. Could
  alternatively clamp the **delta** itself so the relative shape stays
  perfectly intact. The current per-clip clamp matches the existing
  single-clip clamp behaviour.
