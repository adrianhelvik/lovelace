# Sprint 587: "Draw like you mean it" — piano-roll note entry at the speed of thought

## The pain
Audit (`planning/piano-roll-fluidity-audit.md`, gap #1 + §a/§b): entering a
1/16-note melody means resizing every single note — new notes are hard-coded to
a quarter (`DEFAULT_NOTE_LENGTH = 1`, PianoRoll.tsx:39,632); there is no
continuous paint in normal mode; and the piano keys don't audition on click.
FL Studio's roll owes most of its "fast" reputation to exactly these three.

## Bar (from the standing steer)
A hobby producer should be able to hum a riff and have it in the roll, sounding,
in seconds — the "blown away" moment is drawing a 16-note line in one gesture
and hearing it correct on contact.

## Tasks
1. **Last-length + last-velocity inheritance**: a newly placed note takes the
   length and velocity of the most recently drawn/resized/edited note (FL
   behavior), falling back to the grid denominator, not a hard-coded quarter.
   Persist per piano-roll session (signal), not per app restart.
2. **Paint drag**: click-drag in empty space in normal mode paints a run of
   notes at the inherited length, one per grid cell crossed (dedupe per cell,
   pitch follows the cursor row — FL paint). Existing gestures (⌘-drag select,
   ⌥-drag copy, free move, placement preview) must keep working untouched —
   paint only engages from empty-space drag where today nothing (or marquee?)
   happens; check current empty-drag binding and preserve/relocate deliberately.
3. **Click-to-audition piano keys**: mouse-down on the left keyboard column
   plays that pitch through the existing `preview.ts` voice (with the track's
   instrument timbre); drag across keys glisses. Also audition on note placement
   and on vertical drag of an existing note (pitch change), if not already.
4. **Double-click ergonomics**: double-click empty space = add note
   (inherited length); double-click a note = delete (FL). If double-click is
   currently bound to something else, resolve deliberately and document.

## Done when
- The demo moment: one continuous drag paints a 16-step 1/16 line, audible per
  note on placement; switching to drawing halves/whole notes requires zero
  toolbar visits (inheritance).
- All existing gesture tests pass unchanged (or updated with justification);
  new vitest coverage for inheritance + paint cell math (pure helpers).
- tsc clean, vitest green; verify live with dev-browser (screenshot the roll
  after a paint gesture).

## Non-goals
- No scale-degree movement (Sprint B), no MIDI-into-roll (Sprint C), no
  vertical zoom (C).

## Results

Shipped all four tasks; entry surface now matches FL for the first-ten-minutes flow.

- **Task 1 — length + velocity inheritance.** `DEFAULT_NOTE_LENGTH = 1` is gone.
  A new note takes `inheritedNoteLength(lastLength, gridDenom)` — the last length
  the user drew/resized this roll session, falling back to *one grid cell*
  (a 1/16 grid → a 1/16 note, not a quarter). Velocity inherits the same way
  (`inheritedNoteVelocity`, default 0.8). `lastLength` is written on every
  resize; `lastVelocity` on velocity-bar drags and the 1–0 digit keys. Both are
  per-open-roll signals, not app-global. Live proof: resized one painted note to
  1.25β, then painted a fresh note — the footer inspector read `len 1.25b · vel
  0.80`, i.e. it inherited the resize.
- **Task 2 — paint drag.** A plain left-drag in empty space now paints a run of
  notes at the inherited length, one per grid cell crossed, pitch following the
  cursor row. It reuses the existing `stepPaint` machinery (generalised to carry
  `length`/`velocity`); step mode is the same code with a one-cell length. Live
  proof: one horizontal drag across a bar on the 1/16 grid laid **17 evenly
  spaced 1/16 notes** on the A4 row in a single gesture (12 → 29 notes),
  screenshotted (`scratchpad/paint-line.png`). The demo moment works.
- **Task 3 — click-to-audition keys.** `PianoKeys` rows now take `onKeyPress` /
  `onKeyGliss`; pressing a key voices that pitch through the *existing*
  `preview.ts` voice (so it carries the track's timbre), and dragging across keys
  glisses via the preview's start/stop diff. Placement audition and vertical-drag
  audition already existed and are untouched. Press + gliss drove clean (0 page
  errors); actual sound can't be confirmed headless (no audio device), but the
  path reuses the proven timbre-aware preview.
- **Task 4 — double-click.** Double-clicking a note deletes it (FL). Detected by
  two left-presses on the same note index inside 350 ms, so it can't misfire on
  the resize handle or ⌥-copy. Because empty-grid paint lands each press on a
  *fresh* note index, a double-click on empty space just leaves the painted note
  (satisfying "double-click empty = add" without a redundant second binding).
  Live proof: double-click on a painted note dropped exactly one note (29 → 28).

Existing gestures preserved: ⌘/shift-drag marquee, ⌥-copy, free move, placement
preview (hover highlight), right-drag erase, ⌥-right-drag scrub, resize handle,
pinch/⌘-wheel zoom — all on their original modifier-gated paths, none touched by
the plain-left paint change.

Verification: `npx tsc --noEmit` clean; `npx vitest run` 251/251 green (14 new in
`noteEntry.test.ts`); live dev-browser (headless Chromium against the running
vite dev server on :1420) drove the real roll for every claim above with
screenshots.

## Reflection

Honest notes and remaining pain:

- **The relocated gesture.** Normal-mode empty-drag used to be "draw one note,
  then resize it in the same gesture". Paint replaces that: a plain drag now lays
  a run, not a single sizeable note. Sizing a bespoke first note is now done via
  the note's right-edge handle (which then feeds inheritance). This is a
  deliberate, FL-aligned trade the sprint called for — but it *is* a behaviour
  change for anyone with the old muscle memory, and the audit's praise of
  "draw + resize in one gesture" no longer applies to empty space.
- **Audio couldn't be heard.** Headless Chromium has no output and an autoplay
  gate, so key-click / paint audition were verified only as "executes without
  error, reuses the proven preview voice", not "I heard the right pitch/timbre".
  The see→grab→hear loop is by construction (same synth), but a human ear pass on
  a real machine would close the loop.
- **Velocity inheritance is partial.** It's captured from velocity-bar drags and
  digit keys, not from ramps/wheel-fans (ambiguous "which value" there), so
  "most recently edited velocity" is a slight simplification of the spec.
- **Paint spacing = one cell, length = inherited.** If the inherited length is
  longer than a grid cell (e.g. a quarter on a 1/16 grid), painting stamps
  overlapping notes cell-by-cell. That's legitimate FL behaviour and dedupe keeps
  it to one-per-cell, but it can surprise; the common case (length == cell) tiles
  perfectly.
- The plain-browser app boots fine outside Tauri, but its layout overflows the
  window horizontally (the roll header's grid/scale selects sit past 1400px),
  which made DOM-coordinate driving fiddlier than it should be — not this
  sprint's problem, but worth a future look.
