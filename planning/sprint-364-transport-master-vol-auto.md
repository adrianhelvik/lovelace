# Lovelace DAW — Sprint 364: Transport bar master volume auto cue

Sprint 362 added master volume automation. The master-strip slider
dims and the readout flips to `auto` when a curve is active — but the
*transport bar*'s mirrored master volume slider was left ignorant of
the curve. The user dragging the transport slider while a curve was
active would silently override the static value (only — the curve
still won), with no visible cue.

This sprint mirrors the master strip's cohesion patterns onto the
transport bar: when `master_automation.volume` has ≥2 breakpoints,
the transport master-volume strip dims to `opacity-40`, the readout
shows `auto` in accent-bright, and the tooltip explains how to edit
the curve.

## Implementation

`daw/src/components/TransportBar.tsx`:
- New prop `masterVolumeAutomated: boolean`.
- The transport's master-volume `<div>` gets the automated state
  folded into its existing `classList`/`title`/readout (which
  already branches on `masterMuted` from sprint 357).

`daw/src/App.tsx`:
- Wires `masterVolumeAutomated={(session()?.master_automation?.volume?.length
  ?? 0) >= 2}` at the TransportBar call site.

No backend / schema changes. ~10 LOC.

## Not done / follow-ups

- The master pan slider in the transport bar similarly doesn't yet
  reflect pan automation (master pan automation isn't a thing yet
  either; same blocker as before).
- Could grow the transport bar's master cluster a small "open
  automation panel" button when automation is active (currently
  the only way is to find the ⌇ button on the master strip).
