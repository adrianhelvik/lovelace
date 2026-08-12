# Compose and arrange

## Core loop

The dominant composition loop is:

1. Focus a musical object or time range.
2. Add/change one thing.
3. Hear it in context.
4. Compare with the prior idea.
5. Keep, vary, or undo.

The editor should preserve selection, loop, zoom, and playback context across that loop. Opening a panel, stopping playback unnecessarily, or reacquiring the same target is friction multiplied by hundreds.

## UC-C1 — Create and edit a note clip

**Entry:** empty track/time, existing clip, recorded clip, or pattern reference.

**Target path:** double-click/click-add creates a clip at the snapped time and immediately opens the correct editor; left gesture draws and sizes; note preview sounds on entry and pitch movement; common length follows the last explicit length; play/stop and undo work without leaving the editor.

**Frequent operations:** draw/paint/erase, move, resize, duplicate, split, join, multi-select, transpose, velocity, mute, quantize, nudge, legato, scale constrain, chord stamp, arpeggiate, reverse, humanize, and per-note expression.

**Progressive disclosure:**

- Canvas: draw, select, move, resize, audition.
- Selection strip/inspector: pitch, time, length, velocity, chance, expression summary.
- Lanes: velocity and one chosen expression/automation dimension.
- Transform palette/command search: batch and generative operations.
- Context menu: alternate routes and rare operations, never the sole route for a core edit.

**Acceptance evidence:** real pointer and keyboard scenarios perform a one-bar melody edit while looping; final session and rendered pitch/onsets are asserted, not internal handler calls.

## UC-C2 — Program drums quickly

**Entry:** add Drum intent, choose a kit/sample folder, or mark an existing track as drums.

**Current entry (through sprint 608):** **Program drums** is one action from Blank and one compact More disclosure in a populated project. It creates a selected one-bar clip at the snapped playhead, assigns the shared `drum_kit()` instrument, opens the persisted GM-labelled step editor immediately, and makes the starter bar the loop when the project was blank. Every visible row now carries the same pitch identity through GUI notes, DSL drum declarations, native scheduling, preview, canonical source, and re-import. The built-in voices are audibly distinct, and `X`/`x`/`o` retain accent/normal/ghost dynamics. This is a truthful playable kit, not yet a full rack: kit/sample replacement, choke groups, per-row routing, ratchets, probability, and whole-beat operations remain.

**Target path:** a short looping clip and drum rows appear together; clicking paints steps; dragging paints/erases; row audition identifies the sound; velocity/accent and ratchet are reachable without mode hunting; duplicate/fill creates longer patterns.

**Common accelerators:** fill every N steps, rotate, probability, flam/ratchet, per-row length, choke groups, mute/solo row, swing, and copy variation. These belong close to rows/selection, while kit routing and layered sample design can live deeper.

**Acceptance evidence:** the row-identity and dynamic foundation is now covered by diagnostic renders, native preview-template inspection, and DSL → GUI → emitted DSL → GUI round trip. Release-complete W2 still requires a user-level four-on-the-floor workflow with offbeat hats, snare, a ratchet, one probability variation, save/reopen, and a packaged audible trace.

## UC-C3 — Capture melody/chords by playing or typing

The focused editor should accept MIDI and computer-keyboard notes for preview; recording/step entry should be explicit but cheap. Octave, scale, sustain, and current input state must be visible. Step entry advances by the chosen duration and supports chord capture before advancing.

**Acceptance evidence:** simulated keyboard and MIDI sequences create the same note model as drawing, including chords, velocity, sustain, and pitch bend where provided.

## UC-C4 — Reuse and vary patterns

**User intent:** repeat structure without copy/paste drift, then create controlled divergence.

**Target path:**

1. Duplicate a clip as linked or independent; the choice is worded by consequence.
2. Linked edits update every reference and visibly identify the shared pattern.
3. **Make unique** forks at the moment variation is wanted.
4. DSL pattern transforms remain references when they can be represented; baking is explicit.
5. Compare or undo returns the exact reference topology.

