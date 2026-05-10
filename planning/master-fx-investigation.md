# Master FX chain — investigation notes (deferred)

The DAW's mixer has per-track volume/pan/mute/solo + a master *volume* (folded
into each track's `|> volume()`) + a per-track effect rack, but **no master FX
chain** (a single eq/compress/limit on the final mix). This note records what I
found so a future session doesn't re-discover it.

## How Lovelace's `master {}` works with the DAW's structure

The DAW emits **track-based** playback: `section main { t_1:Nbars + t_2:Nbars }`
→ `AudioEngine.tracks` (a separate mechanism from the signal graph). When the VM
hits `OpCode::MakeMaster` it:
- reads `mix [name: db, …]` and calls `graph.set_master_level(name, db)` for each
- pushes `Value::Signal(SignalId(0))` ("master is always node 0") and connects
  the `-> fx…` chain after node 0; `master_output` becomes the chain's tail,
  which `select_render_output_node` then makes the graph output.

Track voices apply `master_gain_for_track(name)` (= `graph.master_levels()[name]`)
when synthesized — so **`mix [t_1: -6db]` does attenuate t_1** (verified-by-design,
matches what the DAW already does via `|> volume`). But the track voices do **not**
route through graph node 0, so the `master { … -> volume(0.3) }` FX chain is a
**no-op for track-based playback** — verified empirically: rendering the DAW's
structure with `master { mix [t_1: 0db] -> volume(0.3) }` gives the *same* peak
(0.5222) as no master block at all.

## What a real master FX chain would need

Route every DAW track through a single bus and put the FX on the bus and/or the
master:
```
bus master_bus { inputs: [t_1, t_2, …] -> eq(…) -> compress(…) -> limit(…) }
master { mix [master_bus: 0db] }
```
**Verified (2026-05-11): bus FX is also bypassed for track-based playback.**
Rendering `bus b { inputs: [t_1] -> lpf(200, 0.3) }` + `master { mix [b: 0db] }`
on a raw saw gives byte-identical peak AND rms to no-bus/no-master — if the lpf
were in the path the rms would collapse. And `bus b { inputs: [t_1] ->
volume(0.25) }` + `master { mix [b: 0db] }` rendered *silent* (the master mix
referenced bus `b`, which the track voices don't actually feed). So a real master
FX chain for the DAW needs a Lovelace runtime change: make `section`-played
track voices route their output through their declared bus's node chain (and the
master FX after that) instead of summing straight to the output. Until then,
**master FX is deferred** — only master *volume* (via per-track `|> volume`)
works.

## Smaller alternative if buses don't work

Keep master *volume* as-is; add a master *limiter only* by appending `|> ` ...
no — `limit` isn't a section-level track transform (only `volume`/`pan`/`transpose`
are). So even a master limiter needs the bus route. Defer the whole thing.
