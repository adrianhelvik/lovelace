# Lovelace DAW — Sprint 575: Input monitoring (passthrough)

Sprints 567/569/572 let a singer arm a track, pick an input device, watch
a live input meter, count in, and record the microphone onto an audio
clip. But one thing was still missing, and it's the thing singers reach
for first: **you couldn't hear yourself.** The mic was captured and
metered, yet the samples never reached the speakers/headphones — you sang
into a void and checked the take afterwards.

This sprint closes that gap: **input monitoring** — the armed track's
input is mixed into the DAW's output so the singer hears themselves live,
behind a user toggle that defaults **off** (feedback risk on laptop
speakers).

## Behaviour

- **MON chip** sits next to the input meter in the transport, visible
  whenever a track is armed or a take is live. Click to toggle monitoring.
  Copper/outlined when on, dim when off; it pulses while monitoring is
  *actually audible* (toggled on **and** a live input stream is feeding
  it). The title spells out the feedback warning and tells you to use
  headphones.
- **Default OFF.** On a laptop the built-in mic and speakers form a
  feedback loop the instant monitoring turns on; we never start that
  unasked. The choice is **persisted** in the workspace `localStorage`
  blob (`monitorEnabled`, alongside `inputDeviceName` / `midiInputPort` /
  …), so a singer who wants it on with headphones sets it once.
- **Works while armed and through a take.** The monitor stream (armed) and
  the capture stream (recording) both feed the same passthrough, so the
  input never drops out at the count-in boundary — and the device is still
  opened only once (the sprint 572 invariant).
- **Audible with the transport stopped.** Monitoring is independent of
  playback: you hear your mic whether or not a song is rolling.

## Architecture

### A lock-free SPSC ring across two audio callbacks — `monitor.rs` (new)

The input runs on cpal's *input* callback (the parked capture thread in
`recording.rs`); the output runs on cpal's *output* callback (the engine
in `audio.rs`). Different threads, different clocks. We hand samples
across with a single-producer / single-consumer ring:

