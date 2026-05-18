# Lovelace DAW — Sprint 334: Drop .wav files from the OS

The DAW could already pick a sample file via the OS dialog ("Load
sample…" / "Add sample track…" — sprints 309 / 312). What it couldn't
do is accept a drag-and-drop from the Finder / Explorer / desktop —
the canonical "drop a sample here" gesture every other DAW provides.
Tauri 2 ships a built-in drag-drop event that exposes the absolute
path of dropped files; this sprint wires it up.

## Behaviour

- Dragging one or more `.wav` files from the OS file manager onto any
  part of the DAW window adds a new sample-instrument track per file.
- Each track is named after the file's basename (without extension),
  with a single C4 trigger pre-placed for the WAV's natural duration —
  same path the "Add sample track…" picker uses. Each drop becomes its
  own track.
- Non-WAV files are ignored. We don't have a useful action for `.mid` /
  `.aif` / `.flac` files yet, so silently dropping them prevents
  surprising "what just happened?" toast spam.
- Outside Tauri (e.g. running in a dev browser for smoke tests) the
  listen call throws; we catch and skip the OS integration. The dialog-
  based "Add sample track…" still works.

## Why not target-aware drop

A "drop on this track header → replace its sample" gesture would be
nicer. Tauri 2's drag-drop event provides a `position` (physical
pixels), but mapping that back to a SolidJS track header element
requires walking the DOM. For one sprint, an "append a track per file"
default is the safer behaviour: the existing sample track stays intact,
and the dropped file is one undo away from being removed if the user
didn't want a new track.

## Implementation

`daw/src/App.tsx`:

- Extracted `addSampleTrackFromPath(path)` from `handleAddSampleTrack`,
  preserving the exact existing logic (file expression build,
  duration→bars+notes, history transaction, peaks fetch). The dialog-
  based handler now just picks the file and delegates.
- New `onMount` that lazy-imports `@tauri-apps/api/event` (so the bundle
  doesn't carry it when running outside Tauri), subscribes to
  `tauri://drag-drop`, and calls `addSampleTrackFromPath` for each
  dropped `.wav`. Sequentially awaited — each `setSession` reads the
  previous state, so a `Promise.all` would race on `nextId()` and produce
  duplicate ids.
- `try / catch` around the `listen` call so the dev browser smoke test
  doesn't crash on the missing IPC bridge.

`daw/src/components/ShortcutsOverlay.tsx`:
- One new line in the "Browser & library" section.

No Rust / schema changes — Tauri 2's drag-drop is on by default. The
existing `read_wav_duration` Tauri command is reused for the duration
hint.

## Not done / follow-ups

- No target-aware drop (drop on a track header → replace sample).
  Discussed above. A future sprint could compute the target via
  `document.elementFromPoint(position.x, position.y)`.
- No `.mid` import on drop. Easy to add later — the existing MIDI
  import path takes a session and merges; we'd build a one-track
  Session per dropped file and union into the current.
- No drag visual feedback on the window during the drag-enter / over
  phases. Could be added with a full-window overlay tinted accent
  while `tauri://drag-enter` is active. Current behaviour: drop just
  works without a hover indicator.
- Drop position is not respected — every file becomes a fresh track
  at the bottom of the list, regardless of where it was released.
  Same trade-off as the discussion above.
