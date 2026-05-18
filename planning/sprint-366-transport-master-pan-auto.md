# Lovelace DAW — Sprint 366: Transport bar master pan auto cue

Sprint 364 mirrored master volume's auto cue in the transport bar.
Sprint 365 added master pan automation. This sprint closes the
cohesion gap: the transport bar's master pan slider now dims and
flips its readout to `auto` when a master pan curve is active.

## Implementation

`daw/src/components/TransportBar.tsx`:
- New prop `masterPanAutomated: boolean`.
- Existing master pan `<div>` adds the automated state to its
  `classList`/`title`/readout (same shape sprint 364 used for
  master volume).

`daw/src/App.tsx`:
- Wires the prop from `session()?.master_automation?.pan?.length`.

No backend / schema changes.

## Not done / follow-ups

- The auto cues for volume and pan now match across master strip
  and transport bar. The remaining cohesion gap is that the
  audio-runtime side of pan automation (PL-000021) is still a
  silent no-op — the cue says "auto" but the bounce doesn't yet
  hear the curve.
