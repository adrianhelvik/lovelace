# Lovelace DAW — Sprint 565: Audio clips through the track channel strip

Sprints 536–541 gave the DAW true audio clips (`sample x = …; x at
beat(n)`), sprint 563 added non-destructive edge-trim, and sprint 564
carried a clip's stereo image intact to the stereo bus. But a clip was
still not a *track*: the one-shot renderer summed it straight into the
master track mix, bypassing the owning track's channel strip entirely.
A vocal take placed on a track got none of that track's volume, pan,
mute, or insert effects — the mixer strip above the clip was inert.

This sprint routes an audio clip through its owning track's channel
strip, so a recorded take gets volume, pan, and inserts (EQ, filters,
reverb, …) like any synth track — while a clip with no strip keeps the
exact sprint-564 direct-to-master behaviour, bit-for-bit.

## Behaviour

- A clip whose owning track has a non-unity volume / off-centre pan / an
  insert effect is rendered through that strip: inserts first, then
  volume, then pan. The clip's stereo image is preserved throughout.
- Muting a track already emits none of its clips (the emitter drops
  un-active tracks), so a muted track is silent; at the engine level a
  track volume of 0 silences the clip too.
- Pan is a stereo **balance**, not a mono pan law: centre is unity on
  both channels (identical to sprint 564), and moving off-centre only
  attenuates the far channel. This keeps a recorded stereo take's image
  intact rather than narrowing it by an equal-power −3 dB at centre.
- Inserts run as an independent chain per channel (L and R), so stateful
  effects (reverb, delay, compressors) don't leak L state into R —
  mirroring the engine's existing `master_effects` / `master_effects_right`
  convention.
- A bare clip (no strip) is unchanged: same output as before this sprint.
- Moving a clip between track lanes re-associates it with the target
  lane's strip automatically — the clip becomes a member of that track's
  `clips`, and the emitter writes it under that track's volume/pan. No
  extra UI wiring was needed.

## Design notes

### The routing lives on the sample value

A one-shot has no track in the language: `x at beat(n)` is a top-level
placement, not track content. Rather than invent a new placement grammar,
the strip rides on the sample value itself, reusing the existing
transform-pipe idiom that patterns and tracks already use:

```
(clip_0 |> volume(0.8) |> pan(-0.3) |> lpf(2000hz)) at beat(0)
```

`SampleValue` gained a `ClipStripSpec { volume, pan, inserts }` (default
= identity). The `Pipe` op now recognises `Sample |> volume/pan` (folds
the level/position onto the strip) and `Sample |> <effect Signal>`
(appends the effect's graph node id to `inserts`). Every sample-edit
native (`trim`, `fade`, `normalize`, `gain`, `stretch`, `pitch`,
`reverse`) carries the strip through, so a strip composes with an edit
chain in any order. `Schedule` reads the strip: a non-identity strip is
routed via `schedule_oneshot_with_strip`, cloning the referenced insert
processors out of the graph into an owned chain; an identity strip takes
the legacy `schedule_oneshot` path.

### The engine applies it in the one-shot loop

`ScheduledSample` gained an `Option<ClipStrip>`. `ClipStrip` holds the
volume, pan, and an already-cloned insert chain **per channel**
(`insert_l` / `insert_r`); if any processor can't be cloned we drop the
inserts on both channels rather than run an asymmetric chain, so volume
and pan still apply. In the render loop, after `render_stereo`, a clip
with a strip runs `insert_l` over L and `insert_r` over R (reusing the
static `apply_master_effects` helper), then applies
`volume · stereo_balance_gains(pan)` per channel before summing into the
mix. A clip with no strip sums exactly as sprint 564 did.

`stereo_balance_gains` is new: unlike `constant_power_pan_gains` (which
places a *mono* source and is −3 dB at centre), a balance leaves the
centre at unity on both channels and only attenuates the far side —
`pan=-1 → (1,0)`, `pan=0 → (1,1)`, `pan=+1 → (0,1)` — so a centred
stereo take passes through exactly as the sprint-564 path did.

Buses were considered as the channel-strip primitive (they already carry
FX + level + stereo in the graph), but a one-shot is rendered *after*
`graph.process()` with sample-accurate timing, so it can't be injected
into a graph bus summing node and still see that bus's FX. The
software-strip-in-the-one-shot-loop approach is the only one that applies
inserts to a sample-accurate one-shot without a graph rework.

### DAW emit / import round trip

The emitter (`session.rs`) wraps a pure-audio track's placement in a
`|> volume(v) |> pan(p)` chain when the track's volume ≠ 1 or pan ≠ 0; a
default track still emits the bare placement, so strip-free projects
round-trip byte-identically. The importer (`lace_import.rs`)
`match_sample_placement` now peels an optional `( … )` and any
`|> volume/pan(..)` chain back to the bare sample ident, recording the
volume/pan onto the reconstructed audio track's channel strip. The round
trip is idempotent.

Track *insert FX* on audio clips are wired end-to-end at the engine and
language level (an `|> lpf(...)` strip is honoured), but the DAW emitter
does not yet serialise an audio track's `effects` rack onto its clips —
that serialisation (arbitrary effect chains, the `-> fx` vs `|>` split
for a non-signal sample source) is the documented next step. Volume and
pan — what the mixer strip's fader and pan knob drive — round-trip today.

## Tests

Engine (`src/audio/mod.rs`): clip on a muted (volume-0) track is silent;
volume(0.5) halves the peak; a 400 Hz LPF insert crushes a Nyquist-rate
clip's RMS below half; a centred strip preserves L/R separation; a
strip-free clip matches the direct sum.

End-to-end (`tests/audio_clips.rs`): a `|> volume(0.5)` strip halves RMS
lace→VM→engine; a `|> lpf(300hz)` insert attenuates a 4 kHz clip; a bare
clip is unchanged.

Round trip (`daw/src-tauri/src/lace_import.rs`): a `|> volume |> pan`
placement imports to the owning track's volume/pan, re-emits the strip,
and re-imports identically; a bare placement stays strip-free.
