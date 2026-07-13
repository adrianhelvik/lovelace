# Sprint 588: "Diatonic hands" — the roll thinks in the song's key

## The pain
Audit gap #2 (`planning/piano-roll-fluidity-audit.md` §d/§e): the DAW has 27
scales, live scale snap and key highlighting, yet all movement is chromatic —
arrow keys nudge ±1 semitone / ±12, transpose is by semitones, and chords must
be assembled note-by-note. Writing in key means constantly fighting semitones.

## Bar (standing steer)
The "blown away" moment: select a phrase, tap ↑, and every note moves up one
*scale degree* — stays perfectly in key; stamp a chord on any degree and it
comes out with the right quality (minor on ii, major on V) automatically.

## Tasks
1. **Scale-degree nudge**: with a scale active, plain ↑/↓ moves selected notes
   by one scale degree (non-scale notes snap to nearest degree first, documented
   rule); ⇧↑/⇧↓ keeps octave; chromatic nudge stays available (e.g. ⌥↑/⌥↓ or
   current binding — map current bindings FIRST and relocate deliberately).
   Pure degree math in a tested module (extend the existing scale helpers).
2. **Transpose-by-degree for selections**: the selection transform palette gains
   "±1 degree / ±octave in scale"; existing chromatic transpose untouched.
3. **Diatonic chord stamp**: a chord tool/modifier (e.g. ⌘-click or a chord mode
   toggle) that places a triad built *within the active scale* on the clicked
   root (stacked thirds in-scale → correct quality per degree); 7th variant via
   a second modifier. Stamped notes audition as a chord through preview.ts.
   Length/velocity follow sprint-587 inheritance.
4. **No-scale fallback**: with scale "off", all three features degrade sanely
   (degree nudge = semitone, chord stamp = major triad) — never dead keys.

## Done when
- Demo moment above works live (dev-browser: select painted phrase, ↑ moves all
  notes in-key — screenshot before/after; ⌘-click bar 1 root F places an F-minor
  triad in F minor).
- Degree math + chord construction fully unit-tested incl. non-scale-note snap
  and every degree quality in at least major + natural minor.
- Existing keyboard shortcuts and gesture tests keep passing (or updated with
  justification); tsc clean, vitest green.

## Non-goals
- No strum/arpeggiator (later), no MIDI-into-roll (Sprint C), no chord-name
  display/analysis overlay.

## Results

Shipped all four tasks. The roll now moves and builds chords in scale-degree
space, and both demo moments were verified live against the running dev server.

- **Task 1 — scale-degree nudge.** Plain ↑/↓ move the selection by one *scale
  degree*, staying in key; the old chromatic ±1 relocated to **⌥↑/↓** (documented
  in the footer hint, `ShortcutsOverlay`, and this doc); **⇧↑/↓** keeps ±octave.
  Off-scale notes snap to the nearest degree first, **ties resolving downward**
  (documented rule, `snapPitchToScaleDown`). With the scale off, degree-transpose
  degrades to a plain semitone so ⌥ and plain coincide — no dead keys. Live proof:
  in **F natural minor**, selected 12 notes (range `C#3..D#4`), pressed ↑ once →
  range became `D#3..F4` (Db→Eb, Eb→F — each note up exactly one F-minor degree),
  every selected note visibly moved and stayed in-key
  (`daw/tmp/588-before-up.png` / `588-after-up.png`).
- **Task 2 — degree transpose in the palette.** The Notes transform popover gains
  a "Pitch (in scale)" section — **+deg / −deg / +oct / −oct** — acting on the
  selection or the whole clip (via `transformTargetIndices`), shown only when a
  scale is active. `±oct` is `±intervals.length` degrees, i.e. an exact octave.
- **Task 3 — diatonic chord stamp.** Two new Chord-picker entries, **"Diatonic
  Triad"** and **"Diatonic 7th"**, build the chord by stacking in-scale thirds on
  the clicked degree (`diatonicChord`), so the quality follows the scale
  automatically (Fm on i, A♭ on III, Bdim on vii°). Stamped notes still audition
  as a chord through `preview.setSounding` (already polyphonic) and inherit
  sprint-587 length/velocity — the stamp path is unchanged apart from
  `stampPitches` routing diatonic chords through the new helper. Live proof:
  Chord = Diatonic Triad, clicked the **F** row in F minor → three notes on
  **F4 / A♭4 / C5**, live chord identifier read **"Fm"** (`daw/tmp/588-chord.png`).
- **Task 4 — no-scale fallback.** All three features degrade sanely with the scale
  off: degree nudge = semitone (chromatic degree math), palette Pitch section is
  hidden, and `diatonicChord` returns a plain major triad / dominant 7th. Never a
  dead key.

Degree math lives in a pure, tested module (`scales.ts`, extended not
duplicated). `scales.test.ts` adds 18 unit tests: every triad **and** 7th quality
in C major and A natural minor, harmonic-minor's augmented III + major V, degree
round-trips, tie-down snapping, and the scale-off fallbacks.

Verification: `npx tsc --noEmit` clean; `npx vitest run` **269/269** green
(18 new). Live dev-browser (headless Chromium on :1420) drove the real roll for
both demo moments with before/after screenshots.

### Binding changes (mapped before touching)
Current roll bindings audited first. Only the vertical arrows changed:

| Gesture | Before | After |
|---|---|---|
| ↑/↓ | chromatic ±1 semitone | **±1 scale degree** (semitone when scale off) |
| ⇧↑/↓ | ±octave | ±octave (unchanged) |
| ⌥↑/↓ | (unbound on arrows) | **chromatic ±1 semitone** (relocated) |
| ←/→, ⇧/⌘-drag marquee, ⌥-copy, paint, resize, dbl-click | — | untouched |

⌘-click was **not** used for the chord stamp (it is the marquee-select binding);
the stamp rides the existing Chord dropdown idiom instead, and the 7th is a second
dropdown entry rather than a conflicting modifier.

## Reflection

Honest notes:

- **The relocated arrow.** Anyone with muscle memory for "↑ = up a semitone" now
  gets a scale degree when a scale is active. This is the whole point of the
  sprint and it's documented in three places, but it *is* a behaviour change; the
  chromatic move is one ⌥ away, and with the scale off nothing changes at all.
- **7th quality is scale-shape dependent, correctly.** "Diatonic 7th" on V of a
  *natural* minor is a m7 (not a dominant 7) because natural minor has a flat 7th
  — that's theoretically right, not a bug. Producers reaching for a V7 should use
  harmonic minor (verified: harmonic-minor V is major, and its 7th would be a
  dominant), or the fixed "Dominant 7" chord. The stamp reflects the scale you
  chose rather than second-guessing it.
- **Tie-down snap is a real choice.** An accidental exactly between two scale
  tones lands on the *lower* one before moving/stacking. Documented and tested;
  the opposite of `snapPitchToScale`'s existing tie-up used for note placement, so
  the two rules coexist deliberately (placement rounds up, degree math rounds
  down).
- **Audio couldn't be heard.** As in sprint 587, headless Chromium has no output;
  the chord auditions through the proven polyphonic `preview` path (verified 0
  page errors, correct pitches stamped) but a human-ear pass would close the loop.
- **Palette Pitch section is scale-gated.** With the scale off it's hidden rather
  than shown-as-semitone, to avoid duplicating the existing chromatic transpose
  affordances; the arrow keys still cover the scale-off case.
