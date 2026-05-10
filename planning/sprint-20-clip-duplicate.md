# Lovelace DAW — Sprint 20: Clip duplicate

`Cmd/Ctrl-D` duplicates the selected arrangement clip onto the same track,
placed right after the source. If that span overlaps another clip it is pushed
past it (the emitter rejects overlapping clips), so the result is always
renderable. The copy carries the source's notes, name and mute state, gets a
fresh id, and becomes the new selection (so repeated `Cmd-D` lays down a row).

## Implementation

- `daw/src/App.tsx`: `handleDuplicateClip(clipId)` (transactional); `Cmd/Ctrl-D`
  in the keydown handler, guarded so it only fires when a clip is selected and
  the piano roll isn't open.

## Not done / follow-ups

- No copy/paste across tracks or between projects (clipboard).
- No multi-clip selection / duplicate-many.
- The piano roll has no note-duplicate (`Cmd-D` there does nothing).
