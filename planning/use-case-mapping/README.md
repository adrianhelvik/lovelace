# Lovelace use-case map

This directory is the living product map for making Lovelace a first-class DAW and music DSL. It turns the broad goal—minimum time from an idea to hearing it—into observable user journeys, priorities, and evidence.

The map deliberately distinguishes three things:

- **Observed**: behavior verified in the current repository or running application.
- **Target**: the intended workflow and acceptance bar.
- **Hypothesis**: a frequency, user behavior, or design choice that still needs measurement.

## North star and guardrails

The north-star measure is **idea-to-audible latency**: elapsed time from a user deciding what they want to try until they hear a faithful-enough result to make the next musical decision. It includes finding, setup, entry, playback, and recovery—not just render time.

Supporting measures:

| Measure | Starts | Ends | Why it matters |
|---|---|---|---|
| First sound | New/open/import intent | Relevant sound is heard | Prevents setup from consuming inspiration |
| First loop | Blank or imported state | A repeating, editable musical idea plays | Measures the core sketch path |
| Edit-to-audition | Edit gesture begins | Updated sound is heard | Dominates time in iterative composition |
| Variation latency | Existing idea selected | A reversible alternate can be compared | Measures experimentation cost |
| Recovery latency | Mistake or dead end recognized | Last useful state is restored | Determines whether users explore freely |
| Representation crossing | GUI/DSL switch begins | Same musical object is editable in the other surface | Tests the defining dual-surface promise |

Guardrails prevent a short path from becoming a shallow or dangerous path:

- No silent loss when moving between GUI, project, and `.lace`.
- No destructive action without a clear target, immediate feedback, and reliable undo or confirmation.
- No common task that requires discovering a hidden context menu.
- No expert accelerator that is the only way to complete a core task.
- No beginner simplification that removes the underlying musical model.

## Artifacts

- [Task and priority model](task-priority-model.md) — frequency bands, opportunity scoring, and the complete job inventory.
- [Idea to sound](idea-to-sound.md) — starting paths for GUI, DSL, MIDI, microphone, audio, and imports.
- [Compose and arrange](compose-and-arrange.md) — note entry, clips, patterns, variation, structure, and performance-oriented sequencing.
- [Sound design and mix](sound-design-and-mix.md) — instruments, effects, modulation, automation, routing, and comparison.
- [Record, perform, and finish](record-perform-finish.md) — capture, correction, live use, export, and delivery.
- [DSL/GUI parity](dsl-gui-parity.md) — the shared-model contract and transitions between representations.
- [Validation strategy](validation-strategy.md) — confidence based on complete workflows, rendered sound, semantic round trips, and measured interaction.
- [Current gap audit](current-gap-audit.md) — verified friction and the prioritized improvement queue.
- [`idea-to-sound-loop.strok`](idea-to-sound-loop.strok) — source for the core feedback-loop diagram.
- [`surface-parity.strok`](surface-parity.strok) — source for the shared-model diagram.
- [`source-evaluation-flow.strok`](source-evaluation-flow.strok) — source for the last-valid hot-evaluation contract.
- [`drum-kit-shared-model.strok`](drum-kit-shared-model.strok) — source for the pitch identity shared by the step grid, DSL, preview, and render.
- [`browser-preview-generation.strok`](browser-preview-generation.strok) — source for the generation-safe note/audio Browser preview contract.
- [`crash-recovery-flow.strok`](crash-recovery-flow.strok) — source for alternating durable checkpoints and the explicit startup decision.
- [`recording-checkpoint-journal.strok`](recording-checkpoint-journal.strok) — source for bounded valid-WAV capture segments, fallback, promotion, and safe cleanup.

## How decisions are made

1. Start with the highest-frequency musical decision loops, not the largest feature checklist.
2. Count all visible steps, target acquisition, mode changes, waits, and required memory.
3. Remove steps by carrying context forward, choosing safe defaults, supporting direct manipulation, and auditioning in place.
4. Move irreducible complexity into contextual inspectors, searchable browsers, or explicit advanced states.
5. Implement the smallest coherent workflow improvement and validate the whole path.
6. Re-audit the running application. Update this map when evidence changes the priority.

This applies [Hick's Law](https://lawsofux.com/hicks-law/) to time-critical choices, [Fitts's Law](https://lawsofux.com/fittss-law/) to dense editing targets, [Jakob's Law](https://lawsofux.com/jakobs-law/) to established DAW expectations, [Tesler's Law](https://lawsofux.com/teslers-law/) to irreducible music-production complexity, and the [Doherty Threshold](https://lawsofux.com/doherty-threshold/) to the edit/audition loop. Familiarity is a starting point, not a reason to copy another DAW's accidental complexity.

## Reference benchmark

Bitwig is useful because its official guide treats clips as the smallest loopable musical idea, pairs a fixed Arranger with an improvisational [Clip Launcher](https://www.bitwig.com/userguide/latest/the_clip_launcher/), invokes browsers in a context that narrows relevant material, and applies per-note expression and operators in a selection-aware inspector. The benchmark is the resulting task fluency, not visual resemblance.

## Current status

The map begins from repository and live-app evidence on 2026-08-12. Frequency values are product hypotheses until Lovelace has task telemetry or observed usability sessions. Implemented vertical slices now cover blank-project ownership, direct Instrument/Sample/Drums/Audio/DSL entry, playhead-aware creation, a loop-ready first instrument, a shared pitch-addressed drum-kit foundation, guarded phrase-context instrument/effect/pattern audition, real-region audio effect A/B, durable Session/Source and bounded in-flight recording recovery, calmer global controls, selection actions plus core track properties, and guarded whole-song source evaluation. Packaged real-device kill validation, rack-level drum design, transport/sample-library-aligned audition, deeper inspector contexts, source↔GUI ownership, scoped evaluation, and nonlinear composition remain open.
