# Task and priority model

## The model

Music production is a nested feedback system. A composer makes hundreds of tiny listen–judge–change decisions inside a smaller number of structural decisions and a handful of setup/delivery operations. Optimizing a rare export dialog while note audition is slow is mathematically and experientially wrong.

Frequency bands are session-level hypotheses:

| Band | Typical rate | Examples | Weight |
|---|---:|---|---:|
| F5 — continuous | Tens to hundreds per session | Play/stop, select, draw, move, resize, audition, parameter tweak, undo | 5 |
| F4 — recurrent | Several to tens per session | Find a sound, duplicate, loop, quantize, navigate, solo, create variation | 4 |
| F3 — structural | A few per session | Add tracks, arrange sections, route, record a take, add automation | 3 |
| F2 — project | Roughly once per session/project | New/open/save, global tempo, mix setup, export preview | 2 |
| F1 — occasional | Less than once per project | Configure devices, manage libraries, repair preservation, change metadata | 1 |

For each opportunity, score:

`priority = frequency × friction × flow_sensitivity × reach × confidence ÷ effort`

Where:

- **Friction (1–5)** combines steps, pointer travel, decision count, hidden state, wait, and error recovery.
- **Flow sensitivity (1–4)** is highest when interruption can erase a fleeting idea or invalidate an A/B judgment.
- **Reach (1–3)** counts GUI-first, DSL-first, and hybrid users materially helped.
- **Confidence (0.5–1.0)** reflects observed behavior versus an untested hypothesis.
- **Effort (1–5)** is used to sequence comparable opportunities, never to excuse a missing core capability.

Correctness, losslessness, accessibility, and crash/data-loss risks are gates, not factors. A high-scoring shortcut does not outrank a broken project or corrupted source.

## Composer job inventory

### Orient and begin

| Job | Frequency | GUI-first desired path | DSL-first desired path | Success evidence |
|---|---:|---|---|---|
| Start a blank idea | F2 | New → choose intent or add sound → hear | New source → type/evaluate | First relevant sound without deleting demo content |
| Resume recent work | F2 | Launch/recent → project restored at prior view/playhead | Open file → evaluate from prior context | No search dialog for the common recent case |
| Set tempo/groove/key | F2–F3 | Edit in transport; audition immediately | `tempo`, signature, scale context | All editors and playback agree |
| Understand current state | F4 | Selection, playhead, loop, mute/solo, record, dirty state are legible | Diagnostics point to source object | No memory of hidden modes required |

### Create musical material

| Job | Frequency | GUI-first desired path | DSL-first desired path | Success evidence |
|---|---:|---|---|---|
| Find and audition a sound | F4 | Add/select track → contextual browser focused → arrows audition → commit | Name/search/call instrument; hot evaluate | Search never mutates an unrelated target |
| Draw or paint notes | F5 | Open/create clip → gesture notes → hear on entry | Type pattern → hot evaluate | One gesture creates an audible event |
| Play notes from MIDI/typing | F5 | Arm/focus → play with immediate preview | Bind/live-evaluate input | Low latency, clear focus and octave state |
| Build drums | F4–F5 | Add drum track → step grid/paint → loop | Pattern/grid operators | First beat in seconds, velocity and ratchet nearby |
| Record MIDI | F3–F4 | Select/arm → count-in → play → loop result | Capture to named pattern | Timing, sustain, bend, undo verified |
| Record audio | F3 | Select input/arm → monitor → count-in → record | Declare/import resulting file | Input safety, latency, placement, and recovery verified |
| Import sample/MIDI/DSL | F2–F3 | Drop/open → preview → place in context | Import/include → evaluate | Type is inferred, source remains recoverable |

### Iterate and express

