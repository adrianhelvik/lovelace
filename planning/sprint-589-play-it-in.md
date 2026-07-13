# Sprint 589: "Play it in" — MIDI into the open roll + roll ergonomics

## The pain
Audit gaps #3 and #5 (`planning/piano-roll-fluidity-audit.md` §h/§g): a MIDI
keyboard only makes sound when a track is transport-record-armed — playing your
controller with the roll open does nothing; there is no step entry; and the roll
has no vertical zoom or zoom-to-selection, so dense chords stay cramped.

## Bar (standing steer)
The "blown away" moment: open a roll, touch your MIDI keyboard, and it just
*sounds* with that track's instrument — no arming ritual; toggle step entry and
tap in a bassline chord-by-chord at the playhead, each step advancing by grid.

## Tasks
1. **Live MIDI audition into the open roll**: when the piano roll is open,
   incoming MIDI notes (existing `midiInput.ts` / `midi://event` channel) voice
   polyphonically through `preview.ts` with the roll's track timbre — no arming
   required. Precedence rule when a track IS armed for recording: recording path
   wins, no double-voicing (document the rule). Sustain pedal respected (the
   pairing logic exists).
2. **MIDI step entry**: a step-entry toggle in the roll; with it on, played
   notes/chords are written at the step cursor (grid-quantized, chord = notes
   overlapping in time), then the cursor advances one grid cell; rests via a key
   (e.g. →) and backspace steps back/removes. Velocity from the played note;
   length from sprint-587 inheritance or the grid cell (pick FL's rule and
   document). Reuse the existing stepMode() machinery where it fits.
3. **Vertical zoom + zoom-to-selection**: ⌘-wheel (or matching existing zoom
   idiom) with a vertical modifier scales ROW_HEIGHT within sane bounds;
   a "zoom to selection/content" action (key + menu) frames the selected notes
   (or clip content) both axes. Keyboard column stays aligned at every zoom.
4. **Keyboard-less fallback**: computer-keyboard musical typing (A-row = white
   keys, W-row = black, Z/X octave — Ableton idiom) feeding the same audition +
   step-entry path, so all of the above works without hardware.

## Done when
- Demo moments live-verified via dev-browser where possible: step entry can be
  driven by synthesizing MIDI/keyboard events headlessly — write a 4-step
  bassline incl. one chord and one rest, screenshot; vertical zoom
  before/after screenshots; musical typing auditions (0 errors headless).
  Real-hardware MIDI feel is Adrian's to confirm (note it).
- Precedence + step math unit-tested (chord grouping, rest, backstep,
  inheritance interaction); tsc clean, vitest green, existing suites pass.

## Non-goals
- No MIDI-mappable UI controls beyond what exists (CC learn shipped for macros).
- No note-repeat/arpeggiator; no velocity curves for typing.
