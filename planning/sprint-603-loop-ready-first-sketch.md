# Sprint 603 — Make the first sketch loop-ready

## The pain

The blank-project **Add an instrument** route already created the right track, clip, selection, Browser, and piano-roll context, but it left the transport loop undefined. The persistent Loop control was disabled, so turning the starter bar into the repeating decision loop promised by the start workspace required finding a ruler/menu gesture or using **Loop selection**. The expert `⌘/Ctrl-Shift-T` shortcut also took a different, less complete route than the primary button.

## Decision

Starting the first instrument is one product journey, regardless of pointer or keyboard:

`blank → instrument track + one-bar clip → selected clip/track → Browser search + piano roll → one-bar transport loop enabled`

Later track additions keep the ordinary add-track behavior and never replace an established loop. Playback remains explicit: drawing already gives immediate note preview, while auto-starting a repeating transport from the first edit would be surprising.

## Changes

- Added `startInstrumentSketch`, a small workflow boundary that builds on the ordinary track constructor and returns the starter clip's beat range.
- Made the blank-state primary action enable that range as the transport loop.
- Made `⌘/Ctrl-Shift-T` use the complete starter journey when the project is blank and retain ordinary add-track semantics thereafter.
- Updated shortcut help to name the conditional behavior.
- Extended the first-workspace interaction scenario to require a `[0, 4]` loop at the default 4/4 meter.
- Added one native workflow test that carries the four-note first loop through project save/reopen, canonical source emission, source re-import, and deterministic stereo rendering.

## Shortest measured path

Counting intentional actions rather than pointer travel:

| Variant | First audible note | Four-note repeating loop | Optional sound choice |
|---|---:|---:|---:|
| Novice GUI | **Add an instrument** + first draw = 2 | Add + four draws + Space = 6 | type/filter + ArrowDown audition + Enter commit = +3 |
| Expert GUI | `⌘/Ctrl-Shift-T` + first draw = 2 | shortcut + four draws + Space = 6 | same keyboard search/audition/commit = +3 |

The loop-selection/toggle step is gone. Saving is one additional `⌘/Ctrl-S` action once a project path is established; first Save still requires choosing a path, an operating-system interaction excluded from the musical action count.

## Evidence

- `pnpm test` — 31 files / 356 tests passed. The real blank-start workflow helper now must return one selected destination, one starter clip, and the enabled one-bar range.
- `cargo test -p lovelace-daw --lib` — 281 tests passed. The new workflow proves the saved/reopened project retains all four notes and the enabled `[0, 4]` loop; emitted source re-imports to the same notes; the real engine render is non-silent (`peak > 0.01`).
- `pnpm build` — production frontend build passed; the existing Tauri dynamic-import and >500 kB bundle warnings remain.
- Live 1024×768 web shell — both the primary button and `⌘-Shift-T` produce track 1 / clip 1, open Browser + piano roll, focus **Filter instruments…**, show active `Loop 1`, and keep `scrollWidth === clientWidth`.

## Honest remainder

- This is compositional workflow evidence, not one packaged-app robot crossing the native Save dialog and capturing speaker output. The browser cannot execute Tauri audio/file IPC; a packaged smoke harness still needs to prove the click/type/hear/save/reopen experience and measure elapsed p50/p95 latency.
- Drums, microphone/audio, sample, and DSL starts do not yet have equally complete loop-ready intent paths.
- Browser instrument audition uses one representative pitch, not the just-drawn phrase or currently spinning loop.
- A first unsaved project has no crash-recovery autosave; periodic autosave begins only after the user establishes a project path.
