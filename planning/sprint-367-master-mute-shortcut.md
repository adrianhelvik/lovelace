# Lovelace DAW — Sprint 367: Master mute keyboard shortcut

Sprint 356 added master mute (M button on master strip + transport
pill from sprint 357), but there was no keyboard shortcut — every
mute/unmute required a click. The follow-up note flagged this; plain
M is taken (clip/track mute), Shift-M is taken (mixer overlay).

This sprint binds **⌘/Ctrl-Shift-M** to toggle `master_muted`. The
chord reads as "all the way silence the master" and doesn't collide
with the existing M family.

## Behaviour

- Pressing ⌘-Shift-M (macOS) or Ctrl-Shift-M (Windows/Linux) anywhere
  in the DAW (other than inside an editing surface) toggles
  `session.master_muted`. The master strip's M button + the
  transport bar's `muted` pill flip in sync.
- The shortcut is gated on `editingClipId() == null` so it doesn't
  fire while a clip is being renamed.

## Implementation

`daw/src/App.tsx`:
- New `else if (mod && e.shiftKey && (e.key === "m" || e.key === "M"))`
  branch in the global keydown handler, *before* the existing
  `Shift+M` and bare-`M` branches. `setSession` patches `master_muted`.

`daw/src/components/ShortcutsOverlay.tsx`:
- New row in the transport shortcuts section listing
  `⌘/Ctrl-Shift-M` → master output mute.

No backend / schema changes. ~10 LOC.

## Not done / follow-ups

- No keyboard shortcut for master FX bypass (sprint 346) yet —
  another "global bus toggle". Could land alongside.
- The shortcut doesn't show a toast / visual flash on toggle; the
  M button + transport pill light up but a quick flash would
  reinforce that the shortcut fired.
