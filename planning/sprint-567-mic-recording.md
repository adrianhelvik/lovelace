# Lovelace DAW — Sprint 567: Microphone recording

Sprints 536–566 gave the DAW a complete audio-clip pipeline: import a
WAV, see its waveform, edge-trim it, and route it through a per-clip
channel strip with volume / pan / inserts. But there was still no way to
get audio *into* the DAW from the DAW. A singer had to record vocals in
another app and import the resulting WAV.

This sprint records the microphone directly onto an audio track: arm a
track, hit the transport's Record button, sing, hit it again — the take
lands on the armed track as an audio clip, waveform and all, exactly like
an imported WAV.

## Behaviour

- **Arm a track** from its header context menu ("Arm for recording").
  One track is armed at a time; a copper dot on the transport's Record
  button shows something is armed.
- **Record button** (transport bar, next to Pause): starts capturing from
  the system default input device. While capturing it turns red and shows
  an `m:ss` elapsed timer with a soft pulse — legible from any view,
  consistent with the master-mute / play-state cues.
- **Punch-in**: if the transport is stopped when you hit Record, playback
  starts so the take is captured against a moving clock with existing
  material playing underneath. If it's already playing, capture rides the
  current position.
- **On stop**, the captured audio is written to a WAV and dropped on the
  armed track as an audio clip, placed at the beat where recording
  started and sized to the take's real duration (so the waveform fills the
  clip). Peaks load through the same `read_wav_peaks` path an imported
  clip uses.
- If no track is armed, recording falls back to the first non-group track
  (and arms it), so the button always does something sensible.

## Architecture

### Backend — `src-tauri/src/recording.rs`

The output engine already used `cpal` (`audio.rs`); recording reuses it
for input. A `Recorder` (managed Tauri state, alongside `AudioEngine`)
holds an optional in-flight capture.

Two commands:

- `start_recording(start_beat)` → `RecordInfo { sample_rate, channels }`.
  Opens the default input device at its **native** default format
  (commonly 48 kHz stereo — we record native rather than resampling, and
  report the rate back), and buffers captured frames.
- `stop_recording(dir?)` → `RecordResult { path, sample_rate, channels,
  duration_secs, start_beat, latency_hint_ms }`. Writes the buffer to a
  16-bit PCM WAV (via `lovelace::write_wav`, the exact format import
  reads) and returns where it landed.

A cpal input `Stream` is `!Send`, so it can't be stored in the shared
state and moved between the two commands. `start` spawns a capture thread
that builds the stream, plays it, and parks on a stop flag while the
audio callback appends frames into a shared `Vec<f32>`; any build/play
error is handed back over a one-shot channel so `start` reports failures
synchronously. All three cpal sample formats (F32/I16/U16) are converted
to `f32` in `[-1, 1]` on the way in.

Recordings co-locate with the saved project's folder when there is one
(the frontend passes `projectDir(projectPath)`); an unsaved project falls
back to `std::env::temp_dir()/lovelace-daw-recordings`.

### Frontend

- `project.ts`: `startRecording` / `stopRecording` command wrappers, the
  `RecordInfo` / `RecordResult` types, and `projectDir()`.
- `recordingClip.ts`: **pure** placement geometry (kept Tauri/Solid-free
  like `audioTrim.ts`) — turns a `RecordResult` into a `Clip` at the
  recorded start beat, sized to the recorded duration, with the
  `file("…")` expression and a name derived from the WAV.
- `App.tsx`: `armedTrackId` / `recording` / `recordElapsedMs` signals,
  `handleToggleRecordArm`, and `handleToggleRecord` (start → play →
  timer; stop → write → place clip → fetch peaks → toast).
- `TransportBar.tsx`: the Record button + red elapsed indicator
  (`.transport-button-recording` in `styles.css`).
- `TrackHeader.tsx` / `Arrangement.tsx`: the "Arm for recording" menu
  item and the armed-state plumbing.

## Latency

We do a simple, honest job: `start_beat` is the transport-clock position
at the instant `start_recording` runs, and the clip is placed there. We
do **not** compensate for round-trip I/O latency — the delay between a
sound reaching the mic and its samples arriving in the callback, plus any
output buffering the performer monitored against. On typical interfaces
this is a few milliseconds to a couple dozen; a recorded take will sit
slightly *late* against the grid by that amount.

The hook for fixing this is already in place and end-to-end:
`RecordResult.latency_hint_ms` (currently always `0.0`) flows through to
`recordedClip`, which subtracts it from the start beat (clamped at bar 0).
A future sprint can:

1. Measure input+output latency (cpal exposes buffer sizes; or a loopback
   calibration: play a click, record it, measure the offset), or expose a
   user "recording latency (ms)" preference.
2. Populate `latency_hint_ms` from that value.

No shape change to the command or the clip math is needed — only the
number. `recordingClip.test.ts` already covers the non-zero case.

## Permissions

macOS gates microphone access behind `NSMicrophoneUsageDescription`.
Added `src-tauri/Info.plist` (Tauri merges it into the bundle's plist) so
the OS shows the permission prompt on first capture instead of silently
denying it. First run will pop the standard "Lovelace DAW would like to
access the microphone" dialog.

## Tests

Unit-tested everything that doesn't need a live mic:

- **`recording.rs`** (Rust): recorded-WAV round-trip through
  `SampleData::load_wav` (header + peak envelope survive — a synthetic
  loud/silent buffer, no mic); `stop` without `start` is a clean error,
  not a panic; generated filenames are `.wav`.
- **`recordingClip.test.ts`** (Vitest): start-beat→bars placement,
  duration→length sizing, the 0.25-bar floor for tiny takes, the
  `latency_hint_ms` subtraction, and the bar-0 clamp.

`cargo test` (191 pass), `pnpm test` (101 pass), and `tsc --noEmit`
(clean) all green.

### Manual verification (needs a real mic — can't run headless)

1. `pnpm tauri dev` in `daw/`, approve the mic prompt on first record.
2. Add / select an audio track, open its header menu → "Arm for
   recording". Confirm the transport Record button shows a copper dot.
3. Hit Record. Confirm it turns red with a running `m:ss` timer and
   playback starts (punch-in).
4. Sing / speak, hit Record again. Confirm a new clip appears on the
   armed track at the playhead's start position, with a waveform, and
   that playing back reproduces the take.
5. Save the project first, then record again — confirm the WAV lands next
   to the project file (not in the temp dir).
6. Sanity-check timing against the grid; note the (uncompensated) latency
   for the future calibration pass above.
