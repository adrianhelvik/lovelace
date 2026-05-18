# Lovelace DAW — Sprint 360: Master pan in transport bar

Sprint 359 added master pan but it lived only on the master strip
inside the mixer overlay. From the arrangement / piano roll, the
mixer is hidden by default — the user couldn't shift the bus balance
without first opening the mixer. The follow-up note flagged this.

This sprint mirrors master pan in the transport bar (right side, next
to the existing master volume slider). The widget is compact (w-16
slider + 3-char readout) and reuses the same gestures as the master
strip's pan (double-click / right-click to centre).

## Behaviour

- New `Pan` label + slider + `L42 / C / R37` readout in the transport
  bar's right-side meter / volume group, immediately after the master
  volume strip.
- Dims to `opacity-40` while `master_muted` is on (consistent with
  the volume slider's mute treatment from sprint 357).
- Same UX as the master strip's pan: drag to set, double-click /
  right-click to centre.

## Implementation

`daw/src/components/TransportBar.tsx`:
- Two new props: `masterPan: number`, `onChangeMasterPan: (pan) =>
  void`.
- New flex `<div>` rendered between the existing volume strip and
  the play-state separator.

`daw/src/App.tsx`:
- Wires the two props at the TransportBar call site (same setSession
  patch shape as the Mixer's wire from sprint 359).

No backend / schema changes.

## Not done / follow-ups

- The transport bar is getting busy on the right side (meter, volume
  strip, pan strip, muted pill, play-state pill). Mobile / narrow
  windows might wrap badly; the widgets don't have a "collapse to
  icons when narrow" behaviour yet.
- Master pan automation is still not exposed — same blocker as
  master volume automation (PL-000019 for the volume side; pan
  curve evaluation might work differently but hasn't been verified).
