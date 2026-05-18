# Lovelace DAW — Sprint 331: Alt+wheel on a note nudges its velocity

Sprint 330 added digit-keys for setting selection velocity in jumps of
10%. Producers also want fine adjustment — Maschine, Live's clip view,
and Bitwig all let you scroll-wheel over a note to nudge its velocity by
a few percent. This sprint adds the gesture.

## Behaviour

- **Alt+wheel on a note** nudges its velocity in 5% steps. Shift+Alt+wheel
  bumps that to 10% for a coarser adjustment. The note clamps at 0 and 1.
- If the scrolled note is part of a multi-selection, the same delta fans
  out to every selected note (additive clamp). So a "boost the snare row
  by a tick" gesture preserves the relative shape across the selection.
- If the scrolled note is *not* selected, only that one note moves.
- **Plain wheel** (no Alt) falls through to the browser — the piano-roll
  scroll still works inside the note's bounding box.

## Why Alt, not plain wheel

The piano roll scrolls on plain wheel — that's the dominant gesture
inside the grid. Hijacking plain wheel for velocity would break every
"scroll to find a different bar" reflex. Alt is the canonical
"per-element fine-adjust" modifier on web (and matches Maschine /
Bitwig); Shift escalates from fine to coarse the way it does for the
arrangement's BPM wheel-nudge (sprint 168) and the loop-region nudges.

## Implementation

`daw/src/components/PianoRoll.tsx`:

- New `PianoNoteProps.onWheel?: (e: WheelEvent) => void` prop.
- `PianoNote` wraps its outer `<div>` `onWheel={(e) =>
  props.onWheel?.(e)}` — undefined leaves plain scroll untouched.
- The `<For>` over notes passes `onWheel={(e) => onNoteWheel(e, idx())}`.
- `onNoteWheel(e, idx)` is a small handler near `noteIndicesOnPitch`:
  - early-return on `!e.altKey` (so plain-scroll falls through)
  - `e.preventDefault() / stopPropagation()` to avoid scroll
  - `stepBase = 0.05` (or `0.10` with Shift)
  - delta is `±stepBase` from `e.deltaY` sign
  - target = selection if the scrolled note is in it and size > 1, else
    `{ idx }`
  - `commitNotes` clamps each target's velocity to `[0, 1]`

`daw/src/components/ShortcutsOverlay.tsx`:
- One new line in the Piano-roll section.

No backend / schema / types changes.

## Not done / follow-ups

- No visual hint while scrolling (the velocity strip below the notes
  updates live; the note rectangle's fill also brightens since fill is
  a `color-mix` over velocity). That's enough feedback in practice.
- No "lock" affordance — every Alt+wheel on a note nudges. If the user
  doesn't want to disturb the selection they un-select before scrolling.
- The arrangement-level Alt-wheel doesn't yet have a fine-adjust use; we
  could later bind it to clip-gain fine adjust.
