# Lovelace DAW — Sprint 327: Refresh ShortcutsOverlay for sprints 320–326

Sprints 320–326 added piano-roll input behaviour and arrangement
navigation that wasn't documented in the keyboard-shortcuts overlay.
ShortcutsOverlay is the canonical "what does this DAW do" surface (`?`
from anywhere) — every undocumented feature is effectively invisible
until someone stumbles into it.

## Behaviour

- Arrangement section gains **middle-click + drag → pan**.
- Piano-roll section:
  - **Step + Drum toggles** rolled into one line ("Click cells to toggle
    fixed-length notes · GM kit-lane labels (auto-enables Step)").
  - New **drag in Step mode → paint along the path** (sprint 320).
  - New **middle-click + drag → pan** (sprint 325).
  - New **right-click piano-keys row → per-pitch menu** (sprint 322).
- The note-context-menu line now mentions **ratchet ×2…×8** (sprint 321).

Active-pitch keys-lane highlight (sprint 326) and loop-region
persistence (sprint 319) don't need entries — they're passive visual /
save-file behaviour, not user-triggered actions.

Track-icon picker (sprint 323) is already covered by the existing
"right-click header → Track context menu" entry.

## Implementation

`daw/src/components/ShortcutsOverlay.tsx`:
- Two new rows in the `Arrangement` section and `Piano roll` section
  for the middle-click pan.
- The Step entry merged with Drum view (the two are paired in practice).
- New paint and right-click-piano-keys rows in the Piano roll section.
- The right-click-note row gained the ratchet mention.

No backend / schema / types changes. Pure docs.

## Not done / follow-ups

- The "Tracks" section still doesn't mention 🥁 badge (sprint 318) or
  "Use drum view" context-menu entry. Adding them would crowd the section
  past the modal's height; they're discoverable via right-click already.
- Sample-track flows (sprints 309–314) aren't in the overlay — the
  context-menu / right-click + Add track menu items carry their own
  hover hints. Skipped to avoid overgrowth.
- Master FX rack (sprint 315) reachable via the Mixer's "FX" button on
  the master strip; deemed self-discoverable.
