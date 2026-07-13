# Stereo voice-sum path

## Problem — what's wrong or missing
The synth voice pool mixes all voices to one mono buffer
(`SynthVoicePool::process → &[f32]`, src/audio/synth_voice.rs:300). Everything
downstream is already stereo (track L/R gains, constant-power track pan at the
sum — src/audio/mod.rs:680-693; clip strips run stereo since sprint 565). Two
consecutive sprints hit this ceiling as their honest gap:
- Sprint 586: `SuperSaw::process` renders true stereo when `channels >= 2`, but
  through the voice pool it's collapsed — a "wide" synth costs a doubled track.
- Sprint 591: per-note pan is a *track*-pan mutation at note-on; simultaneous
  notes with different pans collapse to the later note's pan.

## Options
A. **Stereo voice sum with per-voice pan at the sum stage.** Each voice keeps a
   mono chain but gains a `pan` slot (note attr at note_on, default 0); the pool
   sums voices into an L/R pair with constant-power gains; chain heads that are
   natively stereo (SuperSaw) render stereo into the voice buffer pair.
B. **Full stereo chains per voice** (every processor L/R). Correct but touches
   every effect; blast radius across the whole stdlib; most per-voice effects
   are pre-pan mono anyway (filter, env). Overkill now.
C. **Keep mono, emulate width downstream.** Already what we have; the two gaps
   stay open. Rejected.

## Decision
Option A. Voice chains stay mono (cheap, unchanged), stereo is born at the
voice-sum: `out_l += v * cos(θ)`, `out_r += v * sin(θ)` per voice (JOS
constant-power law, matching the track-level `constant_power_pan_gains`).
Special case: a natively-stereo chain head (SuperSaw with spread) bypasses the
voice pan onto its own L/R output — pan then acts as a balance on that pair.
Per-note pan attr routes to the voice at note_on (same slot velocity uses);
`set_track_pan`-at-note-on (sprint 591 shim) is removed for simple-chain synth
tracks once per-voice pan lands, keeping emit/import unchanged.

## Consequences
Enables: single-track wide supersaw, polyphonic pan spread (chords fan across
the field), future per-voice stereo sources. Constrains: `VoicePoolNode` and
every consumer of the pool's `&[f32]` must handle interleaved-or-dual-buffer
stereo — pick ONE representation and align with how the engine passes stereo
elsewhere (clip strips use per-channel buffers); mono render configs
(channels=1) must still work by summing L+R with -3dB, preserving every
existing mono test's semantics (update tests deliberately where output now
legitimately differs, never to bless a bug).

### What implementation revealed (sprint 592)

Option A landed for **direct-to-master** synth tracks and works end-to-end: a
single bare `supersaw(spread)` track renders side/mid **−6.47 dB** (far past the
−12 dB width target) and simultaneous divergent per-note pans no longer collapse.
Level-compatibility held for free via a **mid/side** engine sum rather than the
"balance the L/R pair" the doc first imagined:

- The pool returns the mono downmix `(L+R)·√½` (centre pan = √½/side, so a
  centred voice's downmix is bit-for-bit the pre-stereo sample). Every in-graph
  consumer — buses, FX, mono render — is unchanged with **zero** test churn
  (the existing mono pool tests still pass unmodified; that is the intended
  outcome, not a gap).
- The engine's stereo per-track sum splits the pool's L/R into **mid**
  `D=(L+R)·√½` and **side** `S=(L−R)·½`, then `out = D·cp(pan) ± S`. Track pan
  stays a *constant-power placement of the whole track* (identical to pre-592
  for centred voices), while `S` carries the intrinsic width. This is why
  **no** deliberate test-rewrite was needed to bless changed output — centred
  tracks are numerically identical; only genuinely-wide sources gain side
  energy. (The "balance the pair" first sketched here narrowed centred tracks
  ~3 dB and was rejected.)

### The deeper ceiling this exposed (the bus feed)

The doc's "every consumer of the pool's `&[f32]` must handle stereo" understated
the problem: the signal **graph is mono-per-node** (`get_node_output → &[f32]`,
`ctx.channels == 1` everywhere) and a bus receives a track by splitting that ONE
mono node into two constant-power `GainNode`s (`wire_track_to_bus`). So a
`VoicePoolNode`'s Processor contract **cannot express a stereo source into a
bus** — the same bare supersaw that is −6.47 dB direct measures **−∞ dB
(fully mono) once bus-routed**. This is exactly the "VoicePoolNode's Processor
contract can't express stereo cleanly" stop-case the sprint flagged.

Consequence for Task 4: the default song's kick→pad duck requires the pad on a
bus, and width can't survive that bus, so the sprint-586 **doubled** hard-panned
pad (the only way to get width *through* a mono bus feed — two decorrelated mono
nodes landing in the L/R summing nodes) was left in place rather than regressed.
Collapsing to one wide supersaw + duck needs a **follow-on "stereo through
buses" sprint**: render voice pools *pre-graph* into two `InjectableNode`s (the
existing drum-injection idiom) so L and R reach the bus's separate summing nodes
and the in-graph duck scales both — a real lifecycle change on the synth hot
path, deliberately out of scope here.
