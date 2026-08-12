# Sprint 604 — Compare effects before committing

## The pain

The Browser's instrument rows had become safe to explore, but every effect or saved chain click still appended immediately. Comparing five filters meant five project mutations and five undo steps. The mismatch was especially sharp because both choices lived in adjacent tabs with nearly identical row styling.

## Decision

Effects use the same explicit preview/commit grammar as instruments while respecting the signal type:

1. Click, search → ArrowDown, or arrow traversal selects a candidate without changing the project.
2. On MIDI/instrument tracks, an isolated candidate Session appends the effect/chain and the existing native preview engine sounds it through the track's real instrument, inserts, shared-chain reference, routing, buses, sends, and master path.
3. **Add effect/Add chain**, Enter again, or double-click commits one chain edit.
4. Escape, Cancel, target/tab change, Browser close, or unmount stops and discards the candidate.
5. Audio-only and group targets cannot use the note-preview engine. They remain non-mutating and explicitly say audio preview is unavailable before offering Add/Cancel. Drag-to-track remains a deliberate direct-commit gesture.

The representative note remains a bounded first slice. Previewing the currently looping phrase is musically better for dynamics and time effects, but requires transport-owned candidate-graph swapping rather than a longer synthetic note.

## Changes

- Generalized the Browser audition bar so instruments, effects, and saved chains share one visible commit boundary.
- Added a chain-aware effect-candidate builder using the same `applyTrackEffects` semantics as commit; shared chain references preview the change that will actually be made.
- Reused the dedicated native Browser preview client for instruments and effects.
- Added effect candidate selection, arrows, Enter-again, double-click, Escape, target/tab cancellation, and selected-row feedback.
- Kept unsupported audio/group preview honest instead of substituting a fake oscillator or silently committing.
- Made the repository's strict TypeScript check green and added `pnpm typecheck` as a named validation command.

## Evidence

- `pnpm test` — 31 files / 359 tests passed. Workflow scenarios prove saved-chain and single-effect preview-before-commit, Enter commit, Escape cancel, selected destination, and guarded audio-only fallback. Candidate isolation covers ordinary and shared effect chains without project mutation.
- `pnpm typecheck` — strict TypeScript check passed after clearing the existing seven-error baseline.
- `pnpm build` — production frontend build passed; existing Tauri dynamic-import and >500 kB bundle warnings remain.
- Existing native graph tests prove the preview path retains the real rack and produces immediate non-silent live notes; catalog render tests cover every built-in effect kind.
- Live 1024×768 web shell — filtering `low-pass` then ArrowDown focuses and selects the row, shows `Previewing Low-pass filter on track 1`, and keeps Add/Cancel inside the 280 px Browser. Escape restores effect-search focus without a commit; audition then Enter commits and clears the candidate. `scrollWidth === clientWidth` throughout.

## Honest remainder

- The web shell cannot hear native preview. Audible confidence is compositional: candidate Session + preview IPC contract + native graph/rack render. A packaged loopback smoke trace remains.
- One held note is not enough context for compressors, gates, delays, reverbs, or tempo-synchronized modulation. Loop/phrase audition is the next material sound-comparison improvement.
- Audio clips need a native isolated audio-region preview path rather than the note engine; this slice keeps them safe but not audible.
- Applying to a shared chain intentionally previews and commits the consequence on every linked track, but the Browser bar does not yet name that multi-track reach before commit.
