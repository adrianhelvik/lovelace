# Lovelace DAW — Sprint 573: Live MIDI keyboard input

Every recording path so far captured *audio*: arm a track, count in, sing into
the mic, get an audio clip (sprints 567–572). But the DAW's own instruments —
the synths you sculpt in the piano roll — had no live way in. `midi.rs` only ever
*exported* Standard MIDI Files. There was no way to plug in a controller, hear
the armed track's instrument under your fingers, and play a part in.

This sprint adds **live MIDI keyboard input**: play an attached controller and
hear the armed track's instrument (velocity-sensitive, polyphonic); hit Record
and the played notes are captured — quantize-free — into a MIDI clip on that
track.

## Behaviour

- **Live play**: while a track is **armed** (the same arm the mic uses — its
  header menu), playing a connected MIDI controller sounds *that track's
  instrument* — its oscillator, filter, and ADSR, exactly as the piano-roll note
  preview reproduces them (sprints 542+). Velocity-sensitive; polyphonic; each
  note sustains until its note-off. Nothing armed → nothing plays.
- **The arm rule (mic ↔ MIDI unified)**: one arm, one target track. An armed
  track captures **whatever you play** — a MIDI clip from the controller *and/or*
  an audio clip from the mic, each landing as its own clip. In practice you play
  one or the other; if you somehow do both in a take, you get both clips. This
  keeps the mental model identical to before ("arm the track you're recording
  onto") without forcing a track "type" the model doesn't have.
- **Recording**: with the transport in Rec on an armed track, played notes are
  timestamped against the transport clock and, on stop, become a MIDI clip. It
  reuses the **count-in** machinery verbatim: capture (and thus note timestamps)
  begins at the count-in boundary, which is the clip's origin. **Quantize is
  off** — exact beats are stored; the piano roll's existing quantize tooling can
  tidy the take afterwards.
- **Port picker**: the Record button's right-click menu gains a **MIDI input**
  section below the audio Input-device section (sprint 572's pattern) — every
  enumerated port, the active one checked. Re-enumerated each time the menu
  opens, so a just-plugged-in controller shows up. The choice persists.
- **Activity indicator**: a small copper dot next to Rec (shown while armed)
  brightens for a beat on each incoming note — instant "yes, it's receiving"
  feedback without a meter.

## Architecture

### Backend — `src-tauri/src/midi_input.rs` (new), `lib.rs`, `Cargo.toml`

`midir = "0.10"` provides cross-platform MIDI input (CoreMIDI / ALSA / WinMM).

- `parse_midi_message(&[u8]) -> Option<MidiEvent>` — **pure**, unit-tested. Maps
  `0x9n`/`0x8n` status bytes into a lean `Copy` `MidiEvent { kind, note,
  velocity, channel }`; a note-on with velocity 0 becomes a note-off (the
  running-status convention); non-note messages return `None`. Data bytes are
  masked to 7 bits.
- `resolve_midi_port(requested, available) -> Option<String>` — **pure**,
  unit-tested fallback (requested-if-present → first → none), mirroring
  `resolve_device_name`.
- `list_midi_inputs() -> Vec<String>` — enumerate port names.
- `MidiListener` (managed Tauri state) — `start(app, port?)` / `stop`. A
  `MidiInputConnection` is `!Send` on some backends, so — exactly like
  `recording.rs`'s `!Send` cpal stream — the connection is built **inside a
  dedicated thread** that parks on a stop flag and drops it on stop. The managed
  state holds only the stop flag + join handle. Re-opening the same port is a
  no-op; switching ports tears the old connection down first.
- **Lean callback**: the MIDI callback parses three bytes and calls
  `app_handle.emit(MIDI_EVENT, ev)` — no allocation, no locking, no synthesis.
  All voicing/capture logic lives on the frontend.
- New commands: `list_midi_inputs`, `start_midi_input`, `stop_midi_input`.
  Events ride the existing `core:default` event capability (same channel
  `transport://*` already uses), so no capability change was needed.

### Frontend — `midiInput.ts` (new), `project.ts`, `App.tsx`, `TransportBar.tsx`

- `midiInput.ts` — **pure**, Tauri/Solid-free, the unit-tested core:
  - `midiVelocityToUnit` (0..127 → 0..1, matching the SMF mapping);
  - `activeMidiPort` (frontend mirror of `resolve_midi_port` for the check mark);
  - `pairMidiNotes(events, startBeat, endBeat)` — the meat: turns a rolling
    stream of beat-stamped events into `Note[]` positioned relative to the clip
    origin. Overlapping same-pitch notes pair **LIFO** (trills / re-triggered
    keys); dangling note-offs are ignored; notes still held at stop close at the
    clip end; zero-length taps clamp up to a 1/64-note; pre-origin stragglers
    clamp to 0.
  - `recordedMidiClip(...)` — builds the clip (placed at the origin bar, sized up
    to whole bars that cover the take, min 1 bar); mirrors `recordedClip`'s shape
    so both recording flows yield clips the arrangement handles identically.
- `project.ts` — `listMidiInputs` / `startMidiInput` / `stopMidiInput` wrappers
  (all swallow the IPC error outside Tauri).
- `App.tsx`:
  - `midiInputs` / `midiInputPort` (persisted) / `midiActive` signals; an
    App-owned `createNotePreview()` voice bank for live play (separate from the
    piano roll's, which only sounds while that view is open).
  - A `createEffect` points the preview at the armed track's instrument; another
    opens/closes the MIDI port with the arm (mirroring the mic monitor).
  - A `midi://event` listener voices each note through the preview (a `heldMidi`
    pitch→velocity map reconciled via `setSounding`, so it's polyphonic and
    note-off releases exactly one pitch) and, while `recording()`, pushes a
    transport-beat-stamped event into the take buffer.
  - `stopRecordingAndPlace` now places a MIDI clip and/or an audio clip — a mic
    error no longer discards a MIDI take, and the "captured nothing" warning only
    fires when neither produced a clip.
- `TransportBar.tsx` — the MIDI-input section in the Rec context menu and the
  copper activity dot.

### Persistence

The chosen MIDI port rides in the workspace `localStorage` blob
(`midiInputPort`, alongside `inputDeviceName`) — restored on load, saved on
change.

## Tests

- **`midi_input.rs`** (Rust, 6): `parse_midi_message` across note-on, velocity-0
  note-off, note-off, non-note messages, truncated messages, and 7-bit masking;
  `resolve_midi_port` fallback order.
- **`midiInput.test.ts`** (Vitest, 19): `midiVelocityToUnit`, `activeMidiPort`,
  the full `pairMidiNotes` matrix (simple pair, LIFO overlap, held-at-stop,
  dangling off, zero-length clamp, pre-origin clamp, chord independence, empty),
  `midiTakeLengthBeats`, and `recordedMidiClip` (placement + whole-bar sizing +
  null-on-empty).

`cargo test` (204 pass), `pnpm test` / vitest (172 pass), and `tsc --noEmit`
(clean) all green.

### Manual verification (needs a MIDI controller — can't run headless)

1. `pnpm tauri dev` in `daw/`; plug in a MIDI keyboard.
2. Arm a synth track (its header menu). Right-click Record → confirm the **MIDI
   input** section lists your controller, one checked.
3. Play keys → confirm you hear the armed track's instrument (sculpt its filter/
   ADSR in the piano roll and confirm the live tone changes), that chords sound
   polyphonically, and that the copper dot next to Rec blinks per note.
4. Set a 1-bar count-in, hit Record, play a phrase after the count-in, hit Stop →
   confirm a MIDI clip lands on the armed track at the playhead, its notes at the
   pitches/rhythm you played (open it in the piano roll).
5. Disarm the track → confirm live play goes silent and the dot disappears.
6. Reload the app → confirm the chosen MIDI port is still checked.

## Not in scope (documented, deferred)

- **Non-note messages**: CC (mod wheel / sustain pedal), pitch-bend, aftertouch
  are parsed as `None` and dropped. A sustain pedal (CC64) holding notes past
  their key-up is the most obvious next step.
- **Channel routing**: `channel` is forwarded but unused — every armed track
  plays on any channel. Per-channel → per-track routing (a MIDI "omni vs. multi"
  mode) is a future sprint.
- **Latency compensation**: like the mic path, note timestamps are taken verbatim
  from the transport clock with no input-latency offset.
