# Sprint 602 — Make the DSL a composing surface

## The pain

Lovelace already imported and emitted `.lace`, but the DAW exposed emitted source only as a read-only inspector artifact. An expert could not move from a graphical project to text, make a structural edit, and hear it without a file/export/import ceremony. Invalid source import also belonged to a file workflow rather than a protected live-draft workflow.

## Decision

Add a docked source workspace beside the arrangement and give it a strict last-valid contract:

1. Opening **Source** emits the current GUI session into a focused editor.
2. A local draft is never overwritten. If the GUI changes meanwhile, the editor names the conflict and offers an explicit **Reset from GUI**.
3. `⌘/Ctrl-Enter` or **Apply & play** sends the in-memory draft through the real parser, importer, canonical emitter, and native audio-graph constructor off the UI thread.
4. Failure leaves project history, GUI state, and playback untouched and keeps the draft plus diagnostic visible.
5. Success creates one history entry, updates the GUI Session, restores its loop state, and plays through the normal transport.
6. An unchanged source can be played without manufacturing a history entry.

The initial surface is intentionally a text editor, not a fake IDE. Source-range ownership, syntax highlighting, completion, and evaluate-selection/declaration need compiler/editor infrastructure and remain subsequent slices.

## Changes

- Added in-memory `.lace` import alongside file import, sharing the same importer and relative sample-duration context.
- Added an asynchronous Tauri evaluation command that rejects a draft unless the imported canonical session constructs a native audio graph.
- Added a source bridge with generation-safe GUI emission; a late response cannot replace a newer session snapshot.
- Added a docked source workspace with draft/synced/conflict/checking/error states, explicit reset, Tab indentation, guarded close, and `⌘/Ctrl-Enter` evaluation.
- Added a persistent **Source** header toggle and `⌘/Ctrl-Shift-L` shortcut; Source and Browser close one another in every open path and persisted restoration so they share one width budget.
- Persisted source-pane visibility with the rest of the workspace.
- Reused the source bridge in the existing Session inspector instead of keeping a second IPC wrapper.
- Added and audited [`use-case-mapping/source-evaluation-flow.strok`](use-case-mapping/source-evaluation-flow.strok) as the safety-contract diagram.

## Evidence

- `cargo test -p lovelace-daw --lib` — 280 backend tests passed. The new scenario proves a valid source program imports three notes and constructs the graph; malformed syntax returns an error and no Session.
- `pnpm test` — 31 files / 356 tests passed. Source-workspace scenarios prove invalid draft retention, canonical normalization after success, conflict protection, explicit reset, and stale emission-response rejection.
- `pnpm build` — production frontend build passed; existing Tauri dynamic-import and >500 kB bundle warnings remain.
- Live 1280×800 web shell — Source opens as a 589 px dock, closes the Browser, leaves a 691 px arrangement area, and causes no page overflow. The unavailable-desktop-bridge state is explicit rather than a raw exception.
- Live 1024×768 web shell — Source is 471 px, its three toolbar actions remain visible, the other project surfaces retain 553 px in total, the global header remains one row, and `scrollWidth === clientWidth`. Opening Browser closes Source; opening Source closes Browser.
- `strok render` plus visual inspection — the source-evaluation flow is legible at 1600×780; `strok audit` reports no suggestions.

## Honest remainder

- The packaged Tauri editor path is covered compositionally (component workflow + IPC command + compiler/audio tests), but this environment's collaborative browser cannot execute Tauri IPC. A packaged-app interaction/audio capture should prove the complete click/type/hear loop.
- Diagnostics are backend strings, not editor ranges with inline markers and phase-specific recovery.
- Evaluation is whole-song and immediate. Selection/declaration/track scopes and next-beat/next-bar swap policies are not implemented.
- Applying source rebuilds importer-assigned IDs and clears selection/editor targets. Source ownership ranges are required for Show in source / Show in GUI and stable object focus.
- The textarea has no syntax highlighting, completion, formatting command, minimap, or large-file virtualization.
- Source more expressive than the Session model remains preserved where the importer supports it, but the workspace still needs a pre-commit structural-loss preview for ambiguous materialization.
