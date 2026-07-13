# Piano-Roll Fluidity Audit

Scope: `daw/src/components/PianoRoll.tsx` (2760 lines) plus `preview.ts`, `scales.ts`,
`chords.ts`, `arp.ts`, `liveEdit.ts`, `synthShape.ts`, and the MIDI wiring in `App.tsx`.
Benchmark: FL Studio and Ableton Live piano rolls as the reference for fast EDM
composition. This is a gap report, not a victory lap — praise is confined to §I.

The verdict up front: the **editing/transform surface is already best-in-class** — it
beats stock FL/Ableton on selection transforms and on audition feedback. The **entry
surface is where a hobbyist stalls in the first ten minutes**: fixed default length,
no diatonic movement, no live MIDI into the open roll, and clunky expression beyond
velocity. Fix entry and this roll is genuinely blow-away.

---

## Dimension-by-dimension

### (a) Note entry speed
**Exists:** Left-click draws a note and immediately enters a resize drag so you can
size it in the same gesture (`onGridPointerDown` → `resize`). Step mode (`stepMode`)
gives fixed one-cell notes with click-and-drag *paint* across cells
(`stepPaint`, add/remove locked at press). Right-drag erases; ⌥-right-drag scrubs.
Right-click a pitch row → **Fill row** at 1/4…1/32 across the whole clip
(`fillRow`). Chord-stamp mode drops a whole chord per click (`stampPitches`).
Drum view auto-enables step mode on kit lanes.

**vs FL/Ableton:** Comparable draw + paint. Fill-row and chord-stamp are nice
accelerators FL lacks out of the box.

**Gaps (concrete):**
- **`DEFAULT_NOTE_LENGTH = 1` is a hard constant (line 39).** New notes are always a
  quarter-note; the roll never inherits the length you last drew/resized. This is the
  single most-felt friction — FL and Ableton both make the next note match the last
  one. Every 1/16 melody means drawing, then resizing, *every note*.
- **No continuous paint in normal (non-step) mode.** Only step mode paints across
  cells. Outside it, laying eight same-length notes is eight click-drags.
- **No double-click conventions.** Double-click on empty grid (add) / on a note
  (delete) — both standard — are absent (`onGridPointerDown`/`onNotePointerDown` have
  no dblclick path).
