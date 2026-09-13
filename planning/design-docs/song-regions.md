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
