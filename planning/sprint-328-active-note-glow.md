# Lovelace DAW — Sprint 328: Active-note glow in the piano-roll grid

Sprint 326 lit up the on-screen keys lane for pitches that are sounding,
matching every major DAW. The note rectangles on the grid still looked
identical between "playing" and "idle" — only the moving playhead line
crossed them. Most DAWs also brighten the active note itself (Ableton,
Bitwig, Logic). This sprint closes that small gap.

## Behaviour

- While the transport is playing and the playhead is inside the open
  clip's span, every non-muted note whose `[start, start+length)`
  contains the current beat brightens by ~50% (CSS `brightness-150`
  filter).
- The glow tracks the playhead frame-by-frame: each note lights up the
  moment its onset reaches the cursor and goes dark on its release.
- Muted notes never glow — they stay dimmed at the existing 35% opacity.
- Selection rings are unchanged; selection + playing compose (a selected
  active note shows both the bright outer ring and the inner brighten).

## Why brightness, not a glow ring

`ring` utilities cut off inside `overflow-hidden`, which is the wrapper
property that lets us draw the velocity-shaded gradient on top of the
note fill. A box-shadow glow would require either ripping out
`overflow-hidden` or duplicating the wrapper, both costly. A `filter:
brightness(1.5)` on the wrapper itself is one line and reads as "this
is active" without any layout side-effects.

## Implementation

`daw/src/components/PianoRoll.tsx`:

- Renamed the `playingPitches` memo to `playingNotes` and broadened it
  to return both the pitch set (for the keys-lane highlight from
  sprint 326) and an *index set* (for the grid glow). One walk over
  `props.clip.notes` per playhead tick covers both consumers.
- Exposed via two thin accessors `playingPitches()` and
  `playingIndices()` so the existing PianoKeys call doesn't churn.
- `<PianoNote …>` gets `playing={playingIndices().has(idx())}`.

`PianoNote`:
- New optional `playing?: boolean` prop.
- The wrapper's `classList` adds `"brightness-150"` when playing and not
  muted. Comment notes why ring/shadow weren't used.

No backend, schema, or types changes.

## Not done / follow-ups

- Looped-clip tiled copies of notes aren't highlighted — only the source
  notes inside `clip.notes`. The playhead's line already says "where am
  I" authoritatively across tiles. Same rationale as sprint 326.
- Ghost notes (from neighbouring clips) don't glow even if their pitches
  overlap. They live in a separate `ghostNotes` render pass that's
  intentionally dimmer than the clip; brightening them would dilute the
  "this is *your* clip" focus the ghost layer is meant to support.
- No fade-out on release. Same as the keys-lane highlight — most DAWs
  flip instantly; envelope tails happen in audio, not in the visual.
