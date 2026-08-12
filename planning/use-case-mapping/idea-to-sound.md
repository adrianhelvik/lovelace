# Idea to sound

## Outcome

A user should be able to choose the most natural input—GUI, DSL, MIDI, microphone, sample, or existing file—and reach an audible, editable result before setup displaces the idea. The path must not force an early commitment to arrangement structure, naming, routing, or detailed synthesis.

The minimum successful state is not “the project contains data.” It is: the user heard the intended material in musical context, knows what object now owns it, and can change or undo it.

## Shared entry contract

Every start path should answer five questions without a tutorial:

1. What will I hear if I act now?
2. Where will the result go?
3. Is record, preview, or playback active?
4. How do I stop or undo it?
5. What is the next likely refinement?

Global setup should inherit safe defaults: an audible master, a usable tempo and signature, a short loop, monitoring that never feeds back unexpectedly, and a selected destination. Advanced choices remain available in context.

## UC-I1 — GUI-first blank sketch

**User:** a novice or GUI-first composer with a rhythm, melody, chord, texture, or sample in mind.

**Trigger:** New project.

**Current path (2026-08-12, through sprint 609):** `New` opens a focused blank workspace with direct Instrument, Sample, Drums, Audio, and Lovelace intents. **Add an instrument** or `⌘/Ctrl-Shift-T` creates one selected track plus a one-bar starter clip, enables that bar as the transport loop, opens the Browser and piano roll, and focuses sound search. Drums opens a labelled one-bar step grid backed by a real shared kit: Kick, Snare, hats, toms, cymbals, and Clap select distinct native voices, while accent/normal/ghost dynamics survive DSL and GUI crossings. Audio creates and arms an empty capture destination; Lovelace creates a valid starter track and opens Source. Populated projects keep Instrument and Sample direct while a compact More menu discloses the other three intents. Clip-producing Add actions land at the snapped playhead, and a dropped WAV now lands at its arrangement drop time. The Browser follows explicit selection; typing a filter and pressing ArrowDown auditions an isolated candidate, Enter commits once, and Escape cancels without changing the project. MIDI choices use bounded musical phrases; effects on pure-audio tracks use the first real region and hide incompatible instrument/pattern actions. Copper Sunrise remains available as an explicit demo.

**Remaining problems:**

- Browser audition uses bounded real MIDI phrases and a real-region path for audio-track effects, but it does not yet phase-lock to the running transport, expose region choice, or browse/audition samples before placement.
- The Drum intent now starts a truthful synthesized kit with separately audible rows, but choosing/replacing samples, choke groups, per-row routing, probability/ratchet operations, and whole-beat transforms still need a rack workflow.
- The armed Audio destination is ready for the existing capture path, but it is represented by a silent placeholder instrument until the first audio clip exists; device/permission preflight still needs a release-grade loopback workflow.
- The browser-preview and first-loop paths are proven compositionally through UI state, project save/reopen, emitted-source re-import, and native render, but still need one packaged-app audible/file smoke harness and elapsed-time measurements.
- Double-click creation and compatible preset/sample drop-between-tracks behavior remain incomplete.

**Target path:**

1. `New` opens a quiet, blank composition shell with one obvious **Add sound** action and optional small recent/template affordances.
2. The user chooses a high-level intent—instrument, drums, microphone/audio, sample, or DSL—without choosing a full routing topology.
3. The contextual browser opens already narrowed to compatible material, focuses search, and previews under keyboard/pointer navigation.
4. Committing creates/selects the destination and a starter clip or recording slot; playback/loop is ready.
5. First input is heard immediately. The editor discloses the most likely next controls for that object.

**Shortest useful variants:**

- Double-click empty arrangement space → create compatible track + clip at that time → open editor.
- Drag a preset/sample into empty space → create the appropriate track and clip automatically.
- Press a global Add shortcut → type a sound/category → Enter creates and selects it.
- “Open demo” and curated templates remain explicit alternatives, not the meaning of New.

**Acceptance evidence:** the cold-start GUI now creates an editable, already-looping bar without scrolling, deleting demo material, choosing a target twice, opening a modal, or separately defining a loop. Search → audition → commit/cancel and one-step undo are exercised in interaction tests and the running browser. A four-note project survives native save/reopen and source re-import and renders audibly. One packaged interaction/audio trace and elapsed-time distribution remain before W1 is release-complete.

## UC-I2 — DSL-first sketch

**User:** a seasoned Lovelace author who can express a musical structure faster in text.

**Trigger:** new `.lace`, an idea copied from notes/chat, or a source edit in an existing project.

**Observed capability (sprints 602 and 607):** `.lace` can be opened/auditioned and the DAW emits `.lace`; compiler-to-audio workflow tests are broad. A docked Source workspace now starts from the current GUI program, protects a local draft from GUI changes, evaluates the whole song through the real parser/importer/audio-graph path, and commits one undoable Session only after validation. Invalid drafts remain editable while the last valid project keeps playing. From Blank or the populated Add menu, **Write Lovelace** creates a valid starter track/clip at the current musical time and puts Source under the user's hands instead of opening a generic chooser. Source ranges, scoped evaluation, completion, and source↔GUI object identity are not yet available.

**Target path:**

1. Open the source workspace with a minimal valid song or a scratch evaluator.
2. Type or paste an expression/pattern; diagnostics appear at the responsible range without blocking unrelated valid material where safe.
3. Evaluate the smallest meaningful scope: expression, pattern, track, section, or song.
4. Hear the change while preserving playhead/loop and, when musically safe, active playback.
5. Select the corresponding GUI object or remain in source. Both show the same named musical entity.

