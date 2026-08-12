# Sprint 605 — Hear the musical choice

## The pain

Safe Browser audition still reduced a track to one representative held note. That was enough to distinguish oscillators, but weak evidence for envelopes, polyphony, rhythmic patterns, delays, gates, compressors, and modulation. Saved-pattern rows were worse: one click immediately replaced the selected clips, so browsing was project editing rather than listening.

## Decision

Browser comparison uses a short, bounded musical phrase and one common preview/commit grammar:

1. Instrument and effect candidates take the earliest note-bearing MIDI clip on the target track, preserve chord timing, velocity, pan, rests, and repeated-note retriggers, and audition at project tempo for at most eight beats.
2. If the track has no notes, a representative fallback note keeps a new-track sound choice audible.
3. Saved patterns audition their own notes through the target track's current sound without touching the project.
4. **Use sound**, **Add effect/chain**, or **Use pattern** is the only click-path commit. Enter again and double-click are expert equivalents; Escape/Cancel/context change stops and discards.
5. Phrase scheduling begins only after the exact native graph generation reports ready. A late or failed compile cannot leak an old or mistimed phrase into a newer choice.
6. Audio-only and group destinations remain honest, guarded non-audible choices until an isolated native audio-region path exists.

## Changes

- Made native preview preparation awaitable and generation-safe, including same-choice retry after a compile failure.
- Added a bounded polyphonic phrase scheduler with musical-clock timing, cancellation, overlapping-pitch accounting, and an explicit off/on boundary for same-pitch retriggers.
- Replaced the representative-pitch audition payload with notes, phrase window, and fallback pitch.
- Routed instrument/effect candidates through track material and saved patterns through their own material.
- Brought saved-pattern rows into Browser selection, keyboard traversal, preview feedback, explicit commit, and cancellation while preserving deliberate drag-to-clip application.

## Evidence

- `pnpm test` — 32 files / 362 tests passed. Workflow coverage proves pattern preview-before-commit and the existing instrument/effect commit/cancel contract; focused contracts prove graph readiness/supersession/retry, chord timing, same-pitch retrigger, cancellation, fallback, candidate isolation, and phrase selection.
- `pnpm typecheck` — strict TypeScript check passes.
- `pnpm build` — production frontend build passes; existing Tauri dynamic-import and bundle-size warnings remain.
- Live 1280×800 Browser check — pattern search and keyboard selection expose one selected row and an in-bounds Use/Cancel boundary; Escape restores search without mutation, and Enter-again applies the three-note fixture and clears the candidate. `scrollWidth === clientWidth`; the Browser remains 280 px wide. The prior instrument/effect slice separately proved the same shared bar at 1024×768.
- Native graph/rack evidence remains compositional: the readiness client drives the already-tested exact native preview engine, while the scheduler proves the event stream supplied after readiness.

## Honest remainder

- The web shell cannot produce native audio, so a packaged interaction-plus-loopback artifact is still required for end-to-end audible timing confidence.
- The phrase begins at its first note when a choice is selected. It does not yet remain phase-aligned with a running transport loop or preserve pre-roll/tail state between candidates.
- Audio clips and samples need an isolated audio-region preview engine rather than the MIDI note engine.
- Pattern commit still targets the current clip selection; the Browser track destination describes the audition voice. The starter workflow carries those contexts together, but a later placement-oriented Browser should make clip insertion/replacement scope explicit.
- Per-note pitch curves and periodic expression are not yet driven through live phrase preview; velocity and pan are preserved.