- **No brush/stamp of a saved motif** (FL's "paint a pattern" / riff brush).

### (b) Audition feedback — **a genuine strength**
**Exists:** Placing a note voices it immediately, the whole chord in chord mode
(`preview.setSounding` in `onGridPointerDown`). Dragging a note retriggers the preview
each time it crosses to a new row (`move` branch, `lastPreviewPitch`). Step-paint
voices each stamped cell. ⌥-right-drag scrub auditions every note under the cursor
(`updateScrub`/`notesAtBeat`). The preview synth (`preview.ts`) *approximates the
track's own instrument* — osc type, filter kind/cutoff/Q incl. velocity- and
envelope-tracking, ADSR, and wavetable-morph via `PeriodicWave` — so sculpting the
sound is audible when you audition.

**vs FL/Ableton:** At or above parity. The instrument-matching preview and scrub are
better than FL's generic preview click.

**Gaps:**
- **Clicking a piano key (left lane) does not audition.** `PianoKeys` has hover
  highlight + context menu but no click-to-play (no `onClick` in `PianoKeys.tsx`). A
  producer expects to click the keyboard to hear the sound — currently silent.
- Preview is an approximation, not the real engine voice (no FM, supersaw detune,
  physical models) — acceptable trade-off, but chords with heavy unison won't match.

### (c) Velocity & expression editing
**Exists:** Dedicated velocity strip (`VELOCITY_STRIP_HEIGHT`) with per-note bars,
drag to set, **shift-drag ramp** across a time-range (`applyVelRamp`), multi-select
flatten-to-one, Alt+wheel fine/coarse per-note (fans across selection), digit keys
1–0 → 10–100%, and a whole velocity toolset (Fade in/out, Compress/Expand spread,
Randomize, ±10%, Reset). Note fill also shades by velocity in the note lane.

**vs FL/Ableton:** Velocity editing is **ahead** of stock FL/Ableton (ramps,
spread-compress/expand, and per-selection fades usually need a tool/script).

**Gaps:**
- **Velocity is the *only* draw lane.** No lane for pan, or for any other per-note
  attribute / mod value. Pan and custom attributes are edited through a
  `window.prompt()` text box in the footer (lines 2611–2669) — the antithesis of
  fluid. FL/Ableton let you swap the bottom lane to any CC and draw it.
- **No per-note expression curves** (MPE-style pitch/pressure ramps). The runtime
  supports `@velocity` timbre expressions (a real strength) but they can't be *drawn*
  per note in the roll.

### (d) Scale/key intelligence — **strong**
**Exists:** 27 scales (`scales.ts`), root + scale pickers, in-scale row highlighting
with root-row accent tint and out-of-scale rows dimmed, **snap-to-scale** on new notes
and vertical drags (`snapPitch`), "To scale" transform, and **Select in / Select out
of scale** (find accidentals). Ghost notes from the same track's other clips
(`ghostNotes`, toggle `H`). Pitch-class coloring (`PC`).

**vs FL/Ableton:** At or above parity — the select-in/out-of-scale and live snap are
excellent.

**Gaps:**
- Ghost notes are **same-track only**. FL/Ableton can ghost a chosen other
  pattern/channel so you write a bassline against the lead.
- No chord-scale / suggested-note hinting beyond binary in/out.

### (e) Chord & harmony speed
**Exists:** Chord-stamp (25 shapes, `chords.ts`) drops a chord per click; **Strum**
transform staggers chord notes low→high; **Arpeggiator** (up/down/updown/downup/
played/random, rate, octaves, gate) turns chords into stepped runs (`arp.ts`);
`identifyChord` names the selected chord live in the header.

**vs FL/Ableton:** Chord stamp + arp is roughly FL parity.

**Gaps:**
- **Chord stamp is not scale-aware.** It always drops the *same* quality (e.g. Major)
  regardless of the degree clicked — so building a diatonic progression means changing
  the Chord dropdown for every chord. FL's "scale-locked chords" pick the right
  quality per degree automatically. High-impact, and the scale infra already exists.
- **Arp is destructive-only** (bakes notes). No live arpeggiator-as-instrument, so you
  can't audition arp settings against a held chord without committing.
- Strum has no direction toggle or humanized timing; chord stamp has no auto-inversion
  for voice-leading.

### (f) Selection-level musical transforms — **best-in-class**
**Exists:** Quantize (with strength 25–100% and starts-only variant), Humanize,
Legato, Strum, Join, Reverse (retrograde), Invert, Double ±oct, To-scale, Chop
(×2–16), Roll/note-repeat (fixed rate), length ×2/÷2/set, full velocity suite, and
Arp. Per-note Ratchet in the right-click menu. Nearly all default to "whole clip when
nothing selected, else selection" (`transformTargetIndices`).

**vs FL/Ableton:** **Ahead.** This palette normally requires scripts (Ableton) or the
piano-roll tools menu plus manual work (FL). This is a real differentiator — lean in.

**Gaps:**
- **No diatonic / scale-degree transpose.** Arrow keys nudge chromatic ±1 semitone or
  ±12 (`nudgeSelected`); there is no "move up one scale degree" despite full scale
  awareness. This is the melodic-flow equivalent of gap (a) — writing a melody in key
  means fighting semitones. High impact, high feasibility.
- **No in-roll swing/groove quick-apply** on a selection (swing exists as a track-level
  curve per project memory, but not as a one-click roll transform).
- Humanize amount is fixed (`±half-cell`, `±0.1 vel`) — no strength control like the
  quantize dropdown has.

### (g) Navigation & zoom ergonomics
**Exists:** ⌘/Ctrl-wheel and trackpad-pinch horizontal zoom that keeps the beat under
the cursor fixed (`zoomBy`, `gesturechange`), middle-click hand-pan (`onPanPointerDown`),
auto-follow playhead with edge page-flip, mount-centering on the note range (kick/snare
in drum view).

**Gaps:**
- **No vertical zoom.** `ROW_HEIGHT = 18` is a constant; `onZoomBy` is horizontal-only.
  Dense chords/leads are cramped and there's no way to zoom rows in. FL/Ableton zoom
  both axes.
- **No zoom-to-selection** and no minimap/overview strip. Framing a section is manual
  scroll + pinch.

### (h) MIDI-keyboard step entry — **missing**
**Exists:** Live MIDI plays and records, but **only at the transport level when a track
is record-armed** (`handleMidiEvent`, guarded by `armedTrackId() == null` return; the
port only opens while armed, App.tsx ~454). Count-in and sustain/pitch-bend capture
exist.

**Gaps:**
- **No step entry into the open roll.** You can't hold a MIDI key to place a note at
  the playhead and advance the cursor — the classic fast-scoring workflow. PianoRoll
  receives no MIDI callback prop at all.
- **No live-play audition through the roll's preview** when the roll is open but the
  track isn't armed. A keyboardist noodling over an open clip hears nothing.

### (i) Where Lovelace is AHEAD — lean in
- **Live-edit-while-looping + streaming playback** (581/582, `liveEdit.ts`
  debounce/swap-scheduler): edits land in the loop without stopping. Ableton can't hot-
  swap a clip mid-loop this cleanly.
- **See→grab→hear sculpting popover in the roll** (`Sound` button → `SynthShape`) with
  a preview synth that mirrors filter/env/morph. Editing the timbre without leaving the
  melody is a standout.
- **`@velocity` → timbre expressions** in the engine (per-note filter/amp modulation).
- **Transform palette** (§f) and **velocity suite** (§c).
- **Scrub audition**, **PC coloring**, **drum view**, **fill-row**, **live chord
  identification**.

These four (live-loop editing, in-roll sculpting, the transform palette, velocity
tooling) are the "leading-EDM-producer notices" moments. The entry gaps are what stop a
hobbyist from ever reaching them.

---

## Prioritized top gaps (impact on first-ten-minutes × feasibility)

| # | Gap | Impact | Feasibility | Why |
|---|-----|--------|-------------|-----|
| 1 | Default note length doesn't inherit last edit (const line 39) | ★★★ | ★★★ | Felt on note #2. One signal + read it in draw path. |
| 2 | No diatonic / scale-degree movement (nudge + transpose) | ★★★ | ★★☆ | Scale infra already exists; melody-in-key is core EDM flow. |
| 3 | No live MIDI into the open roll (step + audition) | ★★★ | ★★☆ | `midiInput` + `preview` both exist; just unrouted to the roll. |
| 4 | Expression limited to velocity; pan/attrs via `prompt()` | ★★☆ | ★★☆ | A second draw lane; strip infra reusable. |
| 5 | No vertical zoom / zoom-to-selection | ★★☆ | ★★☆ | `ROW_HEIGHT`/`onZoomBy` are horizontal-only today. |

(Runner-up: scale-aware chord stamp — high impact, folds naturally into sprint 2.)

---

## Proposed next 3 sprints

### Sprint A — "Draw like you mean it" (note entry)
1. **Last-length inheritance:** replace `DEFAULT_NOTE_LENGTH` const with a
   `lastDrawnLength` signal, updated on every draw-resize and manual resize; new notes
   adopt it (step mode still uses the cell). Persist per-clip is a bonus.
2. **Continuous paint in normal mode:** extend the `stepPaint` drag so a plain
   left-drag across empty cells lays same-length notes (respecting the inherited
   length), not just in step mode.
3. **Double-click conventions:** dbl-click empty grid adds a note; dbl-click a note
   deletes it.
4. **Click-to-audition on the piano keys** (`PianoKeys` `onClick` → `preview`).

**Blown-away moment:** Draw one 1/16 note, then swipe across the grid and a full
hi-hat / arp run appears — every note the length you just set — while each one clicks
audibly under the cursor. No dropdowns, no re-sizing.

### Sprint B — "Diatonic hands" (stay in key without thinking)
1. **Scale-degree nudge:** when a scale is active, ↑/↓ move the selection by one scale
   degree (Shift = octave stays); chromatic falls back to the current semitone nudge.
2. **Transpose-by-degree** transform button in the Notes popover (up/down a degree
   across the whole selection, staying in key).
3. **Scale-aware chord stamp:** when a scale is set and Chord = "Diatonic", the stamp
   picks the correct triad/7th quality for the clicked degree instead of a fixed shape.
4. **Ghost-from-any-clip picker** (stretch): choose which other clip ghosts in.

**Blown-away moment:** Set C minor, pick the Diatonic chord stamp, and click a rising
run of white-ish rows — every chord comes out the *right* quality (Cm, Ddim, E♭, Fm…).
Select a melody, press ↑ four times, and it walks up the scale perfectly in key.

### Sprint C — "Play it in" (MIDI + framing)
1. **Live MIDI into the open roll:** route MIDI note-on to the roll's `preview` (audition
   even when unarmed) and, when transport is stopped, **step-enter** — held key places a
   note at the playhead using the inherited length, releasing/advancing the cursor.
2. **Scale/velocity-honest capture:** stepped notes optionally snap to scale and carry
   MIDI velocity.
3. **Vertical zoom** (row-height signal on ⌘-wheel with Shift, or a control) +
   **zoom-to-selection** hotkey.

**Blown-away moment:** Plug in a keyboard, open a clip, and play a riff — you *hear* the
track's own patch, the notes land in-key at the playhead, and one keypress frames them
edge-to-edge.