**Key accelerators:** evaluate selection, evaluate current declaration, jump source ↔ GUI object, command completion from the actual stdlib/plugin catalog, inline duration/note previews, and error recovery that never destroys the last audible version.

**Acceptance evidence:** edit one note, transform, effect parameter, and section in source while looping; each becomes audible and appears in the GUI without reopening or flattening the project.

## UC-I3 — Hybrid GUI/DSL sketch

**User:** a composer who wants graphical timing and textual structure or generative logic.

**Trigger:** the current representation becomes slower than the other.

**Target path:**

1. Select a clip, pattern, track, device, automation curve, or section.
2. Invoke **Show in source** or **Show in GUI**.
3. The destination opens on the same entity, with selection and playback context retained.
4. Edit and audition.
5. Cross back without a save/export/import ceremony.

**Failure states:** unsupported source remains visible and safe; concurrent incompatible edits require an explicit choice; generated formatting changes never masquerade as semantic edits.

**Acceptance evidence:** a named pattern can be drawn, transformed in DSL, expression-edited in the piano roll, and saved with reference identity and audible meaning intact.

## UC-I4 — Play a MIDI idea

**Preconditions:** one input is available; an instrument track is selected or can be created.

**Target path:**

1. Playing a controller previews the selected instrument without requiring record arm.
2. `Record` makes the destination and count-in state explicit; the most recently used input is selected.
3. The take lands at the playhead/loop, preserves note velocity, sustain, and pitch bend, and begins looping when capture ends if loop capture was chosen.
4. Timing correction is offered as a reversible next action, not silently baked.

**Exceptional paths:** no device, device disconnect, permission failure, latency overload, no selected destination, overdub collision. Each must keep the existing project safe and offer one direct recovery action.

**Acceptance evidence:** a real or simulated MIDI stream travels through input → preview → capture → clip → playback → save/reopen with timing and controllers intact.

## UC-I5 — Record microphone or line input

**Observed entry (sprint 607):** **Record audio** creates an empty, selected destination, arms it, closes competing workspaces, and points directly to Input and Record. The destination emits, reparses, and renders valid silence before a take, so setup cannot add accidental sound. This removes track-construction friction; it does not replace the capture/device evidence below.

**Observed durability (sprint 611):** after count-in, independently valid WAV segments publish every two seconds with the immutable armed-track destination. Normal Stop stitches the prefix and tail; crash startup validates and promotes the newest usable prefix through the same explicit recovery decision as the Session. The newest interval remains the bounded-loss window.

**Target path:**

1. Add/choose audio track; the input meter confirms signal before record.
2. Arm exposes input, monitoring mode, and count-in together. Feedback-prone monitoring defaults conservatively.
3. Record starts predictably and shows elapsed/count-in state near transport and track.
4. Stop creates an audio clip aligned to the target beat; playback is one action away.
5. Rename, trim, normalize, fade, comp, or discard remain contextual.

**Acceptance evidence:** fault-injected permissions and missing devices are recoverable; a loopback fixture verifies captured duration/alignment; a rendered session proves the new clip enters the same track strip, buses, and master chain as imported audio.

## UC-I6 — Start from a sample or audio file

**Observed entry (sprints 607 and 609):** Sample remains a direct action in Blank and the populated selection bar. Picker-created samples preserve the musical time captured when the dialog opened, and OS-dropped WAVs create at the snapped arrangement drop time instead of always at bar one. Target replacement and new-track creation share the same import helper. Once placed, the first real region can audition candidate effects without a project edit. Sample choice before placement, explicit landing affordances, broader formats, region selection, and drop-between-track distinction remain.

**Target path:**

1. Drag or choose an audio file anywhere an audio object can exist.
2. Hover/selection previews it; tempo-sync/original-speed choice is contextual and remembered.
3. Dropping between tracks creates an appropriate track; dropping on a track creates a clip; dropping on an instrument slot creates a playable sampler. The landing indication makes this distinction explicit.
4. The user hears the result at the drop time and can trim, loop, warp, reverse, fade, normalize, or repurpose it.

This follows the useful pattern in Bitwig’s [arranger clip workflow](https://www.bitwig.com/userguide/latest/arranger_clips_and_the_browser_panel/): context determines compatible content, and dropping between tracks can create the destination automatically.

## UC-I7 — Import MIDI, Lovelace, or a project

**Target path:** one Open/Drop surface identifies the file and previews the consequence before replacing the current document.

- Native project → restore complete state and view context.
- MIDI → import into new/existing tracks with channel and tempo choices only when ambiguous.
- `.lace` → audition safely, then open/merge as structured musical entities with preserved source.
- Unsupported/corrupt input → explain the exact failing object and keep the current project untouched.

**Acceptance evidence:** corpus-driven import → inspect → edit → save → reopen workflows, including multi-track MIDI, tempo changes, unsupported source regions, and malformed files.

## Cross-cutting optimization rules

- Creation carries destination context; never make a user choose the same track twice.
- Browsing begins focused and auditionable; “whatever you are thinking, start typing” is the benchmark behavior described by Bitwig’s [browser guide](https://www.bitwig.com/userguide/latest/common_browser_elements/).
- Preview and commit are distinct but adjacent. Cancel restores the prior sound.
- Safe defaults handle the common path; the interface asks questions only when the answer changes musical meaning or safety.
- The first loop should fit without horizontal navigation, and its editor should open with an appropriate note/drum/audio view.
- Every entry path produces the same shared objects so later arrangement, mixing, and source work does not care how the material began.
