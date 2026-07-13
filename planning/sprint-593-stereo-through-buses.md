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

## Results

All four tasks landed on main across four commits.

**Task 1 — dual-inject stereo pool render.** A *pure* voice-pool track (graph
output IS the pool node, no post-pool FX) routed to a bus now renders its pool
pre-graph and dual-injects the pool's genuine L/R — mid/side-panned exactly like
the 592 direct fast path — into the bus's separate L/R summing nodes. New
`Processor::render_external_stereo` / `set_external_render` (on `VoicePoolNode`):
the engine drives the pool once in a pre-graph pass (right after the drum
injection); its in-graph `process` no-ops so voices never step twice. The pool
stays a graph node, so note dispatch, `active_count`, and voice stealing are
untouched — the feared pool-lifecycle stop-case did not materialise. Tests:
`bus_routed_supersaw_keeps_its_width` (within 1 dB of the −6.47 dB direct
reference), `centred_bus_routed_synth_is_level_compatible` (RMS within 0.1 dB —
the tripwire), `bus_routed_pure_pool_takes_the_dual_inject_path` (wiring
invariant).

**Task 2 — duck scales both sides.** Free: both L and R land in the in-graph
bus, and the existing shared-envelope duck (`Ducker` on L, `DuckerSlave` on R)
applies the same per-frame gain to both. Render test
`duck_scales_both_sides_without_shifting_the_image`: a wide pad on a bus, ducked
by a kick, pumps in level while side/mid stays within 1 dB of the un-ducked
render.

**Task 3 — one wide pad on a bus.** The default song's sprint-586 doubled
hard-panned pad collapsed into a single spread `supersaw(@pitch, 9, 20, 0.9)`
track on `pad_bus`, its tone/space FX moved onto the bus (per-channel,
width-preserving), duck intact. `debug_analyze`: 0 flags, side/mid **−9.8 dB**
(target > −12), RMS −11.1 dBFS, crest 10.1 dB, peak −1.0 dBFS. Pad volume tuned
to 0.55 so the intro→drop dynamics clear the flat-arrangement gate while keeping
width margin. TS fallback mirrored (browser-only, no bus graph — keeps FX on the
track). Fresh `daw/tmp/default_song.wav` via a `WAV_EMIT_OUT` escape hatch.

**Task 4 — retire the 591 shim.** `per_voice_pan` now holds for bus-routed
pure-pool tracks (non-empty `stereo_bus_inject`); their per-note pan rides each
voice through the dual-inject mid/side sum instead of mutating track pan at
note-on. The shim survives only where width can't travel: post-pool-FX bus
tracks (mono split) and drum tracks (no pool). Test
`bus_routed_divergent_per_note_pans_stay_decorrelated`: two hard-opposite notes
stay decorrelated through the bus.

**Test status.** Root `cargo test` — 971 passed, 0 failed. `cargo test -p
lovelace-daw` — 254 passed (frozen known-bad, flag-free, and duck-pumps pins all
hold). `npx vitest run` — 314 passed. `npx tsc --noEmit` — clean.

## Reflection (honest)

- **The stop-case the brief flagged was a false alarm — and finding that out
  cheaply was the point.** The tripwire said to STOP if the InjectableNode idiom
  couldn't carry the pool lifecycle. It carried it easily, because I did NOT
  move the pool out of the graph: keeping it a graph node (for note dispatch and
  `active_count`) and only *driving* it pre-graph via a new trait method meant
  zero disruption to voice allocation or live streaming. Reaching for the
  smaller change — an `external` flag + one render method — instead of the
  wholesale "pool lives beside VoiceManager" refactor was what kept the hot path
  safe. The pre/post-graph ordering (inject before `graph.process`) is the whole
  trick.
- **The mid/side law paid off a second time.** The 592 reflection noted mid/side
  beat "balance" because centred → identical. That property is exactly what let
  the bus feed be byte-compatible for centred voices and, crucially, what kept
  the frozen known-bad pin frozen. I keyed the dual-inject on `track_output_node
  == voice_node` (pure pool) precisely because a post-FX chain is already mono —
  which is also why the pin's FX-laden pad never enters the new path. One
  predicate protects both correctness and the pin.
- **The real width constraint was the FX chain, not the bus.** The bus feed was
  the *named* hole, but a track with post-pool FX loses width in its own mono
  chain long before the bus. The honest fix for the default pad wasn't a cleverer
  bus feed — it was recognising the pad must be a *pure* pool and moving its FX
  onto the bus (which already runs per-channel). Buses were never the enemy;
  mono-per-node track FX were.
- **Tuning tension is real and was resolved by measurement.** Width wants a loud
  pad; flat-arrangement wants a quiet one. At volume 0.6 the bar-RMS std dipped
  just under the 1.5 dB gate; 0.5 was clean but tight on width; 0.55 cleared
  both with margin (side/mid −9.8, no flags). I found that by rendering and
  reading `debug_analyze`, not by guessing — the analyzer earning its keep as a
  design instrument, not just a regression gate.
