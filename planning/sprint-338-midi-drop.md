# Lovelace DAW — Sprint 338: Drop .mid files from the OS

Sprint 334 added .wav drop handling; sprint 337 made it target-aware.
This sprint extends the OS file-drop pipeline to .mid / .midi files,
merging the imported tracks into the current session (instead of
clobbering it, which is what the existing `Open project` flow does
when a user picks a .mid).

## Behaviour

- Dragging a .mid / .midi file from Finder / Explorer / desktop onto
  the window merges its tracks into the current session.
- The imported tracks are appended (current tracks stay in place;
  imported ones land below). Each imported clip and track gets fresh
  ids so they don't collide with the host session.
- Folder relationships (`group_id`) inside the imported file are
  preserved via an old-id → new-id remap.
- The imported file's BPM / time signature are **ignored** — the
  dropped tracks join the host project's tempo grid. This is the
  least-surprising default; a mid-session BPM swap on drop would be
  user-hostile.
- Mixed multi-file drops handle .mid files first, then .wav. So a
  drop of "kick.wav + drumloop.mid" lands both, MIDI first.
- `import_midi` errors are caught and surfaced via the existing
  bounce-status toast.

## Why merge, not replace

The existing "Open project (or import a .mid file)" picker (sprint 21)
replaces the whole session with the imported one. That's correct when
the user types `⌘O` and chose to open a file — but a drag-and-drop is
"add this here", not "throw away what I have and load this". DAWs
universally treat drag-imports as merges.

## Implementation

`daw/src/App.tsx`:
- New `importMidiIntoSession(path)` helper:
  - lazy-imports `invoke` from `@tauri-apps/api/core` (same pattern as
    the listen import — keeps the bundle Tauri-clean).
  - calls the existing `import_midi` Tauri command, catches errors,
    surfaces a toast.
  - renumbers track / clip ids using `nextId` against the current
    session's id pool.
  - re-maps each track's `group_id` through an old→new id table so
    folder structure survives.
  - appends the renumbered tracks to `session.tracks`.
- The OS file-drop listener (sprint 334) gained a `.midi?$` filter that
  runs the MIDI imports before the .wav handling. Sequential await for
  the same `nextId` race reason.

`daw/src/components/ShortcutsOverlay.tsx`:
- Updated the existing "drop .wav from OS" line to mention target-aware
  replace (sprint 337).
- New "drop .mid from OS" line describing the merge behaviour.

No backend / schema / Rust changes — the existing `import_midi` Tauri
command does the heavy lifting.

## Not done / follow-ups

- Drop position isn't respected for MIDI either. The imported tracks
  land below the existing ones; clips inside them start where the .mid
  said they did (anchored at bar 0). A bar-aware drop could offset
  each clip's `start_bars` by `(drop_x / pixels_per_beat) /
  beats_per_bar`.
- BPM / time-signature mismatch is silently swept under the host
  session's tempo. A future sprint could warn ("This MIDI is at 90 BPM;
  your project is at 120. Import anyway?") and offer a stretch toggle.
- `.lace` drop isn't handled — it'd be a session-replace, which is the
  hostile default discussed above. Could add as an explicit prompt.
