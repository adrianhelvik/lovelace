# Sprint 582 — Instant Play (streaming playback render)

## Goal

Kill the Play delay. Pressing Play used to block on a full-song pre-render before
a single sample was heard — **7.4 s** on this machine for the dense
`sketches/02_aurora_drop.lace` (12.1 s was sprint 581's number on its box).
Target: sound within a couple hundred ms of pressing Play, regardless of song
length.

## Architecture decision — (a) incremental chunked render

The renderer is **already resumable in the only sense that matters**:
`render_chunk_with_callback` (`src/lib.rs`) builds one `VM`, runs the program
once, then loops over the song emitting 256-sample blocks via
`audio.process(&mut block)`. That is a **single, continuous, stateful render** —
voices, effect tails, scheduled one-shots and the tempo map all live in the `VM`
and carry across every block boundary for free. There is no per-block restart.

So architecture **(a)** applies directly, and it is strictly better than the
fallback (b) cap-doubling from sprint 581: no wasted re-rendering of prefixes.
Because the chunks come from one render, sample *N* is bit-identical to sample
*N* of a one-shot `render_to_samples_with_base` — asserted by
`streaming_blocks_concatenate_to_full_render` (`src/lib.rs`) and by
`chunk_accumulator_starts_then_extends_and_ends` (reconstruct the exact stream).
There is therefore **no seam** between chunks — nothing to crossfade.

New runtime entry point `lovelace::render_to_blocks_with_base` — the streaming
twin of `render_to_samples_with_base`, driving the same render but handing each
block to a callback (return `false` to cancel).

## Backend — growing playback buffer

`daw/src-tauri/src/audio.rs`:

- **`filling: AtomicBool`** on `Shared`. While set, the audio callback that
  reaches the end of the (still-growing) buffer emits silence and **parks the
  cursor at the frontier** instead of stopping — a playhead that momentarily
  outruns the render underruns gracefully rather than ending the song. Cleared
  when the fill completes (`Cmd::EndFill`) → the callback then stops normally at
  the true end. (In practice the render frontier stays far ahead: chunk 1 renders
  in ~140 ms while covering 2 s of playback, and the whole 107 s song renders in
  ~7 s of the 107 s it takes to play — the frontier never gets caught.)
- **`Cmd::ExtendBuffer`** — appends a chunk by replacing the live buffer with the
  longer one (identical prefix ⇒ seamless; cursor + loop region untouched, no
  crossfade). Ignored if playback already stopped, so a stale append can't
  resurrect a dead buffer.
- **`Cmd::LoadAndPlay { filling }`** — the first chunk starts playback with
  `filling = true`; a plain (non-streaming) load passes `false`.
- **Render-generation counter** (`AtomicU64` on `AudioEngine`) — the cheap
  cancellation hook the task asked for. `begin_stream()` bumps it and hands back
  a `StreamHandle` carrying the epoch it was born into; the background render
  polls `handle.is_current()` between blocks and bails the instant a newer
  play / stop / swap bumps the counter. `stop()`, `swap_buffer()` and the plain
  `load_and_play()` (audition) all `cancel_streams()`, so nothing runs away.
- **`ChunkAccumulator` + `ChunkSink`** — the chunking/cancellation logic, split
  out so it is unit-testable with a mock sink (no audio device). Accumulates
  blocks to `STREAM_CHUNK_SECS` (2 s), starts on the first full chunk, extends on
  the rest, flushes the remainder + signals `EndFill` on finish — but only while
  still current, so a superseded stream never clobbers the newer one's state.

`transport_play` (`daw/src-tauri/src/lib.rs`) no longer blocks: it calls
`engine.begin_stream()` and spawns a background thread running `stream_render`,
returning immediately. `stream_render` drives `render_to_blocks_with_base`,
pushing chunks through the `StreamHandle`; render errors surface via
`transport://error`.

## Interactions

- **pause / seek / loop-set during fill** — unchanged commands; loop offsets are
  clamped to the current buffer length each callback, so a region ahead of the
  frontier simply resolves once the buffer grows past it.
- **live-edit mid-fill (sprint 581)** — composes. An edit while looping calls
  `transport_swap`, whose `swap_buffer()` bumps the generation (cancelling the
  fill) before crossfading in the loop-window render. A fresh Play after a
  structural edit calls `begin_stream()`, which likewise supersedes the old fill.
- **stop mid-fill** — `stop()` bumps the generation; the render thread sees
  `!is_current()` at the next block and returns. Bounded: the thread joins itself
  within one block (~6 ms) of the poll. `chunk_accumulator_cancels_when_superseded`
  proves the driver stops and leaves the newer stream's state untouched.

## Export / save

Untouched — `bounce_session`, `export_stems`, `audition_lace` still use the
full one-shot render. Streaming is playback-only.

## UI

`StateEvent` gains a `rendering` flag (true while filling); `transport.rendering()`
exposes it and it folds into the existing loop-button `animate-pulse` hint
(`reRendering || rendering`). The `total_samples` reported by each `ExtendBuffer`
grows as the frontier advances, so the timeline naturally reveals the rendered
range with no extra chrome. Playhead / waveform behaviour is otherwise unchanged.

## Measurements (release, this machine)

| Session | Audio | Full render (old Play delay) | **Time-to-first-sound (new)** |
|---|---|---|---|
| `sketches/02_aurora_drop.lace` | 107 s | 7415 ms | **136 ms** |

**54× faster to first sound**, comfortably under the 500 ms budget. First-sound
latency is independent of song length (it is just the cost of the first 2 s
chunk + one channel dispatch), so a 10-minute song starts just as fast.

## Verification

- **Rust runtime**: `streaming_blocks_concatenate_to_full_render` — streamed
  blocks are bit-identical to the one-shot full render (the no-seam guarantee).
- **DAW audio**: `filling_underrun_waits_instead_of_stopping` (underrun parks,
  stays playing, resumes seamlessly when the buffer grows, then ends once fill
  is done); `chunk_accumulator_starts_then_extends_and_ends` (start→extend→end,
  stream reproduced exactly); `chunk_accumulator_short_render_still_starts`
  (sub-chunk song still plays); `chunk_accumulator_cancels_when_superseded`
  (stop/swap mid-fill leaves no runaway + doesn't clobber the newer stream).
- `cargo test`: runtime 439 pass, DAW 232 pass. `pnpm test`: 237 pass.
  `tsc --noEmit`: clean.
- Tauri audio can't be driven headlessly; the growing-buffer + chunking logic is
  proven by the callback + accumulator tests and the measured render timings.

## Files touched

- `src/lib.rs` — `render_to_blocks_with_base` + bit-identity test.
- `daw/src-tauri/src/audio.rs` — `filling` flag + underrun handling,
  `Cmd::ExtendBuffer`/`EndFill`, `filling` on `LoadAndPlay`, render-generation
  counter, `StreamHandle`/`ChunkSink`/`ChunkAccumulator`, `rendering` on
  `StateEvent`, 4 tests.
- `daw/src-tauri/src/lib.rs` — streaming `transport_play` + `stream_render`,
  `Emitter` import, `STREAM_CHUNK_SECS`.
- `daw/src/types.ts` — `rendering?` on `TransportStateEvent`.
- `daw/src/transport.ts` — `rendering()` signal.
- `daw/src/App.tsx` — fold `rendering()` into the loop-button hint.

## Limits / follow-ups

- Chunk size is a fixed 2 s. A smaller first chunk would shave the already-tiny
  latency further but risks an underrun on a pathologically slow render; 2 s is a
  safe default well under budget.
- If a render is genuinely slower than realtime (frontier caught by playhead),
  playback underruns to silence and self-heals when the next chunk lands — no
  crash, but audible gaps. No such session exists today (~14× realtime headroom).
- Loop-while-filling clamps a region ahead of the frontier until it fills; fine
  for the normal "play from top" case, momentarily odd only if you arm a
  far-future loop the instant you press Play.

## Post-mortem — sprint 582.1 (the regression the tests missed)

Live testing (2 tracks, 33 notes, 11 bars, 120 BPM) surfaced three symptoms:
playback stopped ~0.5 s in, the audio was **scrambled** during that first run,
and **every subsequent Play was silent**. All four sprint-582 tests were green.

### Root cause — one contract mismatch

`ChunkAccumulator` emitted **delta** chunks: `push`/`finish` did
`std::mem::take(&mut self.acc)` and handed the sink *only the newly-produced
tail*. But `Cmd::ExtendBuffer` (and the callback's underrun-park logic) **replace
the live buffer wholesale**, relying on each new buffer *containing the previous
one as a prefix* while the cursor keeps its absolute position. So:

- chunk 1 (`start`) loaded seconds 0–2 and played correctly;
- chunk 2 (`extend`) **overwrote** the buffer with *only* seconds 2–4, placed at
  index 0, while the cursor kept advancing on the old timeline → it read the
  wrong samples → **scrambled audio**;
- each later chunk overwrote again; when the render finished, the live buffer was
  just the short final remainder, the cursor was already past its end and
  `filling` was cleared → the callback hit end-of-buffer and **stopped early**;
- the leftover buffer was that stray remainder, so the frontend's unchanged-session
  **resume** path replayed a fragment (or nothing) → **silent subsequent plays**.

### The fix

`ChunkAccumulator` now keeps the full render in `acc` (never truncated) and emits
**cumulative snapshots** (`acc.clone()` up to a `sent` watermark) — each `start`/
`extend` buffer is a strict prefix-superset of the last, exactly what
`ExtendBuffer`'s replace-and-keep-cursor semantics require. No engine change; the
architecture is untouched.

### What the tests idealized away

- `chunk_accumulator_starts_then_extends_and_ends` asserted the *emitted deltas
  concatenate* to the stream — it treated the sink as an **appending** sink and
  never fed the chunks through the real `Cmd::ExtendBuffer`, which **replaces**.
- `filling_underrun_waits_instead_of_stopping` hand-fed the callback *cumulative*
  buffers (`[1,2,3,4]` → `[1,2,3,4,5,6]`), so it silently assumed the very
  contract the accumulator violated.
- No test connected the accumulator's output to the engine's buffer semantics, and
  none drove a second Play — so the resume-replays-garbage symptom was invisible.

### New tests (sprint 582.1)

- `accumulator_over_engine_semantics_reconstructs_full_stream` — drives the
  accumulator through a `ReplaceSink` that mirrors the real `LoadAndPlay`/
  `ExtendBuffer`/`EndFill` handling, drains `audio_callback`, and asserts the
  *played* samples reconstruct the full input. Fails on the delta bug (plays only
  the last chunk, `[33..40]`), passes on the fix.
- `streamed_render_reconstructs_oneshot_render_bit_identical` — runs a real
  `render_to_blocks_with_base` through the accumulator + engine semantics in
  `stream_render`'s exact order and asserts the reconstructed live buffer is
  bit-identical to the one-shot `render_to_samples_with_base`.
- `chunk_accumulator_starts_then_extends_and_ends` updated to assert the
  prefix-superset invariant (each snapshot extends the previous) instead of delta
  concatenation.

### Verification

`cargo test`: runtime 439 pass, DAW 234 pass (+2). `pnpm test`: 237 pass.
`tsc --noEmit`: clean.
