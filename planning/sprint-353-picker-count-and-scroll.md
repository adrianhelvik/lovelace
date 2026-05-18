# Lovelace DAW — Sprint 353: Picker match count + auto-scroll

Two small follow-ups from sprint 352 (effect picker keyboard nav):

1. **Match count chip.** While typing in the picker's filter input, a
   `5/28` chip appears in the header next to the title. Tooltip
   reads "5 matches of 28". Hidden when the query is empty.
2. **Auto-scroll highlight into view.** ↑/↓ on the search input can
   push the highlighted row past the picker's scroll window. A
   `createEffect` per row calls `scrollIntoView({ block: "nearest" })`
   when the row becomes highlighted, so the next match is always
   visible. `nearest` block-mode means hover doesn't tug the view
   around — it only scrolls when the row was actually off-screen.

## Implementation

`daw/src/components/EffectRack.tsx`:
- New `<Show when={pickerQuery().trim() !== ""}>` block renders the
  count chip in the picker header next to the title.
- Each picker row carries a `ref={btnEl}` capture; a row-local
  `createEffect` watches `pickerHighlight()` and calls
  `scrollIntoView` when this row becomes the highlight.

No backend / schema changes. ~25 LOC.

## Not done / follow-ups

- The chip uses `5/28` shorthand. A spelled-out "5 of 28" might be
  clearer for non-power-users; the chip is small so concision wins.
- Home / End to jump to first / last filtered row (sprint 352
  follow-up note) is still open.
- The picker doesn't recall the last-used effect across sessions;
  a "Recent" section could land later.
