# Songs as places on the canvas

Approved direction, 2026-09-13. Replace song launch cards with visible arrangement
regions. Outside a region, melody occurrences are free ideas; inside, horizontal
position means time and vertical position is free visual organization. Backing
tracks preserve mix routing, rather than forcing visual rows to choose sound.

## Contracts

- Display occurrences, not every shared definition. Moving removes the source.
- A normal drag moves. Alt-drag copies an independent phrase definition while
  retaining the shared instrument. Repeat explicitly shares musical content.
- Carry the whole placement, including gain, transpose, fades, loop, audio,
  duration, and source routing. Convert bar spans through beats across meters.
- An additive persisted loose-placement collection records canvas occurrence
  identity, full clip, source meter and routing provenance. Missing collections
  migrate once; only unplaced definitions become loose occurrences.
- Region placement y is persisted independently of backing tracks. Negative
  global canvas coordinates remain legal. Song time starts at zero.
- Preview target/timing before release. Escape, pointer cancel and blur make no
  mutation. One transfer is one undo transaction, including cross-song moves.
- Opening/focusing a region targets its song for playback; editing a phrase
  remains available. Existing detailed arrangement/mixer can be an explicit
  advanced view, but the canvas must show and manipulate real song material.

## Implementation stages

1. Pure transfers, additive frontend/native persistence, migration and tests.
   Validate independent copies, shared repeats, meter conversion, routing and
   locking before integrating gestures. Commit.
2. Reusable region view and geometry: all placements, ruler, duration, free y,
   empty region drop target, explicit play and repeat. Component/geometry tests.
3. Canvas/App integration: replace miniature launch cards, expose loose
   occurrences, move in/out/across, Alt-copy, repeat, direct editing, drop preview
   and semantic focus. Sol owns implementation; root reviews/replans.
4. Run regression suite and save/load checks; inspect populated and empty regions
   in the real UI. Fix interaction and visual defects before final commit.

## Review tripwires

Do not silently lose routing across songs, overwrite unrelated shared content,
lose clip transforms on extraction, invent new copies during normalization, or
leave the original source visible after a move. Existing legacy projects must
continue to play and save. If routing cannot be translated safely, reject that
transfer clearly and atomically rather than strip processing.

Native hardware listening remains distinct from browser and model verification.

## Implementation review

Implemented the occurrence model and replaced the legacy song-card renderer with
song regions. Removed the unused song dock and miniature drop geometry. Pointer
movement, native file drops, search and playback now resolve explicit occurrences
and song scope. The detailed arrangement remains an explicit advanced action;
closing notes opened from a region returns to the canvas.

Validation: 733 frontend tests, TypeScript checking, and five native project
document tests pass. Browser checks covered moving out of a song and back at a
new time, separate undo for both moves, finding a placed melody, single-click
editing, and returning to the canvas. The native build is checked separately;
hardware audio has not been assessed by ear in this pass.

Supported cross-song routing includes track effects, shared effect-chain
inlining, simple groups and structured single-input buses/sends. Opaque or
shared-input routing, routed/nested groups, duck dependencies and section-specific
overrides fail atomically with an explanation. Loose occurrences retain routing
provenance; a future song/track deletion feature must preserve or explicitly
resolve that provenance rather than strand an occurrence.

Occurrence audition preserves the clip and its onset tempo. The existing native
isolated preview still flattens tempo changes within a clip; full-song playback
remains the reference for those transitions.
