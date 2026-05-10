# Lovelace DAW — Sprint 19: Clip name & clip mute

Two per-clip properties.

## Behaviour

- **Clip name** — each clip can have a display name (shown on the clip in the
  arrangement, replacing the default "N notes"). Edited via an inline field in
  the piano-roll header ("Piano Roll · `<name>`"). Persisted in the project;
  purely metadata — it doesn't affect the emitted `.lace`.
- **Clip mute** — an `M` badge in the clip's top-right corner (always shown when
  the clip is muted, on hover otherwise) toggles mute. A muted clip dims and its
  notes are skipped on playback/bounce — the emitter leaves a rest for its span
  (via the existing gap-rest logic). Its own undo step.

## Implementation

- `daw/src-tauri/src/session.rs`: `Clip.name: Option<String>` and `Clip.muted:
  bool` (both `#[serde(default)]`). `track_pattern_body` skips a muted clip when
  flattening notes. Tests: muted-clip-becomes-rest (still renders), name is
  metadata only + serde round-trip.
- `daw/src/types.ts`: `Clip.name?` / `Clip.muted?`.
- `daw/src/components/Clip.tsx`: label = name ?? "N notes"; `opacity-45` when
  muted; the `M` toggle button (stops pointer/dblclick propagation so it doesn't
  drag or open the piano roll).
- `daw/src/components/PianoRoll.tsx`: an `InlineEdit` for the clip name in the
  header.
- `daw/src/App.tsx`, `Arrangement.tsx`, `TrackLane.tsx`: `handleToggleClipMute`
  (transactional) + `onToggleClipMute` prop threading.

## Not done / follow-ups

- No clip color override (clips inherit their track's colour).
- No right-click clip menu (rename/mute/duplicate/delete in one place).
- The clip-name field can't be cleared back to empty once set (same as track
  names — InlineEdit only commits non-empty values).
