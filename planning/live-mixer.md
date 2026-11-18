# Live mixer

**Goal: fader, pan, mute, solo and master moves are audible while the song plays, and playback sounds the same as export.** This is item 1.5 of `daw-ux-overhaul.md`, done the full way.

## What was wrong

- Play rendered the whole song, mixer included, into one stereo buffer. The audio callback only copied that buffer, so a mixer move needed a re-render.
- The track fader was emitted as `|> volume(x)`. In the language that scales note velocity before the track's effects. Above 1.0 it was clamped, and velocity-sensitive synths changed tone.
- Master volume and mute were folded into every track's velocity. Mute and solo removed tracks from the program.

## The shape

```
 per DAW track                          live, in the audio callback
 ┌──────────────────────┐              ┌─────────────────────────────────────────────┐
 │ stem engine           │  stem store  │ Mixer                                       │
 │ (track alone, fader 1,│ ───────────▶ │  strip: gain, pan, mute, solo  (10 ms ramp) │
 │  its insert FX)       │  BFP16/f32   │  mix engine: buses, sends, ducks,           │
 └──────────────────────┘              │              master mix, master FX           │
   render thread, runs ahead            │  master gain, pan, mute (10 ms ramp)        │
                                        │  soft clip                                  │
                                        └─────────────────────────────────────────────┘
```

**Stem.** One DAW track rendered alone: its instrument, notes, audio clips and insert FX. Fader at 1, pan centred, no sends, no buses, no master FX, no soft clip. Built by `mixdown::stem_session`, compiled by the normal emitter and engine.

**Mix program.** The session with every track replaced by a silent input track (same names, same lane count), with buses, sends, ducks and the master block kept. Built by `mixdown::mix_session`. Imported `.lace` bus, duck, send and master code goes in verbatim, as before.

**Mixer** (`src/audio/mixer.rs`, lovelace crate). Owns the compiled mix program. On construction each input track's voice pool is swapped for a `StemInput` node, a stereo source fed from outside the graph. Per block the mixer:

1. applies each strip's gain and pan to its stem, with a linear 10 ms ramp toward the target,
2. injects the result into the strip's `StemInput`,
3. runs the mix engine: routing, bus FX, ducks, master mix matrix, master FX,
4. applies master gain and pan (ramped) after master FX, then the soft clip.

Mute, solo and `solo_defeat` resolve inside the mixer. A strip is audible when it is not muted, and either nothing is soloed, it is soloed, or it has `solo_defeat`. An inaudible strip ramps to 0.

Pan is the engine's existing law for stereo sources: mid/side placement with constant-power gains. A centred stereo stem passes unchanged.

Volume and pan automation become curves in frames, evaluated once per block and smoothed by the same ramp. Per-section volume and pan overrides become step curves. Automation of bus and master FX stays in the mix program; it is evaluated against transport time (`TimelineParamProcessor`), so it follows a seek.

## One rule for playback and export

- **Bounce and stem export** run the stem engines and the mixer block by block in one thread. Stems are never stored. `mixdown::render_mix`.
- **Playback** runs the stem engines on render threads into stem stores, and the mixer in the audio callback. `audio::LivePlayer`.

Both call `Mixer::process` with the same blocks. With f32 stem storage they are bit-identical. With BFP16 storage they differ by the 16-bit quantisation of the stems (below -90 dB of each block's peak).

## Memory

12 tracks x 3 minutes x 44.1 kHz x 2 channels:

| Format | Size | Quality |
|---|---|---|
| f32 | 762 MB | exact |
| BFP16: 16-bit samples, one f32 scale per channel per 256 frames | 381 MB | ~96 dB below each 5.8 ms block's peak, no clipping at any level |

**The store picks f32 when the song fits the 400 MB budget, BFP16 otherwise.** Most sessions stay exact. Streaming a bounded window ahead of the playhead was rejected: the engines cannot seek, so a seek to minute 2 would wait for a re-render of minutes 0 to 2.

Stems live in fixed-size chunks behind `OnceLock`. The render thread sets each chunk once. The callback reads without locks.

## Threads

| Thread | Work |
|---|---|
| UI command (`transport_play`, `transport_set_mix`) | builds stem and mix programs, diffs them against the cache, starts render threads, sends commands |
| one render thread per changed stem | compile, render 256-frame blocks into the store, stop when cancelled |
| mix compile (on the command thread) | compile the mix program into a `Mixer` |
| audio callback | drain commands, read stems at the cursor, `Mixer::process`, metronome, preview, monitor, meters |
| retire thread | drops old mixers and stems, so the callback never frees memory |

**Caching.** Each stem is keyed by its own `.lace` text. A stem session holds one track, so its text does not change when another track changes. A mixer-only edit changes no stem and no mix program, so Play after it only sends new parameters. The mix engine is keyed by the mix program text. While it is unchanged, the live mixer and its FX state are kept.

## Transport

- **Seek** moves the cursor. The mixer's clock follows, so automation is right. FX state (reverb tails, compressor envelopes, duck envelopes) carries on from before the seek, as in a hardware desk.
- **Loop** wraps the stem read position. The mixer keeps running across the wrap, so a bus reverb tail rings into the next pass.
- **Pause** stops the callback from advancing. Nothing is lost.
- **Underrun.** When a stem still rendering has not reached the cursor, the callback outputs silence and waits, as streaming playback did before.
- **Edit while playing.** A changed stem renders in the background. The old stem keeps playing until the new one passes the cursor, then they crossfade over 5 ms.

## Meters

The mixer measures each strip's post-fader peak per block. The callback publishes them next to the master level, so track meters follow live fader moves without the separate per-track renders of `analyze_levels`.

## Known limits

- The mix program runs at the song's base tempo. Bus and master FX automation in a song with tempo changes uses that tempo for bar positions.
- The `.lace` text view still writes the fader as `|> volume(x)`, which in the language scales velocity. Making the text match playback needs a post-FX track gain in the language. This is a product decision.
- `AudioEngine::process` allocates small vectors per block in its bus code. It already ran in the callback for note preview. Making it allocation-free is separate work.
