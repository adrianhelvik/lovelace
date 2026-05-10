# Lovelace DAW — Sprint 15: Loop region

Adds a playback loop region to the arrangement.

## Behaviour

- **Set**: drag horizontally on the ruler to mark a region (snapped to whole
  bars). A plain click on the ruler still seeks. Dragging always (re)enables
  looping.
- **Toggle / clear**: a `Loop N–M` button in the transport bar toggles looping
  on/off; a `✕` next to it clears the region. Bare `L` toggles looping.
- **Playback**: the backend renders the whole song as before; the audio engine
  wraps the playback cursor from `loop_end` back to `loop_start` instead of
  stopping. An empty/inverted region (or a region clamped to nothing by the
  rendered buffer length) just disables looping.
- **Persistence**: the loop region is transport/UI state — it is *not* saved in
  the `.lvld` project file, and is cleared on New/Open.

## Implementation

- `daw/src-tauri/src/audio.rs`: `Shared` gains `loop_enabled` / `loop_start` /
  `loop_end` atomics (interleaved-sample offsets); `audio_callback` wraps the
  cursor; `Cmd::SetLoop` + `AudioEngine::set_loop`. Five unit tests cover the
  wrap, the empty-region and clamp-to-buffer cases, and the disabled fall-through.
- `daw/src-tauri/src/lib.rs`: `transport_set_loop(enabled, start_beat, end_beat,
  bpm)` — beats→samples like `transport_seek`, but rounded to whole sample
  frames so L/R stay aligned across the wrap.
- `daw/src/transport.ts`: `loopEnabled` / `loopRegion` signals (region in
  beats), `setLoopRegion` / `toggleLoop` / `clearLoop`. The loop is pushed to
  the backend after every `transport_play` (so it is re-applied to a fresh
  render) and whenever it changes.
- `daw/src/components/Ruler.tsx`: mousedown→drag detection (3 px threshold);
  short press = seek, drag = set loop; draws the bracket (dimmed when disabled).
- `daw/src/components/Arrangement.tsx`: faint band over the lanes for the region.
- `daw/src/components/TransportBar.tsx`: the `Loop`/`✕` controls.

## Not done / follow-ups

- Loop snaps to whole bars only (not beats or 1/16).
- No crossfade at the loop seam — a note sustaining across `loop_end` will click.
- No "loop to selection" / numeric loop entry.
- Loop region not persisted in the project file.
