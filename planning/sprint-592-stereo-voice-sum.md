# Sprint 592: stereo voice-sum — the width unlock

Design: `planning/design-docs/stereo-voice-sum.md` (Option A — per-voice pan at
a stereo voice sum; voice chains stay mono; native-stereo chain heads pass
through).

## The pain (two sprints deep)
Sprint 586: true-stereo SuperSaw unreachable (pool mixes mono) — width costs a
doubled track. Sprint 591: per-note pan = track-pan mutation at note-on —
simultaneous divergent pans collapse. One mono buffer is the shared cause.

## Tasks
1. **Stereo pool sum**: `SynthVoicePool::process` emits L/R (representation
   aligned with the engine's existing stereo idiom); per-voice constant-power
   pan slot, set via note attr at note_on (default centre). Mono configs sum
   back losslessly. All existing pool/voice tests updated deliberately.
2. **Native-stereo chain heads**: SuperSaw (spread > 0) renders its own L/R
   through the pool; voice pan becomes balance on that pair. A/B render test:
   single supersaw track side/mid ratio ≥ −12 dB with spread, mono-sum
   unchanged vs before (no level jump).
3. **Retire the 591 shim**: simple-chain synth tracks stop mutating track pan at
   note-on; per-note pan now per-voice. Chord-with-divergent-pans render test:
   two simultaneous notes hard L / hard R both audible on their sides.
4. **Prove it in the product**: re-sculpt Copper Sunrise's doubled pad back to
   ONE supersaw track with spread; `debug_analyze` must show no width
   regression (side/mid ≥ −12 dB, no new flags); default-song pinned tests
   updated; fresh WAV.

## Done when
- All render tests above green; full root cargo suite + daw crate + vitest
  green; `debug_analyze` on the new default song: 0 flags, side/mid ≥ −12 dB.
- No pool consumer left assuming mono (grep-verified); design doc updated with
  what implementation revealed.

## Non-goals
- No stereo per-voice effect chains (Option B); no changes to clip-strip or
  bus stereo (already correct); no new language surface beyond what SuperSaw
  already has.
