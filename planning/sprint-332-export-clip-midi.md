# Lovelace DAW — Sprint 332: Per-clip "Export to MIDI…"

We had session-wide MIDI export via the header's `MIDI…` button (sprint
21-era), but no way to export a single clip. Ableton's "Export Clip as
MIDI" is the standard gesture — used for sharing a single phrase or
moving a riff between projects. This sprint adds the equivalent.

## Behaviour

- Right-click a clip → new **Export clip to MIDI…** entry sitting between
  "Send to a new track" and "Reset clip". Hidden in multi-selection (per-
  clip files only make sense one at a time; users wanting batch can use
  the existing whole-session export and post-process).
- Picks the OS save dialog with `export.mid` as the default filename
  (same dialog the session-wide export uses).
- The exported file contains just **this clip's notes**, anchored at
  bar 0, on a single MIDI track. BPM, time signature, and the host
  track's transpose/volume/pan are preserved.
- Track-level swing, FX, and master FX are stripped (they're audio-only
  effects, irrelevant to the MIDI file). `loop_region` is cleared too —
  the export captures notes, not playback state.

## Why a synthetic session, not a parallel API

The existing `export_midi` Tauri command takes a whole `Session`. Adding
a `clip_id` parameter would mean either:
(a) duplicating the export logic against a single clip, or
(b) plumbing per-clip filtering through the SMF writer.
Both are bigger than reusing the existing path. Building a small
clip-only `Session` in `handleExportClipMidi` lets us call the same
backend command with no Rust changes.

## Implementation

`daw/src/App.tsx`:

- New `handleExportClipMidi(clipId)`:
  - finds the clip + its source track
  - builds `isolated: Session` with one track (own channel-strip, but
    `muted: false`, `solo: false`, `group_id: undefined`, one clip
    re-anchored to `start_bars: 0`)
  - strips `master_effects` and `loop_region`
  - calls `exportMidi(isolated)`, surfaces a `bounceStatus` toast
- New clip-context-menu entry (`!multi`): "Export clip to MIDI…" with
  hint "→ .mid", placed after the "Send to a new track" row.

No backend, schema, or types changes.

## Not done / follow-ups

- No bulk per-clip export (each multi-selected clip → its own .mid). A
  user wanting that today still has the whole-session export. Could be
  added later as a "Export N clips to a folder…" item.
- The exported MIDI preserves the clip's tempo and time signature from
  the session but the clip's start_bars is re-anchored. If a user uses
  the MIDI in a different project they'll want it to align to bar 0;
  this is the right default.
- The export-status toast reuses `bounceStatus` rather than a dedicated
  midi-status signal. Cheap and good enough — the toast either says
  "exporting…", "exported foo.mid", or an error.
