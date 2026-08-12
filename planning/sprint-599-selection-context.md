# Sprint 599 — One selection context

## The pain

Arrangement selection and Browser destination were related only by some entry points. Clicking a track updated both, but clicking a clip on another track left the Browser pointed at the old track. Choosing a track from the Browser dropdown changed only the dropdown. Duplicating a track could leave an old clip selected while highlighting the new track. All of those states were individually legal to the code and collectively dangerous to the musician.

An inspector built on that model would merely make the disagreement more visible.

## Decision

Treat clip selection as nested track context:

- One or many selected clips on one track select that parent track and make it the safe Browser destination.
- Selected clips spanning tracks select every parent track but deliberately clear the Browser destination; changing a sound has no unambiguous target.
- Choosing a Browser destination is an explicit track-selection gesture and clears clip selection.
- Clicking a track is a track-selection gesture and clears clip selection.
- Duplicating/grouping into a new track context clears stale clip selection.
- Clearing/removing the active track also clears an invalid Browser target.

This is one source-of-truth behavior, not a ban on hierarchy: a clip and its parent track may both be selected because both facts are true. What may not survive is an unrelated parent or destination.

## Changes

- Co-located clip selection, track selection, range anchor, and Browser destination state in App.
- Added a pure `contextForClipSelection` policy that derives parent tracks in session order and permits a Browser target only for one parent.
- Added a reactive reconciliation seam so programmatic clip operations and cross-track moves keep Arrangement, Mixer, and Browser aligned.
- Routed additive clip selection through the same selection entry point.
- Made Browser destination changes select the corresponding track.
- Made track selection clear clip selection before establishing its new context.
- Cleaned stale clip/Browser context during duplicate, group, ungroup, remove, and clear-selection paths.

## Evidence

- `pnpm test` — 27 files / 348 tests passed. New policy tests cover multiple clips on one track and ambiguous selections across tracks.
- `pnpm build` — production frontend build passed; existing Tauri dynamic-import and >500 kB bundle warnings remain.
- Live two-track workflow at 1280×800:
  - selecting track 1’s clip highlights track 1 and changes Browser `Apply to` from track 2 to track 1;
  - Shift-selecting track 2’s clip highlights both parent tracks, changes `Apply to` to “Select a track…”, and disables preset mutation;
  - explicitly choosing track 2 in `Apply to` clears the clip selection, selects only track 2, and re-enables preset mutation.

## Honest remainder

- Browser preset/effect clicks still commit immediately. Audition, accept, and cancel need a transactional model with restoration of the original sound.
- Multi-track sound application is intentionally unavailable rather than designed; a future batch workflow should be explicit about replacing versus layering.
- The state is now coherent but remains owned by App. The next inspector slice can extract a workspace-selection controller once its clip/track API is exercised by more than these existing consumers.
- Piano-roll focus is an editing context distinct from arrangement selection; its close/retain behavior needs its own workflow audit instead of being folded into this rule accidentally.