**Current saved-pattern path (sprint 605):** a Browser pattern click now sounds the pattern through the explicit target track without changing the Session; Use pattern, Enter again, or double-click crosses the commit boundary, while Escape/Cancel discards. The commit still replaces the current clip selection, so future placement-oriented browsing must make audition track and edit scope unambiguous when those contexts differ.

**Acceptance evidence:** a chorus pattern referenced four times, edited once, forked once, transformed once, and round-tripped through `.lace` retains exactly three shared references and one unique variant.

## UC-C5 — Build structure from a loop

**Target path:** select clips/time → duplicate or capture into named sections → change density/instrumentation → navigate via markers/sections → audition transitions. Verse/chorus-level changes should operate on visible musical regions, not require manually coordinating independent modal tables.

**Common operations:** duplicate time, insert silence, delete time, crop/pack/distribute clips, markers, tempo/signature changes, section-level transpose/swing/mix, fade/crossfade, loop selection, and zoom-to-selection/song.

**Acceptance evidence:** convert an 8-bar loop into intro/A/B/break/outro, make a tempo change, alter the B section mix, and render transitions without timing discontinuity or hidden duplicated state.

## UC-C6 — Improvise with clips and scenes

**Current gap:** a Bitwig/Ableton-style launcher is not evidenced in the current GUI. Lovelace has sections and linear clips, but those do not by themselves supply independently triggerable slots, quantized scenes, overdub, or capture-to-arrangement.

**Why it ranks high:** for loop-based composition, the launcher shortens repeated “duplicate → move → mute → play → undo” sequences into live comparison. Bitwig explicitly separates the fixed story of the Arranger from freely triggered [launcher clips and scenes](https://www.bitwig.com/userguide/latest/the_clip_launcher/), then allows launcher output to be recorded into the arrangement.

**Target path:**

1. Toggle Launcher beside/in place of Arrangement without changing the project model.
2. Create or drag clips into track slots; `+` in an empty slot opens a context-filtered browser/record action.
3. Launch clip or scene with global quantization; active/queued states are unmistakable.
4. Stop per track or globally; switch a track back to Arrangement.
5. Record the performed result to editable arrangement clips and preserve random/operator seeds used.

**Model questions before implementation:** whether launcher and arranger clips share pattern references, how DSL declares scenes/launch rules, how follow actions/operators compose, and whether captured performance records clip identities or flattened events.

**Acceptance evidence:** launch two scenes, replace one track independently, overdub a clip, capture the performance, and obtain deterministic replay/round-trip.

## UC-C7 — Navigate without losing context

**Target behaviors:** zoom at pointer/selection, middle-drag pan, vertical track navigation, jump to marker/section/selection, follow playhead only when wanted, remember editor and arrangement scroll per project, and never hide the selected object without a clear breadcrumb.

**Acceptance evidence:** a 100-track, 10-minute fixture supports keyboard/pointer navigation with stable selection and no layout-scale performance regression.

## UC-C8 — Organize the project

Rename, color, icon, reorder, group, collapse, lock, annotate, select related, hide muted, and search/find clip. Organization is structural support, not a prerequisite for first sound. Defaults and automatic naming/coloring should keep a sketch legible; manual depth appears when scale demands it.

**Acceptance evidence:** organization operations do not alter audio, pattern reference identity, automation targeting, routing, or emitted identifiers unexpectedly.

## Interaction rules

- The selected object owns the inspector and browser context.
- Direct manipulation previews continuously where audio stability permits; commit is one history event.
- Pointer targets used continuously must be generous even in a dense editor; precision is expressed through zoom and modifiers, not four-pixel controls.
- The status area teaches modifiers during a gesture, following the useful convention described in Bitwig’s [arranger editing guide](https://www.bitwig.com/userguide/latest/arranger_clips_and_the_browser_panel/).
- Modes are visible, local, and escapable. Escape returns to a neutral selection tool; temporary modifiers are preferred over persistent micro-modes.
- Selection transformations state their scope before execution and preserve unrelated material by reference.
