# Product

<!-- impeccable:product-schema 1 -->

## Platform

Desktop studio with a Tauri-hosted web interface

## Users

- Seasoned electronic-music composers who can express an idea fastest in the Lovelace DSL, but still expect a complete direct-manipulation DAW when that is the better tool.
- GUI-first composers, including non-experts, who need familiar musical objects, immediate audition, safe defaults, and progressive disclosure rather than knowledge of the language.
- Hybrid users who move between code, MIDI or audio performance, and graphical editing during the same project.
- Visual artists and composers who want to time a cut or change an animation while listening to the song.

The primary situation is active composition: the user has a partial musical idea and wants to hear, judge, vary, arrange, and finish it without losing the idea to setup or navigation.

## Product Purpose

Lovelace combines a music language, a visual language and a desktop editor. People and agents can work on the same song and picture from either the source or the graphical controls. Success means minimizing the elapsed time and attention required to turn a musical intention into audible, editable sound, while preserving enough structure to keep developing it into a finished piece.

## Positioning

Each language has its own model. The DAW connects them through a project, a playhead and an undo history. A graphical change to a drawing edits its Strøk source in place. A user can use whichever representation is fastest for the operation at hand, cross between them without flattening or corrupting the work, and combine deterministic code, generative structures, recorded performance, and direct manipulation in one project.

## Operating Context

- Desktop production through the Tauri-hosted web interface, normally with keyboard and mouse and optionally with MIDI controllers, microphones, audio files, and external plug-ins.
- Projects may begin from typed Lovelace, a played performance, a sample, an imported MIDI file, a graphical pattern, or a reusable preset.
- Work alternates rapidly between auditioning, editing, navigating, comparing, arranging, mixing, and recovering from experiments.
- Music uses `.lace` and drawings, animation and film sequences use `.strok`. Each song in an `.lvld` project can contain its own Strøk source. Delivery formats include WAV, stems, MIDI, PNG and MP4.

## Capabilities and Constraints

The [Video workspace](daw/VIDEO.md) follows the song through tempo changes.
It edits placements, groups, images, clips, keyframe spans and sequence
shots. Expressions and imported components remain editable in the source.
The CLI and desktop app share the Strøk parser, motion planner and renderer.

Repository-observed capabilities include a linear arrangement, note and audio clips, piano-roll and drum editing, note expression, live MIDI and audio recording, instruments and effects, automation, macros and MIDI CC binding, buses, sends, ducking, sections, tempo changes, graph synths, sample editing, MIDI import/export, audio bounce/stems, and lossless preservation of source constructs the GUI cannot yet edit.

The current implementation is a single desktop-oriented SolidJS application backed by Rust audio, language, project, and Tauri layers. The language and DAW already share a typed session model, but editable GUI parity is not complete merely because source can be preserved. The current interface is capability-dense and several workflows rely on small controls, context menus, or prior knowledge.

Open product decisions are recorded in the use-case maps rather than silently resolved. These include the final session/clip-launching model, plug-in breadth and sandboxing expectations, collaboration/versioning scope, and the degree to which source editing lives inside the DAW versus beside it.

## Brand Commitments

- Product name: Lovelace.
- The product must feel like a serious expressive instrument, not a simplified teaching toy and not a programming demo with a thin GUI.
- Bitwig Studio is the explicit capability and workflow benchmark for the GUI; Lovelace's lossless DSL/GUI duality remains its own mechanism rather than an imitation of Bitwig's surface.

## Evidence on Hand

- The language, compiler, runtime, audio engine, and high-confidence render workflows live under `src/`, `tests/`, and `examples/`.
- The DAW and Tauri integration live under `daw/src/` and `daw/src-tauri/`.
- `planning/lossless-shared-model.md` records the completed shared-model and round-trip work.
- `planning/piano-roll-fluidity-audit.md` records a detailed interaction audit of the note editor.
- `tests/daw_workflow/` is the principal end-to-end language-to-audio evidence suite.
- `scripts/fixtures/copper_sunrise.lace` and `examples/` provide real musical fixtures rather than synthetic API examples.

No user research recordings, task telemetry, accessibility study, public customer claims, or comparative benchmark results are currently present. Future work must label behavioral-frequency estimates as hypotheses until measurement exists.

## Product Principles

1. **Idea to sound is the north star.** Optimize the complete intent-to-audition loop, not isolated click counts.
2. **One musical truth, two first-class surfaces.** GUI and DSL operations must preserve the same structure and remain safely interchangeable.
3. **Common actions stay close; depth appears in context.** Frequent editing and audition controls remain immediate while advanced routing, modulation, and metadata use progressive disclosure.
4. **Every gesture answers quickly and can be reversed.** Audible or visible feedback should be immediate, experiments should be cheap, and undo/recovery should be trustworthy.
5. **Prove music, not implementation trivia.** Prefer workflow, round-trip, render, and perceptual evidence over routine unit tests that only restate code.

## Accessibility & Inclusion

GUI-first use cannot depend on hidden shortcuts or pixel-precise targets, and expert speed cannot depend on pointer use alone. Core composition flows should be reachable by keyboard and direct manipulation, expose meaningful accessible names and focus behavior, avoid color-only state, and tolerate different motor precision. Product-specific assistive-technology research remains an open need.