| Job | Frequency | Desired behavior | Success evidence |
|---|---:|---|---|
| Move/resize/copy notes or clips | F5 | Direct manipulation, snap override, immediate update, keyboard equivalents | Real pointer/keyboard flow test plus session diff |
| Audition selection/context | F5 | Preview on entry, move, pitch, preset, and sample navigation | Audible response stays beneath interaction threshold |
| Undo/redo experiment | F5 | One musical gesture is one history step; redo remains coherent | Cross-component history scenario |
| Quantize/humanize/transpose | F4 | Selection-aware, previewable, reversible transformation | Musical before/after fixture; no unrelated mutation |
| Create variation | F4 | Duplicate/link/unique/bake choices appear where clips are manipulated | Reference semantics round-trip and sound differs as intended |
| Edit velocity/expression | F4–F5 | Relevant lane/inspector follows selected notes | Render proves bend/vibrato/tremolo or controller curve |
| Automate/modulate a parameter | F3–F4 | Touch parameter → expose automation/modulation in context → record/draw | Parameter motion is visible, audible, serializable |
| Compare alternatives | F4 | Reversible A/B without level or playhead surprises | Switching is fast enough for auditory memory |

### Structure and perform

| Job | Frequency | Desired behavior | Success evidence |
|---|---:|---|---|
| Loop a phrase | F4 | Select time/clip → loop, play | Loop boundaries and playback agree |
| Turn sketch into song | F3 | Duplicate/arrange sections, markers, tempo/signature changes | Complete arrangement plays deterministically |
| Improvise with clips/scenes | F3–F4 for relevant genres | Create slots/scenes → launch quantized → capture to arrangement | Live decisions record back into editable structure |
| Navigate/zoom | F5 | Focus follows pointer/selection; common destinations are one gesture | Long-project workflow without disorientation |
| Group and organize | F3 | Multi-select → group/name/color/collapse | Structure aids focus without changing sound |

### Shape sound and space

| Job | Frequency | Desired behavior | Success evidence |
|---|---:|---|---|
| Tweak instrument/effect | F5 | Controls adjacent to selected device; live response | Parameter path updates sound and project atomically |
| Add/reorder/bypass effects | F3–F4 | Contextual `+`, searchable browser, drag/reorder, obvious bypass | Render and GUI order agree |
| Map macros/controllers | F2–F3 | Touch target → map/learn → move hardware | Input event changes intended parameter only |
| Balance volume/pan | F5 during mix | Large nearby targets, meters, selection-aware controls | Stereo render and persisted values agree |
| Route buses/sends/ducking | F2–F3 | Existing track context carried into routing view | Multi-track render proves topology and stereo integrity |

### Finish, share, and recover

| Job | Frequency | Desired behavior | Success evidence |
|---|---:|---|---|
| Save/version | F2–F4 | Automatic dirty state, explicit save, safe recoverable versions | Restart/reopen scenario is identical |
| Diagnose silence/wrong sound | F2–F4 | Signal path and status expose the first broken link | Fault-injection scenarios give actionable feedback |
| Export mix/stems/MIDI | F1–F2 | Export intent → defaults from project → progress → audition/reveal | Artifact duration, channels, peaks, and content validated |
| Preserve unsupported DSL | F1 but critical | Read-only source region is named, visible, and byte-preserved | Golden round trip |

## Weighting conclusions

The dominant investment should go to the loop:

`select context → create/change one musical fact → hear it → compare → keep or undo`

This favors contextual browsers, direct creation, stable selection, immediate preview, keyboard parity, and coherent history. It places launcher-style improvisation above many one-off management features because it compresses repeated variation and arrangement work for loop-based composers. It also makes source hot-evaluation and GUI/DSL crossing core workflow work, not developer tooling.

## Measurement plan

Instrument anonymous local development measurements before treating the weights as facts:

- action counts grouped by musical intent, never project content;
- time from new project to first playback with non-empty material;
- time between an edit and next playback/preview;
- command/context-menu/browser invocation and cancellation rates;
- undo within five seconds of an action as a possible error signal;
- pointer travel and repeated open/close cycles for the same panel;
- workflow benchmark results for novice GUI, expert GUI, expert DSL, and hybrid routes.

Measurements must be opt-in outside development and must not capture notes, audio, source, names, file paths, or plug-in data.
