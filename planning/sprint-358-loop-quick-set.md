# Lovelace DAW — Sprint 358: Loop region quick-set buttons

The loop region had rich controls (⟨⟩ ÷2 ×2 ⌖ ✕) — but they only
appeared *after* a loop already existed, set by dragging on the ruler.
Without a loop, the only way to start one was a ruler-drag. Common
quick-listen workflows ("just loop this bar over and over" or "loop
the whole song while I tweak") had no one-click affordance.

This sprint adds two always-visible quick-set chips next to the Loop
button:

- **Bar** — sets the loop to the playhead's current bar (1 bar wide,
  starting at the rounded-down playhead position).
- **Song** — sets the loop to span the entire session
  (`[0, totalBeats]`).

Both replace any existing loop region; the chips work whether or not a
loop already exists. They live in the existing transport-bar Loop
group, styled like the other small mono chips.

## Implementation

`daw/src/components/TransportBar.tsx`:
- Two new chip buttons rendered in an IIFE just before the existing
  `<Show when={props.loopRegion != null}>` block.
- Bar: `Math.floor(positionBeats / beatsPerBar) * beatsPerBar →
  startBeat`, end is `+ beatsPerBar`.
- Song: `[0, totalBeats]` (guarded against `totalBeats === 0`).
- No new props — both `positionBeats` and `totalBeats` were already
  passed through.

No backend / schema changes. ~25 LOC.

## Not done / follow-ups

- A "selection" quick-set (loop spans the currently-selected clips)
  would be a natural addition. Needs hook into the clip-selection
  signal at the App layer.
- Keyboard shortcuts for the quick-sets (e.g. `Shift+B` for bar,
  `Shift+S` for song) could follow.
- The "Bar" chip uses 1 bar wide; a longer-bar option (2 / 4 / 8
  bars centered on the playhead) might be useful for tracking
  sketches.
