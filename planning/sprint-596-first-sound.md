# Sprint 596 — Own the first sound

## The pain

`New` loaded a finished seven-track demo. A GUI-first composer began by deciding what to delete, and the browser could silently treat the first track as its destination when no target was explicit. The bundled song demonstrated capability but occupied the product's most important creative starting point.

## Decision

New means blank. Copper Sunrise remains valuable as an explicit demo. A blank project asks for musical intent in the initial viewport, and its primary instrument route establishes every piece of context required for the next decision:

`Add instrument → one track + one one-bar clip → selected destination → piano roll + focused sound browser`

The initial instrument remains an audible sine patch, so sound choice is optional. The browser may change a track only when that destination is explicit and still exists.

## Changes

- Added one authoritative Rust blank-session constructor and made the Tauri `new_project_session` command use it.
- Kept Copper Sunrise behind a new explicit demo command and matching browser fallback.
- Added a focused blank-project workspace with Instrument, Sample, Open, and Demo routes.
- Extracted starter-track creation and numeric ID policy from the large App component.
- Made adding a starter track select its track and clip; the first-run route also opens the piano roll and browser.
- Focused browser search on open and removed the implicit first-track fallback.
- Added a visible “Select a track…” destination and disabled mutating browser choices while targetless.
- Made sample-track creation select the new destination too.
- Stopped native-loop/stop calls from leaking a low-level Tauri `invoke` TypeError into ordinary browser development.

## Evidence

- `cargo test -p lovelace-daw project::tests` — 16 project/session/demo tests passed, including the blank-session contract and the existing Copper Sunrise render/analysis/round-trip evidence.
- `pnpm test` — 23 files / 342 tests passed. The new workflow test starts from a blank session, drives the primary action through the real starter-track model, and verifies one selected destination and clip. It separately proves a targetless browser cannot mutate track one, then becomes usable after explicit selection.
- `pnpm build` — production frontend build passed; existing Tauri dynamic-import and >500 kB chunk warnings remain.
- Live 1280×800 browser check — blank choices are in the initial viewport; Add instrument opens one piano roll plus the browser; browser target is `track 1`; the filter input owns focus; no technical transport error is shown.
- Impeccable mechanical detector — no findings across the changed UI surface.

## Honest remainder

This is the first vertical slice, not the whole work package:

- browser choices commit immediately; transactional audition, cancel-to-original, and keyboard Enter/Escape semantics remain;
- Drum, microphone, and DSL are not yet first-run intents;
- drawing/recording the first musical event still needs the complete W1 workflow benchmark through audio and save/reopen;
- the global header and transport remain overloaded at 1280 px;
- the piano roll and browser are simultaneous after Add, which is productive on desktop but needs a minimum-width behavior audit.

Those remain in `planning/use-case-mapping/current-gap-audit.md` in priority order.
