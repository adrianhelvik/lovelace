# Lovelace DAW — Sprint 570: Envelope- and velocity-driven wavetable morph

Sprints 554–555 gave the DAW a wavetable-morph oscillator: `wavetable(freq,
morph)` scans a band-limited bank **sine → triangle → saw → square** as
`morph` runs 0 → 1, and `wavetable_mod(freq, mod_signal, depth, base)` sweeps
that position with an explicit signal (an LFO, a ramp). The instrument panel
draws the morphed cycle and lets you drag the position — see → grab → hear.

The piece the sound-sculpting docs still called unbuilt was the *per-note*
morph gesture: a timbre that **evolves with each note on its own**, without
patching an LFO — the wavetable analogue of `lpf_env` / `lpf_vel` (sprints
549–551). That is this sprint.

Two new oscillators:

- **`morph_env(freq, env_depth[, base])`** — the note's amp envelope drags the
  morph position: `morph = base + env · env_depth` each block. A pluck opens
  sine → square on attack and closes on release; a swell blooms in harmonics as
  it grows.
- **`morph_vel(freq, vel_depth[, base])`** — the note's velocity places it in
  the bank: `morph = base + velocity · vel_depth`. Harder keys land brighter.

## Why this is the right DSP

Wavetable morphing is, canonically, a **linear cross-fade between adjacent
band-limited single-cycle frames**:

- **DAFX** (Zölzer, *DAFX: Digital Audio Effects*, 2nd ed., ch. on wavetable
  and additive synthesis) presents the wavetable as a bank of single-cycle
  tables indexed by a position parameter, the output interpolated between the
  two neighbouring tables.
- **Julius O. Smith III** (*PASP* / CCRMA, "Wavetable Synthesis") frames it as
  table lookup with two interpolations — phase (within a cycle) and table
  (between frames) — the second being the morph.
- **Pirkle** (*Designing Software Synthesizer Plug-Ins in C++*) describes the
  same two-axis read for morphing wavetable oscillators (Serum/Massive-style).

The engine's `WavetableMorph` (sprint 554) already builds each frame
**additively** from a truncated Fourier series (`MORPH_HARMONICS = 48`), so
every frame is band-limited *by construction* — the pragmatic stand-in for
per-octave mip-maps, matching the polyBLEP fidelity of the rest of `osc.rs`.
The morph itself is the standard linear cross-fade of the two adjacent frames.

**This sprint adds no new DSP fidelity** — it only supplies two *new drivers*
for the existing morph position (the amp envelope, the velocity), reusing the
same per-block `set_param` plumbing the filters already use. `morph=0` still
measures as a pure sine and `morph=1` as a square (verified below); the frames
and the cross-fade are untouched.

### Precedent reuse: the voice already pushes what we need

`SynthVoice::process` pushes the current amp-envelope level to every processor
each block (`set_param("env_mod", level)`) and the note velocity at note-on
(`set_param("velocity", v)`). Filters read those for `lpf_env` / `lpf_vel`;
they were **inert on the oscillator until now**. Making `WavetableMorph` read
them is the whole mechanism — no new voice wiring, no new graph edges. This is
deliberately the same shape as `Lpf::with_env_depth` / `with_vel_depth`.

## Implementation

### Engine — `src/stdlib/osc.rs`

- `WavetableMorph` gains `env_depth` / `env_level` and `vel_depth` / `velocity`
  fields, plus `with_env_depth(depth)` / `with_vel_depth(depth)` builders
  (mirroring `Lpf`). Effective position becomes
  `morph + mod·morph_depth + env_level·env_depth + velocity·vel_depth`, still
  clamped to `[0,1]` in `sample()`.
- `set_param` reads `"env_mod"` → `env_level`, `"velocity"` → `velocity`, and
  the config params `"morph_env_depth"` / `"morph_vel_depth"`. All inert unless
  the matching depth is non-zero, so a plain `wavetable(...)` is unchanged.
- `clone_processor` carries the new fields (voices clone the chain once).

### Language — `src/vm/dispatch.rs`, `src/hir/resolve.rs`

- `morph_env(freq, env_depth[, base])` and `morph_vel(freq, vel_depth[, base])`
  natives, defined next to `wavetable_mod`, each building a `WavetableMorph`
  with the corresponding depth. No signal argument — the driver is the note.
- Both names added to the resolver's oscillator builtin list.

### DAW UI — `daw/src/synthShape.ts`, `components/SynthShape.tsx`, `presets.ts`

- `MORPH_OSC` now includes `morph_env` / `morph_vel`; `MORPH_BASE_ARG` maps each
  morph oscillator to where its *base* position lives (arg 1 for `wavetable`,
  arg 3 for `wavetable_mod`, arg 2 for the two new ones), so `extractMorph` /
  `withMorph` handle all four uniformly.
- `Morph` gains a `depth` field (the env/vel depth, `null` for the static and
  signal-swept variants). New `withMorphDepth(expr, depth)` writes arg 1 of
  `morph_env` / `morph_vel`; a no-op elsewhere.
- The morph display already renders and drags the base position for all four;
  for `morph_env` / `morph_vel` it now also shows an **env/vel depth slider**
  under the frame — drag it and the preview re-voices. See → grab → hear.
- Two presets ("Envelope Morph Lead", "Velocity Morph") and the wavetable
  synthesis-type classification for the new natives.
- Synth expressions round-trip as opaque strings through the session
  emit/import, so `morph_env` / `morph_vel` survive save/load with no extra
  serialization code.

## Tests

- **`src/stdlib/osc.rs`** (Rust): `test_morph_env_sweeps_timbre_with_envelope`
  (env=0 near-pure sine vs env=1 square, compared by a single-bin DFT of the
  3rd+5th partials — the peak must be >10× brighter);
  `test_morph_env_depth_zero_is_static` (pushing `env_mod` with depth 0 changes
  nothing — proves it isn't spuriously coupled);
  `test_morph_vel_positions_by_velocity` (soft vs hard note differ);
  `test_morph_env_clamps_out_of_range_position` (base+env·depth overshoot clamps
  to the top frame, output stays in range). The existing `wavetable_morph`
  spectral/clone/modulation tests still cover the shared frame bank.
- **`daw/src/synthShape.test.ts`** (Vitest): `extractMorph` reads
  `morph_env` / `morph_vel` base + depth and flags them modulated (with
  omitted-arg defaults); `withMorph` writes their base; new `withMorphDepth`
  suite writes the depth, round-trips, and is a no-op for the static /
  signal-swept variants.

`cargo test` (all lib + `audio_oscillators` integration green), `pnpm test`
(vitest `synthShape` green), and `tsc --noEmit` (clean) all pass.

### Verification with the audio debug tools

- `debug_harmonics 'wavetable(440hz, 0)' --waveform sine` → 1 harmonic above
  −40 dB (pure sine). `debug_harmonics 'wavetable(440hz, 1)' --waveform square`
  → 8 harmonics (odd-harmonic square). Mid positions blend the two, confirming
  the morph endpoints match the classic waveforms the new drivers sweep between.
- `debug_graph 'morph_env(440hz, 1.0)'` and `'morph_vel(440hz, 1.0, 0.2)'`
  build a connected single-oscillator graph — the natives resolve and construct.

The envelope sweep itself is driven per-note by the synth voice, so it is
exercised by the Rust unit tests (which push `env_mod` directly) rather than by
the static-signal debug CLIs.
</content>
</invoke>
