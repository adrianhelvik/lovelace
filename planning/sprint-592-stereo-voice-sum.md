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

## Results

One engine commit on main (`7af7c35`). Tasks 1–3 landed and are proven; Task 4
is an evidence-backed honest deferral (the deeper ceiling).

**Task 1 — stereo pool sum.** `SynthVoicePool` sums voices into an L/R pair;
each voice has a constant-power pan slot set at `note_on` (JOS sin/cos law,
byte-identical to `AudioEngine::constant_power_pan_gains`). `process()` still
returns the mono downmix `(L+R)·√½`, which for a centred voice is exactly the
pre-stereo per-voice sample — so every in-graph/bus/mono consumer is unchanged
and **every existing mono pool test passes unmodified** (the intended level-
compatibility, not a skipped update). New tests: `centered_voice_downmix_is_
mono_level_compatible`, `per_voice_pan_places_a_hard_left_note_on_the_left`.

**Task 2 — native-stereo head.** New `Processor::is_stereo_source` (SuperSaw
returns true when `spread>0 && voices>1`). A voice whose chain is exactly one
such head renders interleaved stereo (`channels=2`) and keeps its own image,
with pan as a balance. Test: `spread_supersaw_renders_true_stereo_through_the_
pool` (side/mid ≥ −12 dB with spread; zero-spread stays mono).

**Task 3 — retire the 591 shim.** Direct-to-master voice-pool tracks stop
mutating track pan at note-on; per-note pan rides each voice via
`Processor::note_on_panned`. The engine's per-track sum reads the pool's L/R
through a **mid/side split** (`out = mid·cp(pan) ± side`) so track pan stays a
constant-power placement (pre-592 render preserved sample-for-sample for centred
voices) while width survives. The shim is kept for bus-routed synths and drums.
Tests: pool-level `simultaneous_divergent_pans_do_not_collapse`; integration
`test_simultaneous_divergent_pans_do_not_collapse`; the sprint-591
`test_per_note_pan_sweeps_left_to_right` now runs on the true per-voice path
(its HONEST-SCOPE caveat rewritten).

**Task 4 — the ceiling, measured.** Empirical probe: one bare
`supersaw(7,20,0.9)` chord renders **side/mid −6.47 dB direct to master**
(width unlocked from a single track — the sprint-586 gap, closed for direct
tracks) but **−∞ dB once bus-routed**. The signal graph is mono-per-node and a
bus splits one mono node into two constant-power gains, so a stereo source
can't reach a bus's separate L/R summing nodes. The default song's kick→pad duck
needs the pad on `pad_bus`, so the sprint-586 doubled hard-panned pad was left
in place (unchanged, still flag-free — `new_default_song_is_flag_free_and_full_
bodied` and `default_song_duck_pumps_the_pad_audibly` both green). Collapsing to
one wide+ducked supersaw needs a follow-on "stereo through buses" sprint
(pre-graph dual-`InjectableNode` render, the drum idiom).

**Test status.** Root `cargo test` — 22 binaries green (4 audio_pan incl. the
new divergent-pan test). `cargo test -p lovelace-daw` — 253 passed (frozen
known-bad + new-default analyzer pins both hold). `npx vitest run` — 314 passed.
`npx tsc --noEmit` — clean.

## Reflection (honest)

- **The stop-case in the sprint brief was the real find.** "VoicePoolNode's
  Processor contract can't express stereo cleanly" was written as a hypothetical;
  it is precisely true, and only for the *bus* path. The graph's mono-per-node
  contract plus the mono bus-split (`wire_track_to_bus`) means no single node can
  carry width into a bus. I measured it rather than argued it (−6.47 dB direct
  vs −∞ dB bussed), which is what makes the deferral trustworthy rather than
  convenient. Forcing the pre-graph-injection rewrite onto the synth hot path in
  the same sprint that already rewrote the voice sum would have been exactly the
  over-reach the brief warned against.
- **Mid/side beat "balance" on the first honest test.** The design sketched
  "balance the L/R pair" for track pan; that quietly narrowed every centred
  track ~3 dB and broke the frozen known-bad pin (−27.4 → −30.3). The failure
  was the useful signal: it forced the mid/side sum, which is provably
  level-compatible (centred → identical) *and* carries width. The pin caught a
  real semantic drift, exactly as a pinned test should — I updated the fix, not
  the pin.
- **Zero deliberate test-rewrites for "changed output" — and that's correct.**
  The brief anticipated updating pool tests that assumed mono. None needed it,
  because the mono downmix is bit-identical for centred voices by construction.
  The right move was to *add* stereo assertions, not weaken mono ones.
- **What's provably closed vs not.** Wide single-track supersaw: closed for
  direct tracks (`spread_supersaw_renders_true_stereo_through_the_pool`,
  −6.47 dB end-to-end), open through buses. Polyphonic pan: closed
  (`simultaneous_divergent_pans_do_not_collapse`, both pool and integration).
  The one product configuration still on the doubled-track workaround is the
  ducked pad, blocked solely by the bus feed.
