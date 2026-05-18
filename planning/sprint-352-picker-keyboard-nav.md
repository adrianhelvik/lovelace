# Lovelace DAW — Sprint 352: Effect picker keyboard navigation

Sprint 351 added a Filter input + Enter-to-pick-first-match to the
EffectRack's effect picker. The follow-up note flagged that arrow
keys should navigate the filtered list instead of being Enter-only.
This sprint adds that: ↑/↓ on the search input bumps the highlighted
row, Enter commits the highlighted one. Hovering with the mouse also
moves the highlight so the visual focus tracks the user's pointer.

## Behaviour

- ↓ on the search input moves the highlight down by one (clamped to
  the last row). ↑ moves up (clamped to 0).
- Enter on the input commits the *highlighted* row, not the first
  match. With no arrows pressed yet, highlight=0 so behaviour matches
  sprint 351's Enter-on-first-match.
- Mouse hover sets the highlight to the hovered row (`onMouseEnter`),
  so picking up the keyboard after pointing somewhere stays in the
  same spot.
- The highlighted row gets an accent-tinted background
  (`bg-(--color-accent)/15`); other rows keep the existing
  hover-only background.
- Highlight resets to 0 whenever the query changes (every new
  substring makes the new first match the next Enter target) or
  the picker opens/closes.

## Implementation

`daw/src/components/EffectRack.tsx`:
- New `pickerHighlight` signal. Two `createEffect`s reset it: one
  tied to `picking()` (open/close), one to `pickerQuery()` (typing).
- Input `onKeyDown` handles ArrowDown / ArrowUp / Enter; clamps to
  `filteredCatalog().length`.
- Row's `classList` adds the accent-tint when `idx() ===
  pickerHighlight()`; `onMouseEnter` updates the highlight.

No backend / schema changes. ~25 LOC.

## Not done / follow-ups

- Highlighted row doesn't auto-scroll into view if it's below the
  fold (long catalog after a narrow filter). Could call
  `scrollIntoView({ block: "nearest" })` from a `createEffect` on
  `pickerHighlight()`.
- Home/End to jump to first/last match would be a small extension.
- The catalog still doesn't show a count of matches anywhere; could
  surface "{N} effects" next to the filter input.
