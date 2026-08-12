# Sprint 601 — Hear first, commit once

## The pain

Instrument rows in the Browser immediately rewrote the target track. Comparing six sounds created six project edits, polluted undo history, and made exploratory listening indistinguishable from commitment. The destination was finally explicit after sprint 599, but the action was still unsafe and pointer-heavy.

## Decision

Treat Browser instrument selection as an auditory preview, not a project edit:

1. Search remains focused when the Browser opens.
2. `ArrowDown` moves to and auditions the first result; arrow keys continue through visible results.
3. A click or keyboard move compiles the candidate in an isolated native preview graph using the target track's real signal path.
4. Existing track material supplies the audition pitch when possible; an empty track uses middle C.
5. `Enter` on the auditioned row, double-click, or **Use sound** commits exactly once.
6. `Escape`, **Cancel**, target change, tab change, Browser close, or unmount stops the preview without changing the project.

The explicit commit bar is adjacent to the result and names both sound and destination. Dragging a preset onto a track remains the expert direct-apply path because its destination and intent are already explicit.

## Changes

- Added an isolated preset-audition session builder that never mutates canonical project state.
- Added a dedicated native preview client so sound browsing cannot steal voices from piano-roll or live-MIDI preview.
- Added selected-row feedback plus an adjacent Cancel / Use sound commit bar.
- Added keyboard traversal, Enter-to-commit, and Escape-to-cancel.
- Kept targetless presets disabled and cancel audition automatically when context changes.
- Split effect and pattern library rendering out of the growing Browser component along stable workflow boundaries.
- Gave the Patterns tab its own accurate search placeholder.

## Evidence

- `pnpm test` — 29 files / 353 tests passed. Workflow coverage proves targetless safety, preview-before-commit, cancel, search → ArrowDown → Enter, effect/pattern destination preservation, and candidate-session isolation.
- `pnpm build` — production frontend build passed; the existing Tauri dynamic-import and >500 kB bundle warnings remain.
- The existing native preview contract tests cover generation-safe preparation, sounding-state reconciliation, stopping, and disposal. The new workflow feeds that exact engine rather than a substitute oscillator.
- Live 1280×800 workflow — Add instrument focused Browser search; typing `sub sine` then ArrowDown focused and selected the only result and exposed `Previewing Sub Sine on track 1` with Cancel / Use sound.
- Live commit/undo — Enter removed the preview state and changed the track expression; one Undo restored the original expression.
- Live cancel — starting the audition again and pressing Escape restored search focus, left the original instrument unchanged, and removed the preview bar.
- Live geometry — the 280 px Browser retained all commit controls inside its bounds and the document remained `scrollWidth === clientWidth` at 1280 px.

## Honest remainder

- Browser automation cannot prove audible output in the web-only preview; native audio confidence is composed from the candidate-session contract and the native preview-engine tests. A packaged-app smoke harness with an audio loopback or captured preview buffer would close that evidence gap.
- Effect rows and effect chains still append immediately. Safe effect comparison needs an isolated signal-chain audition or reversible preview transaction rather than pretending an insert is equivalent to an instrument note.
- The audition gesture uses one representative pitch, not a user-selectable phrase or the current loop. Phrase/clip audition would improve timbral judgment for rhythmic and evolving sounds.
- Global source/GUI parity and the complete blank → notes → audible render → save/reopen benchmark remain open.
