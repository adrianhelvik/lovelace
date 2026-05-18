# Lovelace DAW — Sprint 337: Target-aware OS file drop

Sprint 334 wired up Tauri 2's `tauri://drag-drop` event to append a
sample track per dropped .wav. The deferral note said: "No target-aware
drop (drop on a track header → replace sample). Discussed above. A
future sprint could compute the target via `document.elementFromPoint`."
This is that sprint.

## Behaviour

- **Drop a single .wav on a sample-instrument track header** → replaces
  that track's source file. The track keeps its position, clips, FX
  rack, automation, mute / solo state, and any custom name. Only the
  `instrument` string (`file("…") -> adsr(…)`) is rewritten. Generic
  `track N` names update to the new file's basename (same logic as
  sprint 311 and "Replace sample…" menu).
- **Drop on a non-sample track header** → falls back to appending a
  new sample track (we don't overwrite a synth track silently).
- **Drop in empty arrangement space** → appends a new sample track
  (sprint 334 behaviour).
- **Multi-file drops** → the first file goes to the target (if any);
  the rest always append. Predictable enough: "this file" plus "these
  others".

## Why elementFromPoint, not Tauri-side hit-testing

Tauri's drop event includes a `position` (physical pixels). Mapping
that to a SolidJS component requires walking the DOM. Two approaches:

1. **A registry of `{ rect, trackId }` updated by every `TrackHeader`
   on mount / resize / scroll.** Robust but plumbing-heavy.
2. **`document.elementFromPoint(x / dpr, y / dpr)` + `closest('[data-track-id]')`.**
   One DOM lookup at drop time, no plumbing.

Option 2 lives. The cost (one `elementFromPoint` call per drop) is
negligible; the cost of maintaining a rect registry across every
window resize / scroll / track height change is not. `data-track-id`
on the TrackHeader root is the only added surface.

## Implementation

`daw/src/components/TrackHeader.tsx`:
- New `data-track-id={props.track.id}` attribute on the root `<div>`,
  with a comment pointing at sprints 334 and 337.

`daw/src/App.tsx`:
- Extracted the replace-track-instrument body of
  `handleLoadSampleAsInstrument` into a new `replaceTrackSample(trackId,
  path)` helper. The picker-based handler now delegates to it.
- The OS file-drop listener (sprint 334) reads `event.payload.position`,
  divides by `window.devicePixelRatio`, calls `document.elementFromPoint`,
  walks up to `[data-track-id]`, and checks whether the resolved track's
  instrument starts with `file(` — same heuristic the
  "Replace sample…" menu uses. If yes, the first dropped WAV replaces;
  the rest always append. Sequential await preserved.

No backend / schema changes.

## Not done / follow-ups

- The drop visual on the track header is the existing per-track
  drag-over outline (sprint 127) — it lights up for our internal
  MIME types but not for OS file drags (Tauri's drag-enter event isn't
  routed to the WebView's element-level dragenter). A full visual
  preview during the drag would need a window-level overlay subscribed
  to `tauri://drag-enter` + `tauri://drag-leave`.
- No "drop on the arrangement timeline area at bar X → insert sample at
  bar X" yet. Today the file lands at bar 0 (a fresh clip's default
  start). Bar-aware drop is a meaningful follow-up: hit-test the lane
  scroll container, derive the start_bar from the drop X, set the new
  clip's start_bars.
- Non-WAV files dropped on a sample track silently no-op. A small toast
  ("only .wav files are supported") would help discoverability.
