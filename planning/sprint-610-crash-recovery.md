# Sprint 610 — The sketch survives the process

## The pain

Lovelace autosaved only after a project had a path. That made the shortest first-loop workflow the least protected one: an untitled idea could disappear in a crash before the composer ever thought about naming a file. Unapplied Source text was even more fragile; closing its workspace explicitly discarded it after a warning, so changing panels was coupled to deleting a draft.

## Decision

Treat recovery as a separate, temporary fact rather than a hidden replacement for Save:

1. Any dirty Session or unapplied Source draft schedules a recovery point after a 750 ms quiet window. Hiding or unloading the window asks the writer to flush the newest desired state immediately.
2. Native storage alternates two JSON slots in the application config directory. Each update writes a temporary file, flushes its contents, renames it over the older slot, and syncs the directory on Unix. The previous valid slot remains intact until the new one is published.
3. Startup reads both slots and chooses the highest valid sequence. A truncated newest slot falls back to the previous valid checkpoint; an interrupted temporary file is ignored. Discard publishes a tiny clear marker before deletion so a crash halfway through clearing cannot resurrect an old slot.
4. Recovery owns startup priority. The app does not expose an editable blank project or silently reopen a recent file while recovery lookup is unresolved.
5. The startup dialog shows project identity, recovery time, track/clip/note counts, and whether an unapplied Source draft is included. **Recover work** is focused; **Discard recovery** is explicit; Escape and backdrop clicks do nothing.
6. Recover restores the Session as visibly unsaved and reopens Source when a draft exists. The last explicitly saved project is not overwritten until the user deliberately saves.
7. Saving clears recovery only when there is no unapplied Source draft. New/Open/Demo clear the abandoned recovery after the user confirms discarding all unsaved work.
8. Closing Source now changes workspace layout only. Its unapplied text remains available when Source reopens and is included in recovery.

The browser shell mirrors the interaction contract in localStorage for restart testing. The desktop durability guarantee comes from the native alternating files, not localStorage.

## Composer path

Compose or type → continue working without naming a project → process stops → reopen Lovelace → inspect one clear recovery summary → **Recover work** → continue from the newest valid checkpoint with the dirty state still visible.

Discard is one secondary action and returns to normal recent/blank startup. Recovery never silently changes the explicit project file.

## Evidence

- Native fault tests write three checkpoints and retain the newest two; corrupt the newest slot and load the prior one; leave a partial temporary write while loading the valid published snapshot; and interrupt Discard after its clear marker so old slots stay hidden until genuinely new work is published.
- Frontend writer tests prove burst coalescing and serialize Clear after an already-started write so a slow old snapshot cannot reappear after deletion.
- Recovery-store tests prove browser round trip, explicit clear, and malformed-data rejection.
- History evidence proves a recovered Session is dirty with no manufactured blank undo step and becomes clean only after `markSaved`.
- Source-workspace interaction proves an invalid draft survives close/reopen and remains reported to recovery ownership.
- Startup-dialog interaction proves content summary, primary focus, explicit discard, and no Escape dismissal.
- Live 1280×800 restart exercise creates an untitled one-track sketch, waits for the snapshot, opens a fresh tab, verifies the focused Recover/Discard decision, restores the track as unsaved, then separately verifies Discard removes the snapshot and returns to a clean blank state. Both states have zero page overflow.
- [`crash-recovery-flow.strok`](use-case-mapping/crash-recovery-flow.strok) records the alternating-slot and explicit-decision contract; it renders cleanly at 1×/2× and passes Strøk audit.

## Honest remainder

- The newest 750 ms quiet window can be lost in a hard process kill; the previous published checkpoint remains valid.
- Sprint 611 adds a bounded valid-WAV journal for in-flight microphone audio, exact-track recovery, corrupt-audio fallback, and orphan pruning; see [`sprint-611-crash-safe-recording.md`](sprint-611-crash-safe-recording.md). A hard kill can still lose the newest roughly two-second interval.
- MIDI and automation gestures become recoverable once committed to the Session; samples held only inside an unfinished live gesture are not journaled.
- A real packaged forced-kill test should verify the native config path and restore dialog across supported operating systems. The repository currently proves native file fault behavior and the complete browser-shell restart interaction compositionally.
- Recovery has two rotating checkpoints, not a user-facing version browser. Explicit project versioning remains separate product work.
