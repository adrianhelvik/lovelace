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

### What implementation revealed (sprint 593 — stereo through buses)

The dual-`InjectableNode` render landed and closed the bus-feed width hole. A
bare spread supersaw now measures side/mid **within 1 dB of its −6.47 dB
direct-to-master reference once bus-routed** (was −∞ dB), and the default song
collapsed to **one** wide supersaw on `pad_bus` with the duck intact.

What the drum idiom did / didn't carry, precisely:

- **The pool stays a graph node; it is just driven pre-graph.** The stop-case
  the brief feared (the pool lifecycle can't survive pre-graph injection) did
  **not** materialise. Rather than move the pool out of the graph, a
  `VoicePoolNode` routed to a bus is flagged `external`: the engine drives it
  once via a new `Processor::render_external_stereo(ctx)` in a pre-graph pass
  (right after the drum-injection pass) and its in-graph `process` becomes a
  no-op so voices never step twice. Note dispatch, `active_count`, and voice
  stealing all keep flowing through the same graph node unchanged — so live
  SwapBuffer/ExtendBuffer playback and voice allocation were untouched.
- **The bus feed reuses the engine's mid/side law verbatim.** The pre-graph pass
  folds the pool's L/R into `out_l = (mid·cpₗ + side)·vol`,
  `out_r = (mid·cpᵣ − side)·vol` (send scales on top) — the same law as the 592
  direct fast path. So a centred voice has `side = 0` ⇒ `out = mid·cp·vol`,
  **byte-compatible with the pre-593 mono bus split**; only genuinely-wide
  sources gain side energy. This is *why* the frozen known-bad pin did not move
  (its bus-routed pad has post-pool FX ⇒ mono chain ⇒ falls through to the
  legacy split anyway; and even a pure-pool centred pad is level-identical).
- **The FX-chain width trap, resolved on the bus not the track.** A pure-pool
  track is the *only* thing that carries width to a bus: the moment a track has
  post-pool FX, its `track_output_node` is a mono-per-node chain tail and width
  is already gone, so those tracks correctly keep the legacy mono split. The
  product answer for the default pad was therefore to move its lpf/chorus/reverb
  **onto `pad_bus`**, whose FX run per channel (L in the graph, R on the cloned
  `bus_fx_right`) and so preserve — even add to — the width.
- **The duck was free.** Because both L and R land in the in-graph bus, the
  existing shared-envelope duck (`Ducker` on L, `DuckerSlave` on R) scales them
  identically; ducking pumps level with no image shift, no new wiring.
- **The 591 shim retired for this path.** `per_voice_pan` now holds for
  bus-routed pure-pool tracks (non-empty `stereo_bus_inject`); their per-note
  pan rides each voice instead of mutating track pan. The shim survives only for
  post-pool-FX bus tracks (mono split) and drums (no pool) — where width can't
  travel regardless.
