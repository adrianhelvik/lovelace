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

## Results

Shipped in two commits on main:
- `midiStepEntry.ts` + `midiTyping.ts` — pure, vitest-covered cores (21 tests:
  chord grouping, rest, backstep, autorepeat guard, velocity clamp, octave
  clamp, key→pitch map, a full 4-step bassline scenario).
- App + PianoRoll wiring: roll-open MIDI audition, step entry, musical typing,
  vertical zoom, zoom-to-selection.

**Rules chosen (documented in code):**
- *Precedence:* the App forwards `midi://event` to the open roll **only when no
  track is armed**. Armed recording keeps the whole existing path (voicing +
  capture) untouched; the roll's handler never sees those events, so nothing
  double-voices. The MIDI port now opens while a roll is open, not just while
  armed.
- *Chord grouping:* physical key overlap — every note-on while another key is
  held joins the chord at the same cursor beat; the cursor advances when the
  last key lifts. No timing window needed, fully deterministic.
- *Step length:* exactly one grid cell (a step *is* a cell — FL's rule), NOT
  sprint-587 inheritance, which stays owned by mouse drawing. Velocity comes
  from the played note and feeds the 587 inheritance signal.
- *Musical typing is a toggle* (⌨ button, Ableton-style): A row = white keys,
  W row = black, Z/X octave ±3, Esc exits. Letter keys keep their existing
  shortcut meanings (M/Q/H/F/digits) while it's off — the collision the audit
  worried about is resolved by mode, not remapping.
- *Step-entry keys:* while step entry is on, → = rest and Backspace = back-step
  (owning those keys over nudge/delete; they return when the toggle is off).

**Verified live (headless Chromium against vite :1420):** typed a 4-step
bassline into a fresh Lead clip — C2 · rest · C2+G2 chord · C2 — landing at
0 / 0.5 / 0.75 beats exactly (screenshot); F/Frame fit the selection both axes
(row height 18→48, centred); ⌘⇧-wheel vertical zoom 48→8→48 px with the key
column staying row-aligned at every size. `tsc` clean, 290 vitest tests green.

Two bugs found and fixed during live verification (both would have shipped on
unit tests alone): (1) chord notes committed microseconds apart clobbered each
other because `props.clip` hadn't round-tripped — fixed with a per-chord shadow
array; (2) → was consumed as "nudge selected note" because a stepped note is
auto-selected — step entry now owns →/Backspace outright while on.

**Needs Adrian:** real-hardware MIDI feel (latency, velocity response, sustain
pedal) — headless Chromium has no MIDI device, so the `midi://event` path past
the Tauri bridge is exercised only by the armed-recording flow from sprint 573
and by code inspection here. Musical typing is the fallback that IS fully
machine-verified.

## Reflection

- The pure-module-first pattern (587's noteEntry) paid off again: the chord
  state machine was right on the first run; every failure was in the *wiring*
  (Solid prop round-trip timing, key precedence). That's an argument for keeping
  the modules free of even `createSignal`.
- The chord-shadow fix is a smell worth naming: `commitNotes` → App → props is
  asynchronous-ish in practice, and any burst writer must not read `props.clip`
  back between writes. The roll now has two such shadows (paint drag's `touched`
  set sidesteps it differently). A `commitNotes` that takes an updater function
  would fix the class of bug.
- The piano-roll header is overflowing (the Step In / ⌨ / Frame buttons sit at
  x≈3100 on a 1900px viewport). Sprint 589 made it worse by three buttons.
  The header needs a grouping/overflow pass — same disease the FX picker had
  before sprint 562.
- `F` colliding with musical typing's F-note is deliberate but worth watching:
  frame-selection is unreachable by key while typing is on. If that stings,
  Frame can move to a modifier.
- Vertical zoom was almost free once ROW_HEIGHT became a signal — the audit's
  "parameterize every consumer" fear amounted to a mechanical rename plus one
  anchor-preserving scroll correction.
