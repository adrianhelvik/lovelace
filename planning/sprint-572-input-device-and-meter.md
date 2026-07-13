# Lovelace DAW — Sprint 572: Input device picker + live input meter

Sprints 567/569 let a singer arm a track, count in, and record the
microphone straight onto an audio clip. But capture always used the
*system default* input, and there was no feedback before a take — you
couldn't tell whether the mic was even registering, or which interface
the OS had picked. A singer had to record blind and check afterwards.

This sprint closes that gap: **choose the input device**, and **watch a
live input meter** while the track is armed (and through the take).

## Behaviour

- **Device picker** lives on the Record button's right-click menu, below
  the count-in choices (same menu the count-in preference already uses).
  A separator, an "Input device" header, then every enumerated input —
  the host default tagged `(default)`, the active one checked. The list
  re-enumerates each time the menu opens, so a just-plugged-in interface
  shows up. Picking one persists it (see below).
- **Input meter**: a compact horizontal peak bar (`in ▮▮▮▮`) appears in
  the transport next to the Record button whenever a track is **armed**
  or a take is live. Green → amber → red gradient, solid red near
  clipping — the same scale (`sqrt`) and colours as the mixer's `Meter` /
  `MeterBarV`, so every meter in the DAW reads consistently. A peak-hold
  decay keeps it smooth between polls; the tooltip shows the linear peak,
  dBFS, and the active device name.
- **Fallback**: if the chosen device is gone (unplugged) when you hit
  Record, it falls back to the host default, then the first available
  input — the button always does something sensible.

## Architecture

### Reusing one stream, never opening the device twice

Some drivers treat an input device as exclusive, so opening it twice
(monitor + capture) fails. The design keeps a single shared, lock-free
`InputLevel` (an `AtomicU32` holding the latest block peak as `f32`
bits). Exactly one input stream is ever live and writes to it:

- **Armed, not recording** → a lightweight *monitor* stream (`InputMeter`)
  runs and feeds `InputLevel`.
- **Recording** → `start_recording` stops the monitor first, and the
  *capture* stream feeds the very same `InputLevel` while it buffers the
  take. On stop, if the track is still armed the frontend re-opens the
  monitor.

The frontend polls `get_input_level` at ~30 Hz and applies its own
peak-hold decay, so the backend just overwrites with the freshest block
peak (no decay state to synchronise).

### Backend — `src-tauri/src/recording.rs`, `lib.rs`

- `InputLevel` — shared peak (`observe_block` / `load` / `reset`), unit-
  tested for block-peak tracking and reset.
- `resolve_device_name(requested, available, default)` — **pure** fallback
  order (requested-if-present → default → first → none), unit-tested. Used
  by `open_input_device`, so the tested logic is the logic that runs.
- `list_input_devices()` → `Vec<InputDeviceInfo { name, is_default }>`.
- `build_input_stream_with<F: FnMut(&[f32])>` — the old
  `build_input_stream` generalised over a per-block closure, so recording
  (buffer + meter) and metering (meter only) share the F32/I16/U16
  conversion path.
- `InputMeter` (managed Tauri state) — `start(device?)` / `stop` /
  `level` / `shared_level`. Same `!Send`-stream capture-thread pattern as
  the recorder; re-opening the same device is a no-op.
- `Recorder::start` gains `device_name` + a `shared_level` it feeds during
  the take. `start_recording` stops the meter and hands it
  `meter.shared_level()`; `stop_recording` drops the level to silence.
- New commands: `list_input_devices`, `start_input_meter`,
  `stop_input_meter`, `get_input_level`.

### Frontend — `inputMeter.ts` (new), `project.ts`, `App.tsx`, `TransportBar.tsx`

- `inputMeter.ts` — **pure**, Tauri/Solid-free: `meterFillFraction`,
  `meterIsClipping`, `inputLevelDb`, `decayLevel` (peak-hold), the
  `meterActive` / `backendMeterActive` state machine, and
  `activeInputDevice` (the frontend mirror of the backend's
  `resolve_device_name`, so the checked item reflects what would open).
- `project.ts` — `listInputDevices` / `startInputMeter` / `stopInputMeter`
  / `getInputLevel` wrappers + `InputDevice`; `startRecording` gains a
  `device` arg.
- `App.tsx` — `inputDeviceName` / `inputDevices` / `inputLevel` signals; a
  `backendMeterActive`-gated effect that opens/closes the monitor stream;
  a `meterActive`-gated ~30 Hz poll with `decayLevel`; device passed into
  `startRecording`.
- `TransportBar.tsx` — the device picker in the Record context menu and
  the horizontal input meter (shown while armed/recording).

### Persistence

The chosen device name rides in the workspace `localStorage` blob
(`inputDeviceName`, alongside `showMixer` / `pixelsPerBeat` / …) — the
DAW's existing settings channel — restored on load and saved on change.

## Tests

- **`recording.rs`** (Rust): `resolve_device_name_fallback_order` (the
  full requested → default → first → none order, incl. an unplugged
  device) and `input_level_tracks_block_peak` (block peak, quieter-block
  overwrite, reset). Existing recorder/count-in tests unchanged.
- **`inputMeter.test.ts`** (Vitest): `meterFillFraction` (sqrt + clamp),
  `meterIsClipping` (threshold), `inputLevelDb` (dBFS + −∞),
  `decayLevel` (rise instant / fall gradual / clamp), the meter state
  machine (`meterActive` / `backendMeterActive` truth tables), and
  `activeInputDevice` (the fallback mirror).

`cargo test` (198 pass), `pnpm test` (153 pass), and `tsc --noEmit`
(clean) all green.

### Manual verification (needs a real mic — can't run headless)

1. `pnpm tauri dev` in `daw/`; arm an audio track (header menu).
2. Confirm the compact `in ▮▮▮▮` meter appears next to Record and moves
   when you speak — before recording anything.
3. Right-click Record → confirm the *Input device* section lists your
   inputs, the default tagged `(default)`, one checked. Pick a different
   one; confirm the meter now follows *that* device.
4. Unplug the selected interface, hit Record → confirm it falls back to
   the default (records, no error).
5. Hit Record and confirm the meter keeps moving through the take (the
   capture stream feeds it — the device is not opened twice). Stop; with
   the track still armed, confirm the monitor meter resumes.
6. Speak loudly enough to clip → confirm the bar goes solid red near full
   scale.
7. Reload the app → confirm the chosen device is still selected (checked)
   in the menu.
8. Disarm the track → confirm the meter disappears and the monitor stream
   stops.
</content>
