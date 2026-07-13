# Lovelace DAW — Sprint 574: MIDI sustain pedal + pitch bend

Sprint 573 taught the DAW to *listen* to a controller: note-on/note-off flowed
in, voiced the armed track's instrument, and — while a take rolled — captured
into a MIDI clip. But it heard only two of the messages a real keyboard sends.
Every expressive control the player reached for — the sustain pedal under the
right foot, the pitch-bend wheel under the left thumb — was parsed as `None` and
dropped on the floor. A held chord died the instant you lifted your fingers,
even with the pedal pressed; bending a note did nothing.

This sprint teaches the DAW the next two messages: **CC64 (sustain pedal)** and
**pitch bend**, for both live play and recording.

## Behaviour

- **Sustain pedal (CC64), live play**: press the pedal (value ≥ 64) and released
  keys keep sounding — the voice sustains until the pedal lifts, at which point
  every pedal-held voice releases together. Re-striking a pitch the pedal is
  still holding **retriggers** it cleanly (the old voice releases, a fresh one
  attacks) — no stuck note. This mirrors a hardware sustain pedal exactly.
- **Sustain pedal, recording**: the pedal **lengthens recorded notes**, the
  standard DAW behaviour. A note whose key lifts while the pedal is down ends
  when the pedal is released (or at the recording stop, if the pedal never
  lifts) — not at the key-up. Re-striking a sustained pitch splits it into two
  notes at the new onset.
- **Pitch bend, live play**: turning the wheel bends every sounding preview voice
  by up to ±2 semitones (the General-MIDI default range), centred on 8192.
  Applied via the oscillator's `detune`, with a short smoothing ramp so a fast
  sweep doesn't zipper; voices started mid-bend inherit the current offset.
- **Pitch bend, recording — deferred (documented below)**: the note model has no
  per-note pitch offset or continuous automation lane to record a bend into, so
  bend is *live-play only*. Inventing a bespoke per-note attribute the runtime
  wouldn't honour would be dishonest curation; it's left for a future automation
  sprint. (See "Not in scope".)

## Architecture

### Backend — `src-tauri/src/midi_input.rs`

`MidiEvent` grows from a pure note struct into a tagged union that still fits in
a handful of `Copy` bytes: `kind` now spans `"on" | "off" | "cc" | "bend"`, with
`controller`/`value` fields for a CC and a 14-bit `bend` field (parked at the
centre value 8192 for every non-bend event so consumers can read it
unconditionally). A `MidiEvent::blank(kind, channel)` constructor zeroes the
struct so each `parse_midi_message` arm sets only the fields it cares about.

`parse_midi_message` gains two arms — both still pure, still unit-tested with no
hardware:

- `0xBn` → `"cc"`: data byte 1 is the controller number, data byte 2 the value
  (7-bit masked). CC64 is the sustain pedal; every other CC is forwarded too but
  currently unused on the frontend.
- `0xEn` → `"bend"`: the 14-bit value is `(MSB << 7) | LSB` (data byte 1 is the
  LSB, data byte 2 the MSB), 0..16383.

The `midir` callback is unchanged and still lean — it parses three bytes and
`emit`s; all sustain/bend *logic* lives on the frontend.

### Frontend — `midiInput.ts` (pure), `preview.ts`, `App.tsx`

- **`midiInput.ts`** (the pure, unit-tested core):
  - `MidiEvent` mirrors the Rust struct (adds `controller`/`value`/`bend`).
  - `pitchBendSemitones(bend, range = 2)` — maps a 14-bit value to a signed
    semitone offset (8192 → 0, 0 → −range, 16383 → a hair under +range).
  - `SUSTAIN_DOWN_THRESHOLD = 64` — the CC64 down/up boundary.
  - `TimedMidiEvent.kind` gains `"sustain"` — the recording alphabet is now
    note-on/off plus pedal. (Bend never becomes a `TimedMidiEvent`; it isn't
    captured.)
  - **`pairMidiNotes` is now sustain-aware** and stays a pure function. Each open
    note carries a `held` flag; a note-off while the pedal is down sets `held`
    instead of closing, and the note closes at the *pedal-lift* beat (or the clip
    end if the pedal never lifts). A note-on whose pitch has a pedal-held note on
    top closes it at the new onset (retrigger → two notes). Physically-held keys
    (no key-up yet) are untouched by a pedal lift. With no sustain events in the
    stream the function is byte-for-byte the sprint-573 behaviour (all its tests
    still pass).

