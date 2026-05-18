# Lovelace DAW — Sprint 326: Highlight currently-sounding pitches in the keys lane

Every other DAW lights up the on-screen piano keys for pitches that are
sounding right now — Ableton, Logic, FL Studio, Bitwig, Reaper, all of
them. The visual loop helps you read "what's playing" at a glance and
double-check that velocity / muted state did or didn't fire. We had hover
highlighting (one row at a time) but nothing for playback. This sprint
adds it.

## Behaviour

- While the transport is playing **and** the playhead is inside the open
  clip's span, every pitch row in the piano-keys lane whose note overlaps
  the current beat gets a bright accent tint with dark foreground text.
- "Overlap" = `playhead ∈ [start, start + length)` on a non-muted note.
  Muted notes never light up.
- The highlight clears the moment the transport stops or the playhead
  leaves the clip.
- Other row-state visuals (scale root tint, drum-lane tint, hover
  highlight, scale-out fade) are all overridden by the playing tint so
  the on-screen feedback is unambiguous.

## Why derived from clip notes, not engine signals

Lovelace's playback model is a pre-rendered buffer — the engine doesn't
emit "note on at sample X" callbacks during playback. We have what we
need view-side already: `playheadBeats`, `isPlaying`, and the clip's
notes. A SolidJS `createMemo` recomputes the active pitch set on every
playhead tick (already wired for the cursor / auto-follow). No engine
plumbing, no IPC.

This means the highlight reflects what the *clip notes* say is playing,
not what the audio synth actually emits. For looped clips the playhead
visibly tiles over the same window so the highlight matches the on-screen
notes. For ghost notes (other clips folded in for visibility) the
highlight ignores them — they're not part of `props.clip.notes`. Good
enough; matches user intuition.

## Implementation

`daw/src/components/PianoKeys.tsx`:
- New `playingPitches?: ReadonlySet<number>` prop.
- Per-row `playing = props.playingPitches?.has(p) ?? false`. Playing
  rows take priority on the background (`bg-(--color-accent-bright)`)
  and foreground (`text-[#18130a]` for contrast on the bright tint).
- All other `classList` rules now also negate `playing` so they don't
  fight the active highlight.

`daw/src/components/PianoRoll.tsx`:
- New `playingPitches` `createMemo` that returns the set of overlapping
  non-muted pitches when `isPlaying` and the playhead is inside the
  clip span; empty Set otherwise. Tiny `1e-6` slack on the boundary
  comparison so a beat-aligned note's first frame is included.
- Passed to `<PianoKeys playingPitches={playingPitches()} … />`.

No backend, schema, or types changes.

## Not done / follow-ups

- The grid-side notes (the rectangles themselves) get no extra visual
  for "playing right now" — only the keys lane lights up. The playhead
  line already crosses them, which combined with the keys-lane tint is
  enough visual signal. A note-side glow is doable later if needed.
- Looped-clip tiles aren't highlighted — only the source notes. A user
  could expect the tiled copies to also flash. Skipped to keep the
  computation cheap and the visual unambiguous (the playhead is the
  authoritative "where am I" cue).
- No fade-out on note release. The highlight flips off instantly when
  the playhead crosses `start + length`. Most DAWs do the same; envelope
  release tails happen but the key visually returns to rest.
