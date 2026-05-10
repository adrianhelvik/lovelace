# Lovelace DAW — Sprint 18: Metronome

A click track during playback.

## Behaviour

- A `Metro` toggle in the transport bar. When on, playback mixes in a click —
  an accented `C6` on the first beat of each bar, a quieter `C5` on the others
  (each a 1/16-note pulse). The click runs at the song's BPM over the whole song.
- Because playback is a pre-rendered buffer, toggling the metronome while
  playing re-renders and restarts from the top; toggling while stopped takes
  effect on the next play.
- The metronome is transport state — it is **not** in the saved project, and
  **not** included in bounce/export.

## Implementation

- `daw/src-tauri/src/session.rs`: `Session::to_lace_with_metronome` (alongside
  `to_lace`, both delegating to a private `emit(metronome: bool)`). When on, it
  emits `synth s_metro { out = sine(@pitch) -> adsr(0.001, 0.03, 0, 0.02) }`, a
  `pattern p_metro` of clicks (`metronome_pattern_body`), `track t_metro`, and
  adds `t_metro:Nbars |> volume(0.5)` to the section. Tests: parseable emit,
  audible render, downbeat-accent pattern.
- `daw/src-tauri/src/lib.rs`: `transport_play(session, metronome: bool, …)`
  picks `to_lace_with_metronome` vs `to_lace`.
- `daw/src/transport.ts`: `metronomeEnabled` signal + `toggleMetronome(session)`
  (flips it; re-plays if currently playing); `play` passes the flag to the
  backend; extracted a shared `doPlay`.
- `daw/src/App.tsx`, `components/TransportBar.tsx`: the `Metro` button + wiring.

## Not done / follow-ups

- No count-in (pre-roll bars before recording — nothing to record yet).
- The click can't be retuned/replaced from the UI.
- Toggling while playing restarts playback (architecture is a pre-rendered
  buffer, not a live mixer).