- **`preview.ts`**: a new `setBend(semitones)` sets a module-level `bendCents`,
  ramps every sounding voice's `osc.detune` toward it (`setTargetAtTime`, 5 ms),
  and every subsequently-started voice reads `bendCents` at note-on so a bend
  held across new notes stays consistent. The piano-roll preview never calls it
  (stays at 0).

- **`App.tsx`**: `handleMidiEvent` branches on the new kinds.
  - Live voicing tracks three strands: `heldMidi` (keys physically down),
    `sustainedMidi` (keys released but pedal-held), and `midiPedalDown`. A
    `reconcileMidiSounding()` helper unions the two maps and diffs them into the
    preview via `setSounding`, so polyphony/retrigger fall out of the existing
    refcount-free diff. Retrigger drops the pitch from the sounding set (releasing
    the old voice) before re-adding it, guaranteeing no stuck voice.
  - `clearMidiVoicing()` resets all three strands, zeroes the bend, and releases
    voices — called on disarm and on take-stop.
  - Bend events call `midiPreview.setBend(pitchBendSemitones(ev.bend))` and are
    *not* captured. Sustain events are captured (as `"sustain"` `TimedMidiEvent`s)
    while a take rolls, so `pairMidiNotes` can lengthen the recorded notes.

## Tests

- **`midi_input.rs`** (Rust, +3 → 9): `parse_control_change` (CC64,
  channel-nibble, 7-bit mask), `sustain_pedal_threshold_boundaries` (63 vs 64
  values forwarded verbatim), `parses_pitch_bend_14bit` (0 / 8192 / 16383, LSB/MSB
  assembly, channel). The old "ignores non-note" test is retuned to
  `ignores_unhandled_messages` (aftertouch/program-change/short), since CC and
  bend are now handled.
- **`midiInput.test.ts`** (Vitest): `pitchBendSemitones` (centre, ±range,
  custom range) and a full **sustain matrix** — off-during-pedal held to lift,
  pedal-never-lifts → clip end, retrigger-under-pedal → two notes, multiple pedal
  cycles, note-off after pedal already lifted (not lengthened), the 63/64
  threshold, and a physically-held key surviving a pedal lift.
- **`preview.test.ts`**: `setBend` applies to a sounding voice's detune and to a
  voice started afterwards (the fake oscillator gains a `detune` param +
  `setTargetAtTime`).

`cargo test` (207 pass), `pnpm test` / vitest (183 pass), and `tsc --noEmit`
(clean) all green.

### Manual verification (needs a MIDI controller with pedal + wheel)

1. `pnpm tauri dev` in `daw/`; plug in a controller with a sustain pedal and a
   pitch-bend wheel.
2. Arm a synth track. Hold the pedal, play a chord, lift your fingers → confirm
   the chord keeps sounding, and releases when you lift the pedal. Re-strike a
   held key → confirm it retriggers (a fresh attack) with no stuck note.
3. Play a note and move the pitch-bend wheel → confirm the pitch bends up to ±2
   semitones and returns to centre.
4. Set a count-in, Record, play a phrase using the pedal, Stop → open the clip in
   the piano roll and confirm notes held over the pedal are *lengthened* to the
   pedal-lift point (not cut at key-up).

## Not in scope (documented, deferred)

- **Recording pitch bend**: the note model (`Note` in `types.ts` / the Rust
  runtime) honours `velocity` and `pan` per note but has no per-note pitch offset
  and no continuous-automation lane. Rather than invent an attribute the runtime
  would ignore, bend is live-play-only this sprint. Recording it belongs with a
  general per-note / per-clip **automation** feature (pitch, filter, macro
  lanes) — a larger arc than one sprint.
- **Other CCs**: mod wheel (CC1), expression (CC11), etc. are parsed and
  forwarded but unused on the frontend — they need target parameters to drive,
  which again is the automation story.
- **Configurable bend range**: `pitchBendSemitones` takes a `range` argument, but
  live play hard-codes the ±2 GM default. RPN 0 (bend-range select) parsing and a
  per-track setting are future work.
- **Aftertouch / channel pressure**: still parsed as `None`.
