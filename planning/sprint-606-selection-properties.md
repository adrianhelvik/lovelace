# Sprint 606 — Shape the selected tracks in place

## The pain

The selection bar made the next action visible, but shaping selected tracks still meant finding small controls on each expanded header or entering a roughly sixty-command context menu. Multi-selection made the mismatch sharper: Mute/Solo/Group understood the selection, while level and pan required editing tracks one at a time and transpose hid inside the menu. Collapsed tracks removed even those small faders.

## Decision

Add one progressively disclosed property row to the existing selection surface:

1. **Properties** is visible only for track selection and stays open as the selection changes.
2. Level, pan, and transpose are the first fields because they are high-frequency, canonical track facts with immediate audible consequences.
3. A single track shows exact values. Multiple tracks show **Mixed** before an ambiguous field is touched and label the editing mode **Absolute values**.
4. Moving a mixed control intentionally sets every selected track to the same value. Reset affects only level, pan, and transpose—not effects, automation, routing, or clips.
5. Existing automation is not hidden: `auto` marks the static level/pan control and explains that the curve still owns playback.
6. Pointer/focus begins one history transaction, continuous fader events coalesce, and one Undo restores every selected track's distinct prior value.

The row does not try to become a complete inspector. Clip, note, device, automation, timing, and metadata properties need their own selection contracts rather than a generic key/value form.

## Changes

- Added a focused `TrackProperties` component instead of growing selection-action branching further.
- Added mixed-value derivation, absolute multi-edit semantics, accessible value text, dB/pan readouts, transpose entry, automation disclosure, and scoped reset.
- Added live multi-track value application without forcing one history entry per range-input event.
- Kept the existing action row and blank/clip contexts unchanged behind one disclosure control.

## Evidence

- `pnpm test` — 32 files / 363 tests passed. The selection workflow proves disclosure, mixed-value semantics, edit-gesture ownership, level/pan/transpose dispatch, and scoped reset alongside the prior blank and clip paths.
- `pnpm typecheck` — strict TypeScript check passed.
- `pnpm build` — production frontend build passed; existing Tauri dynamic-import and bundle-size warnings remain.
- Live 1024×768 app viewport — the expanded row is 44 px tall; level, pan, transpose, and Reset remain inside the viewport; document and selection `scrollWidth === clientWidth`.
- Live canonical-state workflow — level `1 → 0.75` and pan `C → L40` update both inspector and track-header controls; two tracks at `1.0` and `0.5` show Mixed, one gesture sets both to `0.8`, and one Undo restores `1.0`/`0.5`.

## Honest remainder

- Clip position/length and note/device properties remain scattered; those are the next inspector contexts, not more fields for this track row.
- Automated fields disclose their state but do not yet offer a one-gesture jump to the owning curve from this row.
- Multi-edit is absolute only. Relative gain/pan offsets need an explicit modifier and visible gesture feedback before implementation.
- The long track menu remains an alternate route and still needs hierarchy work; moving a command is not evidence enough to delete its established route.
- The properties-open state is session-local UI state, not persisted across application restart.
