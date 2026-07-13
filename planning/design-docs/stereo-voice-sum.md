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
