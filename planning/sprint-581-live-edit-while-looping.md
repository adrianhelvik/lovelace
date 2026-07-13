# Sprint 581 — Hear edits while the loop spins (live re-render + seamless hot-swap)

## Goal

While the transport loops a section, make **any** edit — a piano-roll note, a
velocity, a filter drag, a mixer fader, a macro knob — audible on the *next pass*
of the loop **without** stopping and replaying. "Ideas at your fingertips",
Ableton/FL-style.

## The problem

Playback pre-renders the whole song to one interleaved buffer and plays it
(`Cmd::LoadAndPlay` in `daw/src-tauri/src/audio.rs`). The audio callback just
walks that buffer, wrapping at the loop offsets. Consequently every edit was
**inaudible until the user hit stop and played again** — the buffer in the engine
was frozen at whatever the session looked like when Play was pressed. A new
session object forced a full re-render only on the next `transport_play`.

## Perf reality check (this drove the whole design)

Measured `render_*_to_samples` in **release** mode:

| Session | Audio length | Full-song render | Loop-window (cap 8 s) |
|---|---|---|---|
| `scary_monsters_inline.lace` | 22.7 s | **80 ms** | **27 ms** |
| `sketches/02_aurora_drop.lace` | 107 s | **12.1 s** | **714 ms** |

A full-song re-render on every edit is a non-starter — a dense sketch takes
**12 seconds**. The renderer's cost scales with the *rendered* length, and it
extends to the full scheduled song tail regardless of the requested duration
(`render_chunk_with_callback`, `include_scheduled_tail = true`).

**Decision: when looping, render only the loop window.** Because every render
starts at `t = 0` at a fixed tempo, sample *N* denotes the **same musical
instant** in any render of the session. So a render *capped* at the loop end
shares absolute sample coordinates with the full-song buffer already playing —
the loop offsets and the playhead cursor stay valid, and the position maps by
**identity** across the swap. Capping cut the worst case from 12.1 s to 714 ms
(17×), and typical loops to tens of ms — comfortably under the ~500 ms budget,
and it runs off the UI thread.

New entry point `lovelace::render_to_samples_with_base_capped`
(`src/lib.rs`) = `render_to_samples_with_base` with `include_scheduled_tail =
false`, so `duration_seconds` (set to the loop end) is a hard cap.

## Backend — seamless crossfaded hot-swap

New `Cmd::SwapBuffer { buffer, sample_rate, channels }` +
`AudioEngine::swap_buffer` (`daw/src-tauri/src/audio.rs`).

- **Control thread**: if playing with a buffer loaded, it queues a `PendingSwap`
  (new buffer + the current cursor, frame-aligned and clamped) rather than
  replacing the buffer outright. Loop region is untouched (absolute offsets,
  shared coordinate space). Not playing ⇒ falls back to a plain load.
- **Audio callback** performs the swap so there is no click/pop and no control-
  thread stall: it runs a **~5 ms equal-power crossfade** (`XFADE_FRAMES = 220`,
  gains `cos(t·π/2)` / `sin(t·π/2)`) from the old buffer into the pending one,
  both advancing through the same loop region. When the fade completes it commits
  the pending buffer as the live one and moves the cursor to the new read head.
  The fade may span several callbacks (state lives in `PendingSwap`, mutated in
  place); if the buffer lock is momentarily contended at commit time it retries
  next callback while already playing the new buffer at full gain — no glitch.

Position mapping is identity-clamp (see above). Proportional-by-time is the
degenerate fallback only relevant if the two buffers had a *different* time base
(e.g. a mid-loop tempo change) — out of scope here since both renders share the
session tempo; the crossfade masks any residual sub-5 ms discontinuity.

New Tauri command `transport_swap` (`daw/src-tauri/src/lib.rs`): emits + renders
the session **capped at the loop end** on a `spawn_blocking` thread (UI stays
responsive), then calls `engine.swap_buffer`.

## Frontend — debounced background swap, drop-stale

`daw/src/liveEdit.ts` (framework-free, unit-tested):

- `createDebouncer(delayMs, fn)` — trailing-edge debounce (200 ms) so a drag
  emitting a burst of `setSession` calls collapses to one render.
- `createSwapScheduler(run)` — a generation counter that **serialises** renders
  and **drops stale** ones: at most one render in flight; if edits arrive during
  a render, exactly one catch-up run serves the *newest* generation and the
  intermediate ones are never rendered.

Wiring in `App.tsx`: a `createEffect` subscribes to `session()` (transport
state/loop read `untrack`ed so it fires on *edits*, not on play/stop). When
**playing and looping**, it triggers the debouncer → scheduler → `transport.
liveSwap(session, loopEndBeat)`. `liveSwap` (in `transport.ts`) invokes
`transport_swap` and then invalidates the cached render (the engine now holds
only the loop window, so a later Play must re-render the full song).

Edits **while stopped** are unchanged — the next Play re-renders as before.
Live-swap engages **only while looping**, exactly where the loop-window cap makes
it cheap; a full-song live-swap would reintroduce the 12 s worst case.

## UI

`TransportBar` gains a `reRendering` prop that puts a subtle `animate-pulse` on
the loop button while a background render+swap is in flight. Non-essential — the
core deliverable is audio, not chrome.

## Verification

- **Rust** (`audio.rs` tests): `swap_preserves_position_and_commits_after_crossfade`
  (position preserved, buffer committed, every output sample stays inside the
  crossfade envelope ⇒ no click), `swap_is_continuous_no_discontinuity` (ramp
  buffer ⇒ no positional jump between consecutive samples),
  `swap_preserves_loop_region_across_fade` (loop offsets survive the swap,
  playback keeps looping), `swap_falls_back_to_load_when_stopped`.
- **Frontend** (`liveEdit.test.ts`, vitest fake timers): debounce trailing-edge +
  coalescing + cancel; scheduler drops stale generations and never overlaps runs.
- Render-time numbers above measured with a throwaway `#[ignore]` bench (removed).
- `cargo test` (228 pass), `pnpm test` (237 pass), `tsc --noEmit` clean.
- Tauri audio can't be driven headlessly; the render→swap math is proven by the
  Rust callback tests (mid-callback swap, envelope + continuity assertions) and
  the measured capped-render timings rather than a live audio capture.

## Files touched

- `src/lib.rs` — `render_to_samples_with_base_capped`.
- `daw/src-tauri/src/audio.rs` — `PendingSwap`, `Cmd::SwapBuffer`,
  `AudioEngine::swap_buffer`, crossfade in the audio callback, 4 tests.
- `daw/src-tauri/src/lib.rs` — `transport_swap` command + handler registration.
- `daw/src/liveEdit.ts` + `liveEdit.test.ts` — debouncer + swap scheduler.
- `daw/src/transport.ts` — `liveSwap` on the transport API.
- `daw/src/App.tsx` — live-swap effect (debounce + scheduler), `reRendering` hint.
- `daw/src/components/TransportBar.tsx` — `reRendering` prop → loop-button pulse.

## Limits / follow-ups

- Live-swap is loop-only. Editing during non-looped playback still waits for the
  next Play (a full-song background swap would risk the 12 s worst case).
- Loops late in a long song render `0..loop_end`, i.e. more than just the window;
  a true windowed render (engine seek-to-`loop_start`) would tighten this but the
  renderer has no start-offset entry point yet.
- Crossfade is fixed 5 ms; fine for param + note edits. Structural edits that
  shift the loop end mid-flight rely on the identity-clamp + fade to stay safe.
