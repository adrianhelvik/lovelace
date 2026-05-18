# Lovelace DAW — Sprint 344: Mixer strip automation parity

The mixer's per-track strip lagged behind the track header on
automation cues. The header gained an `⌇M` automation-density chip
(sprint 341) and a right-click "jump to a curve" submenu (sprint 343),
but the mixer strip still had:

- A bare `fx N` badge with no automation count and no right-click
  affordance.
- A pan slider that did *not* dim when a pan automation curve was
  overriding it — even though the volume fader in the same strip
  already had that "auto-dim" cue.

This sprint brings the mixer strip up to the track header's level on
both fronts, so glancing across the mixer makes automation density
legible and right-click on any fx badge takes you straight to a curve.

## Behaviour

- The strip's `fx N` button now renders `fx N ⌇M` when the chain has
  M automated params (≥2-breakpoint curves). The `⌇M` is accent-tinted
  so it pops against the slot count.
- Right-clicking the same button opens a context menu listing every
  automated FX param on that track, with `Show / Hide {effect} ·
  {param}` toggles. Last entry is `Open effect rack…` so the gesture
  is never a dead-end. Same shape as the track-header chip's
  right-click (sprint 343) and the master strip's (sprint 342).
- The pan slider in the strip now matches the volume fader's
  `opacity-40` treatment when pan automation is active, and the
  pan readout below switches from `L/C/R` to `auto` and turns
  accent-tinted. Tooltip changes to "automated — edit the curve on
  the lane".

## Implementation

`daw/src/components/Mixer.tsx`:
- Two new derived signals inside the per-track strip render:
  `fxAutomationCount()` (mirrors the track-header reducer from sprint
  341) and `panAutomated()` (mirrors the header's same check).
- New `onContextMenu` on the `fx N` button — copy of the sprint-343
  handler, but reads from `track().automation_view` and calls a new
  `props.onSetTrackAutomationView(trackId, key)` callback.
- Pan slider: `classList={{ "opacity-40": panAutomated() }}`, title
  and readout switch on the same flag.
- New prop `onSetTrackAutomationView: (trackId, key) => void`.

`daw/src/App.tsx`:
- Passes `onSetTrackAutomationView={handleSetAutomationView}` to the
  Mixer (the same handler already wired through to the track header).

No backend / schema changes. `track.automation_view` already lives on
the Track type.

## Not done / follow-ups

- The strip's volume readout shows `auto` when automated (already
  there pre-sprint) but doesn't carry the `⌇` glyph — could swap
  to `⌇` for symbol consistency with the FX badges.
- The mixer strip's master-volume side of the master strip still
  has no automation badge or treatment — but master volume isn't
  automatable yet anyway. Once that lands, the same cues apply.
- The track-header context menu still duplicates the "Show … FX param
  automation" entries; consider de-duplicating now that every fx
  surface has the right-click submenu directly. Same de-dup
  opportunity noted in sprint 343.
