# Lovelace DAW — Sprint 566: Audio-track FX racks reach the clips

Sprint 565 routed an audio clip through its owning track's channel strip —
volume and pan rode onto the placement as a `|> volume(v) |> pan(p)` chain,
and the engine's one-shot loop applied them (plus any inserts) per channel.
But the DAW emitter stopped there: a track's **effects rack** — the EQ,
filter, reverb, … a user stacks in the mixer's FX panel — was serialised only
onto *synth* tracks (as the `-> fx -> fx` synth-body tail). On a pure-audio
track it was inert. You could drop a low-pass on a vocal take in the rack UI
and hear nothing change on export. The engine and language already honoured
`clip |> lpf(...)` inserts (sprint 565); only the DAW round-trip was missing.

This sprint closes that gap: an audio track's FX rack now serialises as
`|> fx(args)` inserts on each of its clip placements, and the importer peels
them back into the track's rack. A track with no FX stays byte-identical.

## Behaviour

- An audio track with effects in its rack emits each enabled effect as a
  `|> kind(p1, p2, …)` insert on its clip placement, **before** the
  `|> volume/pan` fader — e.g.
  `(clip_0 |> lpf(2000, 0.4) |> reverb(0.6, 0.5, 0.3) |> volume(0.8) |> pan(-0.3)) at beat(0)`.
- Importing that placement restores the rack (in emit order) onto the audio
  track, so the mixer's FX panel shows exactly the effects that were exported.
  The round trip is idempotent.
- A bare clip (no FX, unity volume, centre pan) still emits the bare
  placement, so strip-free / rack-free projects round-trip byte-for-byte.
- `fx_bypass` on the track drops the whole rack at emit (mirroring the synth
  path); a per-effect `enabled = false` skips that one insert. Both match how
  a synth track's chain is emitted.
- Effect parameters are emitted with the identical `EffectSpec::to_call`
  the synth-track path uses, so a filter authored in the rack maps to the
  same `kind(cutoff, resonance)` call whether the track is a synth or a clip.

## Design notes

### Emit: inserts before the fader, reusing the synth chain's call form

The one-shot render loop (`src/audio/mod.rs`) applies a clip strip as
per-channel **inserts first, then the volume·pan fader** — inserts run over L
and R independently, then `volume · stereo_balance_gains(pan)` scales each
channel. To keep the emitted `.lace` faithful to that flow, the emitter
(`session.rs`) appends the FX pipes to the placement chain *before* the
volume/pan pipes:

```
ident  →  |> fx1  |> fx2  …  |> volume(v)  |> pan(p)
```

Each effect is rendered by the same `EffectSpec::to_call(beats_per_bar)` the
synth-body chain uses, so parameter mapping is shared code — no second
serialiser to drift. The rack is resolved through `track_effects` (honouring a
shared `effect_chain_id`, Tier 1.3) and filtered by `enabled`, gated on
`fx_bypass`. In the VM the `Sample |> <effect Signal>` pipe folds each effect's
graph node onto `strip.inserts` in pipe order (sprint 565), and `volume`/`pan`
transforms set the strip's fader fields — so pipe order == insert order, and
the fader fields are position-independent. A rack-free track produces `chain
== ident` and emits the bare placement unchanged.

Only the flat single-section emit path carries audio clips (as in sprint 565);
the segmented (mid-song tempo / per-section override) path still does not place
audio clips — an unchanged, pre-existing Tier 2.1 limitation.

### Import: peel the pipes back to the rack

`match_sample_placement` (`lace_import.rs`) already peeled an optional `( … )`
and the `|> volume/pan` fader. It now also captures any *other* pipe call as an
insert `EffectSpec` — positional numeric args only, exactly like
`collect_effect_calls` does for the synth `-> fx` tail (named args dropped; the
DAW rack is positional). Because the emitter writes inserts-then-fader and
`a |> b |> c` parses left-associatively, walking outermost→innermost yields
pan, then volume, then the effects in reverse; the collected effects are
reversed back to emit order and assigned to the reconstructed audio track's
`effects`. A bare placement collects nothing and stays rack-free.

### Effect coverage

Every effect in the DAW picker that a synth track can emit is valid as a clip
insert: each is one graph node reached by the same `kind(args)` call, and its
`Processor` implements `clone_processor`, so the engine clones it into the
per-channel insert chain. All 24 built-in catalog kinds (filters, dynamics,
EQ, distortion, modulation, time) were driven through the real
`render_to_samples_with_base` pipeline as clip inserts and confirmed to render
without error and — with active parameters — to change the output. Four are
transparent at their *catalog defaults* (`limit` ceiling above the signal;
`eq` / `eq_peak` / `tilt` at 0 dB gain) — correct passthrough, not a drop;
they change the sound as soon as their gain/threshold is engaged. No kind is
synth-only in this path.

## Tests

Round trip (`daw/src-tauri/src/lace_import.rs`):
`audio_clip_fx_rack_round_trips` — a `|> lpf |> reverb |> volume |> pan`
placement imports to the owning track's `effects` (in emit order, with params),
re-emits with inserts before the fader, and re-imports identically; a bare
placement stays rack-free.

Emit + engine (`daw/src-tauri/src/session.rs`):
`audio_track_fx_rack_serialises_onto_clips_and_changes_the_sound` — a rack of
`lpf(400)` + `reverb` on a pure-audio track emits inserts before the fader, and
a 4 kHz clip through it renders below half the dry peak lace→VM→engine.

End-to-end (`tests/audio_clips.rs`):
`clip_fx_rack_chain_before_fader_end_to_end` — the exact emitted chain
(`lpf → reverb → volume → pan`) parses, renders, and attenuates a 4 kHz clip.

`cargo test` (workspace), `pnpm test`, and `tsc --noEmit` in `daw/` all pass.
