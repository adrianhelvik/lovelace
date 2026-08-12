# Sprint 608 — One drum identity across every surface

## The pain

Program drums had the right entry and editor but the wrong musical truth. The GUI showed eleven familiar GM rows while every step played one kick timbre. A composer could draw something that looked like a beat and hear something else; the DSL also discarded row identity during scheduling. That mismatch is worse than a missing feature because it trains the user not to trust the interface.

## Decision

Make pitch the small shared contract instead of adding a DAW-only rack facade:

1. Canonical drum names map to the same GM pitches already visible in the step editor.
2. DSL drum hits retain that pitch through lowering and bytecode rather than collapsing to MIDI 60.
3. `drum_kit()` owns a 128-slot pitch-addressed voice table. The eleven visible rows receive distinct synthesized recipes; unmapped pitches do not pretend to be another sound.
4. Scheduled playback selects a kit voice from each event's source pitch while retaining the ordinary track bus, sends, pan, gain, effects, and voice lifecycle.
5. Native isolated preview captures one template per mapped pitch, so clicking Snare previews Snare rather than the kit's first voice.
6. GUI Drum intent, compact `drums` declarations, canonical emitted source, and re-import all use the same notes and persisted Drum view.
7. Grid glyphs have audible dynamics: `X` accent, `x` normal, `o` ghost.

This deliberately does not model eleven hidden DAW tracks. A kit is one playable/editable track; mixer expansion, per-row routing, choke groups, and sample layers can be added as rack depth without changing clip identity.

## Composer path

From Blank, **Program drums** creates a selected one-bar `drum_kit()` clip, opens the labelled step grid, and loops the bar. A click on any visible row writes the row's pitch and previews the matching voice. The same clip can be emitted as ordinary pitched events, or authored compactly as:

```lovelace
drums beat [4] {
  kick:  X . x .
  snare: . x . x
  hat:   x x o x
}
track drums { drum_kit() plays beat }
```

Import materializes the grid as editable notes while preserving its pitch, timing, dynamics, one-bar extent, instrument, and editor identity. Canonical source currently favors semantic editability over reproducing the compact declaration text byte-for-byte.

## Evidence

- A native audio artifact schedules Kick, Snare, and closed hat from one kit track and distinguishes their zero-crossing fingerprints as well as audibility.
- A second artifact proves accent > normal > ghost energy for `X`, `x`, and `o`.
- Native preview construction captures all eleven visible pitches and preserves distinct voice recipes.
- DSL import → Session → canonical emit → re-import retains `drum_kit()`, Drum view, pitches, velocities, and bar length.
- Frontend workflow tests require Drum intent to choose `drum_kit()`.
- Live 1280×800 inspection verifies the one-action entry, labelled editor, selected looping clip, and absence of page overflow.

## Honest remainder

- Built-in voices are synthesized defaults, not a browsable/sample-replaceable kit library.
- Open/closed hats have no choke relationship yet.
- Row mute/solo, per-row output, layers, sends, and processing require a rack/mixer ownership model.
- Ratchet/flam, probability, per-row length, fills, rotate, and whole-beat transforms remain editor operations.
- Unknown/custom DSL row instruments are not yet resolved into arbitrary user instruments.
- Browser-only development cannot prove audible native row preview; the native preview graph and packaged-app smoke path own that evidence.
