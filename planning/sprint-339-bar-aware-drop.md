# Lovelace DAW — Sprint 339: Bar-aware OS file drop for .mid

Sprint 338 added .mid drop with imported clips anchored at bar 0. The
deferred note: "Bar-aware drop could offset each clip's `start_bars`
by `(drop_x / pixels_per_beat) / beats_per_bar`." This is that sprint.

## Behaviour

- Drop a .mid file over the **arrangement scroll area** → every
  imported clip's `start_bars` is offset by the bar under the cursor.
  Drop outside the arrangement (e.g. on the header, sidebar, or mixer)
  → anchor at bar 0, same as sprint 338.
- The drop bar **snaps to the current arrangement snap grid** (the
  Snap selector value). With snap off, the bar is `floor` of the raw
  beat. With snap = 1/2 bar, the drop rounds to the nearest half bar.
- The drop position respects the sticky track-header column — drops in
  the leftmost 200px (where the track headers sit) are treated as
  "outside" the timeline, so anchor at bar 0 rather than negative bars.
- Multi-clip MIDI files preserve their internal layout: clip A at
  `start_bars: 0` and clip B at `start_bars: 4` both shift by the same
  offset, keeping them 4 bars apart in the host session.

## Why position + scrollLeft, not elementFromPoint

The .wav-on-track-header drop in sprint 337 uses
`document.elementFromPoint` because a single drop is meant for a
single track. For .mid, the drop's *time* matters more than its
*track*: the imported tracks are appended below regardless of where
they were dropped vertically; only the horizontal cursor position
maps to a bar. So we read the scroll element's rect + scrollLeft
directly and do the arithmetic.

## Implementation

`daw/src/App.tsx`:
- `importMidiIntoSession(path, offsetBars = 0)` gained the offset
  parameter, applied to every imported clip's `start_bars`. The
  zero-default preserves the previous bar-0 behaviour for any caller
  that doesn't pass an offset.
- The OS drop listener now reads `event.payload.position` (already
  available in the Tauri payload), divides by `devicePixelRatio`,
  and — when the drop falls inside the arrangement scroll element's
  rect, past the sticky track-header gutter — computes:
  ```
  xInScroll = dropX - rect.left + scrollLeft - TRACK_HEADER_WIDTH
  beat = max(0, xInScroll / pixelsPerBeat())
  rawBar = beat / beatsPerBar()
  dropBar = snap > 0 ? round(rawBar / snap) * snap : floor(rawBar)
  ```
  `dropBar` is then passed to `importMidiIntoSession`.

No backend / schema changes. Reuses the existing `clipSnapBars()` /
`pixelsPerBeat()` / `beatsPerBar()` signals.

## Not done / follow-ups

- .wav drops still land bar-0 (the sample track's clip stays at
  `start_bars: 0`). Could be extended the same way, but a sample track
  typically takes the full clip span, so a non-zero start would
  immediately offset its single C4 trigger off the bar — surprising.
  Skipped.
- A visual drop-target preview (a ghosted bar line at the snap-aware
  drop position while a file is over the window) would be Ableton-like.
  Would need a `tauri://drag-over` listener — Tauri 2 supports it but
  it's a separate gesture pass.
- The drop position is read from the *final* drop event. The user
  doesn't see the bar resolution until release. Tauri 2's drag-over
  could feed a live preview but again is more plumbing than payoff for
  this sprint.
