# Sprint 590 (Goldilocks): roll header overflow + commitNotes updater API

## The pain
1. The piano-roll header has accreted controls (587–589 added Step In, ⌨ typing,
   Frame, chord entries…) and now overflows to x≈3100 on a 1900px viewport —
   the exact disease the FX picker had before sprint 562. First impressions die
   here; the standing bar is "hobby producer gets blown away."
2. Burst writers can't read `props.clip` between commits (Solid prop round-trip),
   which has now forced TWO shadow-array workarounds (paint drag's `touched`,
   step entry's chord shadow). Sprint 589's reflection: "a `commitNotes` that
   takes an updater function would fix the class of bug."

## Tasks
1. **Header grouping pass**: reorganize the roll header into coherent groups
   (grid/snap · scale/key · entry modes · view) with the sprint-562 FX-picker
   grouping idiom; overflow-safe at 1280px (collapse less-used groups into a
   menu). No feature removed, everything reachable ≤2 clicks. dev-browser
   screenshot at 1280 and 1900px.
2. **`commitNotes(updater)`**: change the roll→App note-commit contract to
   accept `(prev: Note[]) => Note[]` (keeping the value form working or
   migrating all callers), then DELETE both shadow-array workarounds and rely on
   the updater. Existing paint/chord/step vitest coverage must still pass —
   that's the proof the class of bug is gone.

## Done when
- 1280px viewport shows the full header with zero horizontal overflow
  (screenshot); all controls reachable; existing shortcuts unchanged.
- Both shadows deleted; 290+ vitest green; tsc clean.

## Non-goals
- No new features; no visual redesign beyond grouping (keep the copper design
  language); no changes to Arrangement headers.
