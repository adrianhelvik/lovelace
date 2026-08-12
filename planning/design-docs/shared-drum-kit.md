# Shared drum-kit model

## Invariant

A drum step has one musical identity: its MIDI pitch. The GUI row, DSL row name, scheduled voice, isolated preview, emitted source, and re-imported note must agree on that identity. No layer may infer timbre from screen position or silently substitute the track's first drum.

## Representation

- `gm_pitch_for_name` is the canonical name/alias boundary for compact drum declarations.
- `HirPatternElement::DrumHit` carries the resolved pitch along with timing and velocity.
- The pattern object emitted to the VM carries `pitch` like ordinary note events.
- `Value::DrumKit` owns 128 optional `DrumVoice` recipes. This makes lookup total and allocation-free on the scheduling path.
- `ResolvedDrums` keeps single-voice `kick`/`snare`/`hat` compatibility separate from pitch-addressed kits.
- `NoteTemplate::source_pitch` lets the native preview graph reconstruct the correct recipe when the UI auditions a row.
- Session clips remain ordinary `NoteEvent`s. `drum_view` is editor preference, not an alternate music model.

## Why this seam

Pitch was already the piano-roll/drum-editor row key and the note scheduler's natural input. Reusing it removes translation state instead of creating another pad identifier. A fixed voice table keeps the audio path simple today while leaving the value free to hold sample-backed or richer recipes later.

The kit remains one track. Splitting a kit into hidden tracks would complicate selection, arrangement, undo, source, effects, and exports before the composer asks for separate outputs. Future per-row routing should be an explicit rack capability and may expose mixer channels without changing the owning clip.

## Crossing rules

```text
GUI row ─┐
         ├─ MIDI pitch + velocity ─ clip/pattern ─ drum_kit lookup ─ audio
DSL row ─┘                              │
                                       ├─ native preview template by pitch
                                       └─ canonical source → re-import
```

Compact `drums` syntax is imported semantically. Emission may normalize it to ordinary pitched pattern events; round-trip correctness is measured by pitch, timing, velocity, duration, kit instrument, and Drum editor identity rather than source spelling.

## Extension points

Add sample selection/layers to `DrumVoice` or a replacement recipe enum; add choke-group and output metadata beside each pitch entry; add kit presets as constructors returning the same value. Do not teach the scheduler or editor separate naming schemes. Unknown custom DSL row names need an explicit resolution rule before they can claim parity.
