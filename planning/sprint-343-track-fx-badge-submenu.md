# Lovelace DAW — Sprint 343: Per-track fx badge right-click submenu

Sprint 342 made the master strip's `FX · N ⌇M` button surface a
right-click submenu that jumps directly to any master-FX param curve.
The per-track `fx·N ⌇M` chip still only supported left-click (open
rack), even though the same kind of jump-to-curve gesture belongs there.
The list of automated track params *did* live on the track-header
context menu under "Show … automation" entries, but you had to right-
click the *track header* (somewhere away from the fx chip) and scroll
past unrelated items to reach them.

This sprint adds the same right-click submenu to the track's `fx·N`
chip itself — consistent with sprint 342, and one cursor-trip closer
to the curve you actually want.

## Behaviour

- Right-click the track header's `fx·N ⌇M` chip.
- Context menu lists every automated FX param on this track, shaped
  `Show {Effect} · {param name} automation` (or `Hide …` when the
  curve is already on screen). Selection toggles
  `automation_view` between the key and `undefined` — same handler
  the existing track-header submenu calls.
- A separator + `Open effect rack…` fallback at the bottom so the
  right-click is never a dead-end when no FX automation exists.
- Title hint extended to mention "right-click to jump to a curve"
  when automation is present.

## Implementation

`daw/src/components/TrackHeader.tsx`:
- New `onContextMenu` on the existing `fx·N` button. Reuses
  `effectDef` (already imported), the existing `props.automationView`
  + `props.onSetAutomationView` handlers (already wired through), and
  the per-curve `fx:i:j` key shape that the rest of the automation UI
  uses.
- `e.stopPropagation()` so the broader track-header context menu
  doesn't also fire.

No new props, no schema / backend changes. ~30 LOC.

## Not done / follow-ups

- The per-track context menu still has the same entries under its
  generic right-click. That's intentional — both surfaces are valid,
  and the track menu also offers volume / pan automation toggles
  which don't make sense on the fx chip. Could de-duplicate by
  hiding the FX-curve entries from the broader track menu now that
  the chip serves them, but that's a larger UX call.
- The submenu items still encode visible-or-hidden via the
  Show/Hide label rather than a checkmark glyph — same as sprint
  342. A small consistency follow-up would make both surfaces grow
  the checkmark together.
