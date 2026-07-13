# Sprint 593: stereo through buses — the last chamber of the width hole

Chain context: sprint 592 made the voice sum stereo (per-voice pan closed;
single-track supersaw −6.47 dB side/mid **direct to master**) but measured the
deeper ceiling: the signal graph is mono-per-node and `wire_track_to_bus`
splits ONE mono node into L/R gains, so the same supersaw is **−∞ dB (mono)
once bus-routed**. Design + evidence: `planning/design-docs/stereo-voice-sum.md`
("The deeper ceiling this exposed"). The agreed approach is the pre-graph
dual-`InjectableNode` render (the engine's existing drum-injection idiom).

## Tasks
1. **Dual-inject stereo pool render**: for synth tracks routed to buses, render
   the voice pool pre-graph into TWO InjectableNodes (L and R), wired so the
   bus's separate L/R summing nodes each receive their side; centred/mono
   sources remain bit-identical to today (level-compat law from 592: centred
   downmix must not shift). Follow the drum-injection idiom (sprint 584d,
   dispatch.rs) — do not invent a third injection pattern.
2. **Duck scales both sides**: sidechain gain applied to a bus reduces L and R
   coherently (no image shift while ducking). Render test: wide pad on a bus,
   kick duck on — pad width (side/mid) unchanged during duck, level pumps.
3. **Close the product gap**: default song pad collapses to ONE supersaw track
   with spread on `pad_bus`, duck intact. `debug_analyze`: 0 flags, side/mid
   ≥ −12 dB overall; pinned tests (`new_default_song_is_flag_free_and_full_
   bodied`, `default_song_duck_pumps_the_pad_audibly`, frozen known-bad)
   updated only where the SONG changed, never to bless engine drift. TS mirror
   in sync. Fresh WAV.
4. **Retire what the fix obsoletes**: the 591 track-pan shim kept "for
   bus-routed synths" in 592 — retire it wherever the dual-inject path now
   covers; grep-verify no remaining consumer needs it before deleting.

## Done when
- Render test: bus-routed `supersaw(spread)` side/mid within 1 dB of its
  direct-to-master measurement (−6.47 dB reference).
- Centred bus-routed synth renders bit-identical (or within float-noise) to
  pre-593 — the frozen known-bad analyzer pin must NOT move.
- All suites green (root cargo, daw cargo, vitest, tsc); analyzer gates in
  task 3 met; design doc Consequences updated with what implementation
  revealed.

## Tripwires
- The voice pool is the hot path for ALL synth playback and this changes its
  lifecycle (pre-graph render). After task 1: full root suite + real render +
  RMS comparison on a centred bus-routed track (±0.1 dB) BEFORE task 2.
- If the InjectableNode idiom can't carry the pool's lifecycle (voice
  allocation, live SwapBuffer/ExtendBuffer interplay), STOP and report — an
  honest discovery is a valid outcome.

## Non-goals
- No graph-wide `ctx.channels=2` flip (documented but never enabled — that's
  its own future decision); no stereo per-voice effect chains; no new language
  surface.
