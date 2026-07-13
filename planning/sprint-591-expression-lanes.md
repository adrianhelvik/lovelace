# Sprint 591: expression lanes — per-note expression beyond velocity

## The pain
Audit gap #4 (`planning/piano-roll-fluidity-audit.md` §c): the roll has a real
velocity suite, but every other per-note attribute (pan, custom note attrs like
`dirt`) is edited through `window.prompt()` text boxes — invisible, one note at
a time, unusable mid-flow. Expressive EDM writing (per-note pan spread, ramped
attributes across a run) is exactly the "fluid expressiveness" the standing
steer demands.

## Bar
The "blown away" moment: switch the bottom lane from Velocity to Pan, draw a
ramp across a 16-note run in one drag, and hear the line sweep left→right on
playback.

## Tasks
1. **Generalize the bottom lane**: the existing velocity lane becomes an
   expression lane with a selector (Velocity · Pan · <custom attrs present in
   the clip> · + New). Same bar-drag/draw interactions as velocity today;
   values render per-note, drag paints across notes (ramps via the existing
   ramp/line gesture if present — match the velocity lane's idiom exactly).
2. **Model + emit**: confirm per-note pan/attrs flow through the note-attribute
   model (`Note.attrs` — the lossless superset model has note attrs since the
   shared-model arc) and emit/import round-trips. If per-note pan does NOT
   affect rendering in the engine, wire the smallest correct path (note attr →
   voice pan at note-on, mirroring the velocity set_param pattern) — engine
   change needs unit tests + a render A/B proving audible pan movement.
3. **Kill the prompts**: note-attribute add/edit/remove moves into the lane
   selector + per-note lane editing; delete the `window.prompt()` paths
   (PianoRoll.tsx ~2638-2666). Keyboard digits keep working for velocity.
4. **Preview parity**: the roll's audition (preview.ts) respects per-note pan so
   what you draw is what you hear while editing.

## Done when
- Demo moment live-verified (dev-browser): lane switched to Pan, ramp drawn
  across a painted run, screenshot; render A/B (or engine unit test) proves the
  pan sweep is audible in the real engine, not just preview.
- prompt() gone from the roll; vitest green (new lane-logic tests), tsc clean;
  emit → import round-trip preserves drawn expression exactly.

## Non-goals
- No MPE/pitch-per-note (bend stays engine-deferred); no automation-curve lanes
  (clip automation exists elsewhere); no multi-lane simultaneous display (one
  lane + selector is FL's own idiom).

## Results
Two commits on main:
- Task 2 (engine + round-trip): per-note pan render test + pan round-trip test.
- Tasks 1/3/4 (frontend): expression lane, prompt removal, preview parity.

**Was per-note pan already rendered? Yes — and that was the sprint's biggest
surprise.** The whole path already existed: a note's `(pan: N)` attribute flows
parse → HIR → `VmPatternEvent::Note.pan` → `dispatch.rs` → `schedule_note_full(…,
pan)` → `handle_event` calls `set_track_pan(tid, p)` at that note's onset. So the
engine already sweeps the stereo image. What was missing was (a) any *test*
proving it and (b) the *UI* to draw it. I built the UI and the proofs, and did
**not** touch the engine's render path — the honest "smallest correct path" here
was zero engine code, because the plumbing predated the sprint (PL-000021,
sprint 369).

**Honest wiring caveat.** Pan is applied as a *track-pan mutation at note-on*
(`set_track_pan` writes the track's constant-power L/R gains), not as a truly
independent per-voice pan at the voice-sum stage. The voice pool mixes to a mono
buffer (`SynthVoicePool::process` → one `&[f32]`), so a genuine per-voice panner
would need the pool to emit stereo — a real refactor, out of scope. Consequence:
for a *sequential* melody (the demo, and the overwhelmingly common case) it is
indistinguishable from per-voice pan and the render test proves the L→R sweep.
For two notes of *different* pan sounding *simultaneously*, both collapse to the
later note's pan. Documented in the render test and here rather than papered
over.

**Task 1 — generalized lane.** `expressionLane.ts` isolates the lane maths as
pure functions (`laneDisplay`/`laneWrite`) mapping velocity (0..1), pan (−1..+1,
centre mid-strip, clears the attribute at dead-centre so a centred note stays
attribute-free), and any custom attribute (0..1) into one 0..1 strip space. The
selector lives in the lane area (not the sprint-590 header), FL-style. The
velocity bar-drag and shift-drag ramp handlers now write through the active
lane; a dashed centre line marks pan=0. Digit keys still write velocity only,
and only the velocity lane feeds note-length/velocity inheritance.

**Task 3 — prompts gone.** All three `window.prompt()` paths deleted. Adding a
custom attribute is now an inline name input in the lane selector's "+ new attr"
option; editing values is drawing in the lane; the footer attr chips are
display + one-click remove. `grep window.prompt` in PianoRoll.tsx returns only a
comment.

**Task 4 — preview parity.** Each preview voice gets a `StereoPannerNode`
(Web Audio's equal-power law, matching the engine's constant-power balance;
cited to J. O. Smith / DAFX). `setSounding` takes an optional pan per pitch (the
bare-number form still centres, so untouched call sites are unchanged); scrub,
paint, and move audition each note at its own pan. A sustaining voice's pan even
follows a redrawn value live.

**Live verification (dev-browser, headless, :1420).** Opened the 32-note Arp
clip, switched the lane selector to **Pan** (centre line appeared), shift-dragged
a ramp across the run — the bars rose from below-centre (pan −1) on the left
through the centre line to tall bars (pan +1) on the right (screenshots
`03`–`04`). The session-JSON inspector confirmed the drawn per-note pan landed
in the model (ramped values like `-0.765`, `-0.586` alongside the ±0.85 track
pans). Emitted-`.lace` verification could not be done in the browser — emit runs
in the Tauri Rust backend, absent under `npm run dev` (the pane says "Tauri IPC
not available"); the round-trip is instead proven by the Rust crate test. Also
verified the "+ new attr" inline flow selects the new lane immediately (fixed a
gap where a not-yet-present attr showed a blank selector).

**Tests.** vitest **314/314** (22 new lane tests + 2 new preview-pan tests);
`tsc --noEmit` clean; root `cargo test --test audio_pan` 3/3 (incl. the new
sweep test); `cargo test --lib lace_import` 53/53 (incl. the new pan round-trip).

## Reflection (honest)
- **The sprint's premise was half-wrong in the best way.** Task 2 hedged: "if
  per-note pan does NOT affect rendering, wire the smallest correct path." It
  already rendered. The steer to *investigate, don't assume* paid off — grepping
  the VM turned up `pan: _` ignored in `runtime/pattern.rs` (a genuinely dead
  path) but `pan` fully live in `dispatch.rs` (the real one). Assuming either
  way would have been wrong: I nearly mirrored the velocity `set_param` pattern
  before finding `schedule_note_full` already carried pan. The lesson from
  sprint 590 ("measure before trusting the stated cause") repeated at the engine
  layer.
- **The mono voice pool is the real ceiling, and I chose not to hit it.** Truly
  per-voice pan wants a stereo voice sum. That's a legitimately larger change
  with its own test burden and blast radius (every voice-pool test asserts a
  mono `&[f32]`). Track-pan-at-note-on is the honest 80/20: perfect for melodies,
  wrong for simultaneous divergent pans. I'd rather ship the demo with a
  documented edge than smear a half-finished stereo refactor across the engine.
  Flagging it as the natural next sprint if polyphonic pan spread is wanted.
- **Custom attrs assume a 0..1 range.** Velocity and (mapped) pan are 0..1;
  custom attributes are drawn as a 0..1 magnitude. An attribute whose natural
  range is, say, 0..8 (a `glide` in beats) can't be drawn above 1 in the lane.
  That's a deliberate scope cut — the two runtime-honoured lanes are exact, and
  arbitrary-range attrs are rare and still editable by drawing within 0..1. A
  per-attr range hint would be the fix if the corpus ever needs it.
- **The pure-function split was the right call.** Putting the lane maths in
  `expressionLane.ts` made the ambiguous parts (pan centre-clearing, display
  clamping, the round-trip invariant) testable in isolation and kept PianoRoll's
  diff small. `laneWrite ∘ laneDisplay = identity` is asserted directly — the
  kind of invariant this codebase's guidance asks for.
- **Emit verification in-browser is a standing blind spot.** The `.lace` pane
  needs Tauri, so any sprint that "check the emit output live" in dev-browser
  actually can't — it must lean on the Rust round-trip test. Worth remembering
  before writing a done-when that implies browser emit inspection.
