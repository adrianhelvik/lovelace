# Lovelace DAW — Sprint 318: Drum-view discovery on the track header

Discovery surface for sprint 317's `track.drum_view` flag — users can mark a
track as drum-view-by-default without opening a clip, and at-a-glance read
which tracks are drum tracks.

## Behaviour

- The TrackHeader context menu (right-click anywhere on the header) gains
  a "Use drum view (GM kit labels)" / "Use plain piano roll" entry, sitting
  next to the existing Lock / Solo-defeat / FX-bypass toggles. Multi-track
  selection: "Drum view for N tracks" / "Plain piano roll for N tracks".
- Drum tracks render with a 🥁 badge in the track header (right after the
  trackNumber, before the name), but only when the track *doesn't* already
  carry a custom `track.icon` — a user-set icon wins. Clicking the 🥁
  toggles drum view back off (symmetry with the context-menu entry).
- Flipping the flag this way is undo-able (`patchTracks` already starts a
  history transaction).

## Why minimal

Sprint 317 shipped the actual drum view (kit-lane labels in the piano roll
plus auto-step / auto-scroll). The flag was set-able only by opening a clip
and clicking the "Drum" chip-button in the piano roll header. That's
discoverable iff you already know the feature exists. This sprint adds two
on-track surfaces — a menu entry and a badge — so the flag's reachable from
the arrangement, which is where users live most of the time.

## Implementation

- `daw/src/components/TrackHeader.tsx`:
  - New `onToggleDrumView: () => void` prop.
  - Context-menu entry sitting next to `onToggleLock` / `onToggleSoloDefeat`.
  - 🥁 badge — `<Show when={props.track.drum_view && !(track.icon?.length)}>`.
    Click stops propagation and calls `props.onToggleDrumView()`.
- `daw/src/components/Arrangement.tsx`:
  - New `onToggleDrumView: (trackId) => void` prop.
  - Forwarded down to `TrackHeader`.
- `daw/src/App.tsx`:
  - `onToggleDrumView={(trackId) => { … patchTracks(targetTrackIds(trackId),
    () => ({ drum_view: next })); }}` — mirrors `onToggleFxBypass` /
    `onToggleSoloDefeat`. Composes with multi-selection through
    `targetTrackIds`.

No backend or schema changes — the field landed in sprint 317. Existing
`track_drum_view_round_trips_and_defaults_false` covers the persistence
contract; `drum_view_does_not_affect_emit` covers the emit-stability one.

## Not done / follow-ups

- The 🥁 badge yields to a user-set track icon. We could compose them (e.g.
  `🥁ⓘ` overlay or a small dot on a corner) but stacking icons gets noisy.
  Leaving the icon as a single canonical slot keeps the header tidy.
- No auto-set on track-name heuristics (e.g. "kick" / "drums" → drum_view
  on). Decided against: a creating user with a "kicks" guitar track would
  curse us. Keep it explicit.
- No equivalent surface in the mixer strip. Mixer rows are denser; the
  context menu on the track header is the more natural place.