- **`SpscRing`** — `Box<[AtomicU32]>` (each slot an `f32`'s bits), power-
  of-two capacity, one slot reserved to disambiguate full from empty. The
  producer owns `head`, the consumer owns `tail`; a `Release` store of
  `head` publishes to the consumer's `Acquire` load. **No `unsafe`, no
  lock.** `push` returns `false` and **drops** on overflow — never blocks,
  never allocates. Capacity 8192 samples (~170 ms at 48 kHz) bounds the
  worst-case added latency if the reader ever stalls.
- **`MonitorBus`** — the shared state (`Arc`) both sides hold: the ring, an
  `enabled` `AtomicBool` (the user toggle), and an `input_rate`
  `AtomicU32`. `write_input(block, channels)` is the producer: while
  enabled, it mixes each interleaved frame down to mono (channel average)
  and pushes, breaking on a full ring. `set_enabled` clears the ring on
  **both** edges so a toggle never replays stale audio.
- **`LinearResampler`** — per-output-sample linear resampler owned by the
  single output callback (no synchronisation). `ratio = input_rate /
  output_rate` input samples consumed per output sample, interpolating
  between the two straddling inputs. `ratio == 1.0` degenerates to exact
  passthrough. Underrun pulls zeros → silence, not a click-loop.
- **`MonitorReader`** — the consumer handle (bus + resampler + output
  rate). `mix_into(data, channels)` resamples the mono input, applies a
  fixed `MONITOR_GAIN` (**1.0**, unity), **hard-clips to [-1, 1]**, and
  **adds** the result into every output channel. Disabled → no-op (and it
  forgets resampler state so a re-enable starts clean).

### Sample-rate mismatch — honest linear resample

Input and output devices routinely differ (48 kHz mic → 44.1 kHz output).
We do the simple, honest thing: a per-sample linear resampler on the
consumer side, documented as such. This is **not** a polyphase/windowed-
sinc resampler — for a monitoring path (already latency- and feedback-
bounded, never bounced to disk) the audible cost of linear interpolation
is negligible and the code stays trivially unit-testable.

### Safety / limiting

The monitor contribution is scaled by unity gain and hard-clipped to
[-1, 1] before it is summed into the output. The engine's master path
(`audio.rs`) has **no** limiter — it plays its render buffer as-is — so
monitoring does not pass through one either; the hard clip here is the
only guard, sized to bound a feedback loop rather than to sound polished.
Default-OFF is the real safety: a squeal never *starts* unasked.

### Wiring — no second device open (sprint 572 invariant preserved)

- `audio.rs` — `AudioEngine::new(app, monitor)` threads the shared bus in;
  the output callback runs `audio_callback(...)` (playback, unchanged)
  then `monitor_reader.mix_into(data, CHANNELS)` on top — so monitoring is
  audible even when the transport is stopped.
- `recording.rs` — `Recorder::start` and `InputMeter::start` take the
  `Arc<MonitorBus>`; each sets `input_rate` on open and calls
  `write_input` from its existing per-block closure (alongside the meter's
  `observe_block`). The same single stream that meters/records also feeds
  the monitor.
- `lib.rs` — one `MonitorBus` built in `setup`, cloned into the engine and
  managed as state; new `set_input_monitoring(enabled)` command;
  `start_recording` / `start_input_meter` pass the bus through.

### Frontend — `monitor` toggle

- `inputMeter.ts` — `monitoringEffective(monitorEnabled, armed, recording)`
  (pure): whether passthrough is actually audible now. Unit-tested truth
  table.
- `project.ts` — `setInputMonitoring(enabled)` command wrapper.
- `App.tsx` — `monitorEnabled` signal (persisted); an effect that pushes
  the flag to the backend on change (and `false` on cleanup); props into
  the transport.
- `TransportBar.tsx` — the MON chip (copper when on, pulsing when audible,
  feedback warning in the title).

## Tests

- **`monitor.rs`** (Rust, 13): `SpscRing` wraparound (FIFO across ~25
  index wraps), overflow-drop (full ring drops, earlier samples intact),
  empty-drain silence, `clear` discards residue; `LinearResampler` unity
  passthrough, ÷2 downsample, ×2 upsample midpoint interpolation, the real
  48k→44.1k ratio (bounded + monotone), underrun silence; `MonitorBus`
  gate + mono mixdown, toggle clears residue; `MonitorReader` end-to-end
  mix-into-all-channels with clip, and disabled = playback untouched.
- **`inputMeter.test.ts`** (Vitest): `monitoringEffective` truth table
  (off → never audible; on but no stream → silent ring; on + armed/
  recording → audible).

`cargo test` (220 lib + monitor pass), `pnpm test` / vitest (184 pass),
and `tsc --noEmit` (clean) all green.

### Manual verification (needs a real mic + **headphones** — can't run headless)

1. `pnpm tauri dev` in `daw/`; **put on headphones** (laptop speakers will
   feed back). Arm an audio track (header menu).
2. Confirm the `Mon` chip appears next to the input meter, dim (off).
3. Click `Mon` → it goes copper. Speak → confirm you now hear your voice
   through the headphones, and the chip pulses. Click again → monitoring
   mutes, chip dims, voice stops (meter still moves).
4. With monitoring on, hit Record and speak through a count-in → confirm
   you keep hearing yourself across the count-in boundary and through the
   whole take (the capture stream feeds the same ring — device opened
   once). Stop; with the track still armed, confirm monitoring resumes.
5. Stop the transport entirely (no song playing) → confirm you still hear
   your mic (monitoring is independent of playback).
6. Use a mic at 48 kHz with a 44.1 kHz output (or vice-versa) → confirm
   the passthrough sounds correct pitch/speed (the resampler matched the
   rates), not chipmunked or slowed.
7. Reload the app → confirm the monitor toggle state persisted.
8. Disarm the track → confirm the `Mon` chip disappears and monitoring
   stops.

## Latency

Monitoring adds the ring's fill plus the input+output callback buffers of
round-trip latency — audible as a slight slap-back on headphones,
inherent to software monitoring (hardware/direct monitoring on an
interface avoids it). We do not compensate; a singer who needs zero
latency uses their interface's direct monitor. The ring capacity bounds
the *worst* case (~170 ms) if the reader stalls; steady-state latency is
far lower.
