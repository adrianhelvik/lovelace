# Sprint 600 — Put the next action in context

## The pain

Once a project had tracks, adding another sound lived after the last arrangement row. Common selected-track actions were split between the 200 px header, the global Browser button, modal panels, and the long track menu. Clip selection told the footer what was selected but did not offer the next musical action. A coherent selection model existed after sprint 599, yet the user still had to travel away from it.

## Decision

Add a stable, one-row selection action surface between transport and workspace for populated projects. It follows the current hierarchy:

- **No selection:** explain the context and keep Add Instrument / Add Sample available.
- **One track:** show identity and instrument, then Sound, FX, Arm, and Duplicate.
- **Multiple tracks:** show the count, then selection-aware Mute, Solo, Group, and Duplicate.
- **One clip:** show clip and parent track, then Edit notes, Mute, Loop, Duplicate, and Sound.
- **Multiple clips:** show count and parent scope, then Duplicate and Sound only when there is one unambiguous parent.

Creation actions remain at the right edge in every populated context. The blank project keeps its larger intentional start workspace instead of duplicating the action bar.

The bar exposes high-frequency next steps; it does not attempt to become a full property sheet. Detailed transforms remain in editors, mixer, and the track/clip menus until repeated use demonstrates the right inspector structure.

## Changes

- Added `SelectionBar.tsx` as a pure context-to-actions component.
- Mounted it only for populated sessions so it does not compete with the blank-project start state.
- Added persistent Add Instrument and Add Sample actions above long arrangements.
- Connected Sound to the already-safe Browser target without discarding clip selection.
- Connected selected track FX, record arm, mute/solo fan-out, group, and duplicate actions.
- Connected selected clip edit, mute, loop, duplicate, and parent-sound actions.
- Suppressed parent-sound actions for cross-track clip selection instead of guessing.

## Evidence

- `pnpm test` — 28 files / 350 tests passed. New interaction scenarios cover the no-selection creation route and the single-clip edit/loop/parent-sound route.
- `pnpm build` — production frontend build passed; existing Tauri dynamic-import and >500 kB bundle warnings remain.
- Live 1280×800 blank geometry — the bar is absent, leaving the dedicated start workspace as the sole first-run decision surface.
- Live 1280×800 selected-clip geometry — the bar is 41 px high with `Edit notes`, `Mute`, `Loop`, `Duplicate`, `Sound`, `+ Instrument`, and `+ Sample` fully in view; `scrollWidth` equals `clientWidth` at 1280 px.
- The selected-clip workflow keeps the clip’s name and parent track visible while every button target is 32 px high.

## Honest remainder

- Sprint 606 adds progressively disclosed track level/pan/transpose with mixed-value handling. Clip/note/device properties and direct curve navigation still belong in deeper selection contexts.
- The bar’s supported geometry is desktop-first; a narrower-window collapse strategy should group creation and secondary actions instead of allowing wrapping chaos.
- Instrument and effect Browser application is still immediate rather than transactional.
- Record arm is visible, but device/count-in/monitoring preflight remains split between the track and Record context menu.
- More commands can be removed from the 60-item track menu only after real usage shows that this bar’s choices are the right recurrent set.
