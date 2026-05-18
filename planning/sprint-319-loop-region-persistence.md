# Lovelace DAW — Sprint 319: Loop region persistence

Sprint 15 deliberately kept the loop bracket as transport-only state — a
re-opened project always landed without a loop. This sprint folds the bracket
into the `.lvld` project file so the loop survives a save/reload.

## Behaviour

- The session schema gains an optional `loop_region: { start_beats,
  end_beats, enabled }`. Absent (or absent on an older project file) means
  no loop on load, identical to today.
- On every project load (`New`, `Open…`, `Open Recent`, startup re-open),
  the loop is restored from the session: a non-empty region is pushed to
  the transport and toggled to match the saved `enabled` flag; an absent
  region clears any leftover transport state.
- On every save (`Cmd-S` / `Cmd-Shift-S` / autosave), the transport's
  current loop bracket is snapshotted into the session being written.
  The snapshot is a no-op when nothing about the loop changed (no
  spurious file churn on autosave).
- A disabled-but-set region round-trips: dimming the loop with the `Loop`
  transport-bar button keeps the bracket around for re-enable, even
  across reloads.
- The emitter still ignores the loop region — it's a playback / UX cue,
  not part of the audible song. `to_lace` output is byte-identical
  whether or not `loop_region` is set.

## Why a snapshot at save time, not two-way binding

A naive auto-mirror (transport ↔ session via `createEffect`) would either
(a) flood the undo history with one entry per drag tick or (b) pollute
`isDirty` when the user merely dragged the loop. Both are wrong: the loop
is transport UX, not project content.

Snapshotting at save time means:
- Undo stays clean (loop changes don't enter the history).
- `isDirty` stays clean (you can drag the loop without "modifying" the
  project). The trade-off: a saved project's loop survives reload, but
  the dirty indicator won't tell you "your loop is now different from
  what's on disk". This is the right trade — the loop is a play cursor,
  not project state.

## Implementation

- `daw/src-tauri/src/session.rs`: `LoopRegion { start_beats, end_beats,
  enabled }` (`Default`, `Copy`, `PartialEq`) and `Session.loop_region:
  Option<LoopRegion>` (`#[serde(default)]` for forward-compat with older
  project files).
- All Session struct-literal sites in `{session,midi,project,lace_import}.rs`
  pinned with `loop_region: None,` after the existing `master_effects` line.
- `daw/src-tauri/src/project.rs`:
  `session_loop_region_round_trips_and_defaults_none` covers (a) an
  enabled region persists, (b) a disabled-but-set region persists, and
  (c) a pre-field project file deserializes with the loop absent.
- `daw/src/types.ts`: matching `LoopRegion` interface plus the `Session`
  field.
- `daw/src/App.tsx`:
  - `restoreLoopFromSession(session)` — pushes a saved region to the
    transport (or clears it). `setLoopRegion` always enables the loop
    by design, so we follow up with `toggleLoop` when the saved flag
    was disabled.
  - `sessionWithLoopRegion(session)` — folds the transport's current
    bracket into a session snapshot for saving. No-op when nothing
    changed (so autosave doesn't write identical bytes).
  - `onMount` (auto-reopen), `handleNew`, `handleOpen`, `handleOpenRecent`
    all call `restoreLoopFromSession`. `handleSave`, `handleSaveAs`, the
    autosave interval all call `sessionWithLoopRegion`.

## Not done / follow-ups

- The transport doesn't itself know about the persisted region. If
  someone calls `transport.setLoopRegion(…)` from outside App.tsx, the
  saved project won't see the change until the next `handleSave`. In
  practice every call goes through App.tsx, so this is fine, but it
  means the dirty indicator won't reflect mid-session loop changes (see
  trade-off above — that's intentional).
- No surfaced "Save loop with project" toggle. The loop persistence is
  always-on. If users develop muscle memory for "ephemeral loop" they
  can clear before saving.
