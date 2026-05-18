# Lovelace DAW — Sprint 357: Master mute indicator in transport bar

Sprint 356 added master mute with the M button + MUTED readout on the
master strip — but the master strip lives inside the mixer overlay.
With the mixer closed (the default arrangement view), an enabled mute
gave no visible cue and you'd hear silence with no obvious cause. The
follow-up note flagged this.

This sprint surfaces a small clickable `muted` pill in the transport
bar that's always-on-screen during playback work. The pill also acts
as a one-click un-mute so the user can recover from any view.

## Behaviour

- When `session.master_muted === true`, the transport bar (top right,
  next to the meter / master fader area) renders a red `muted` pill:
  `bg-red-700/60 text-red-100`.
- Clicking the pill toggles the mute back off (calls
  `onToggleMasterMute`).
- The transport-bar's master volume slider/readout dim to
  `opacity-40` while muted — visual cohesion with the master-strip
  treatment.
- When the mute is off, the pill is hidden entirely (no clutter when
  things are normal).

## Implementation

`daw/src/components/TransportBar.tsx`:
- Two new props: `masterMuted: boolean`, `onToggleMasterMute: () =>
  void`.
- `<Show when={props.masterMuted}>` block renders the pill inside the
  existing right-side flex group.
- The existing master volume slider/readout div gets
  `classList={{ "opacity-40": masterMuted }}` and a tooltip swap.

`daw/src/App.tsx`:
- Wires `masterMuted` from `session()?.master_muted` and
  `onToggleMasterMute` as a small setSession patch (same shape as
  the Mixer's wire from sprint 356).

No backend / schema changes. ~25 LOC.

## Not done / follow-ups

- A keyboard shortcut to toggle master mute is still open. `M` is
  context-sensitive (clips/tracks); `Shift-M` toggles the mixer.
  A free chord like `Alt+0` or `Cmd+0` (mnemonic: "zero output")
  could land later.
- The pill doesn't animate — it just appears / disappears. A subtle
  pulse would draw the eye on toggle, but might be visual noise
  during long muted sessions.
