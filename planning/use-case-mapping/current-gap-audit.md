# Current UX gap audit

Audit date: 2026-08-12. Evidence combines repository inspection and the running browser build at a 1280×800 viewport. Scores use the model in [task-priority-model.md](task-priority-model.md) and are sequencing aids, not false precision.

## Progress log

- **2026-08-12 — guarded source-workspace vertical slice (`planning/sprint-602-source-workspace.md`):** Source is now a docked, persisted composing surface. It emits the GUI program, protects local drafts from GUI overwrite, runs whole-song drafts through parser → importer → canonical emitter → native graph construction off-thread, keeps the last valid project/playback on error, and commits/playbacks success as one undoable edit. Whole-song GUI↔DSL crossing is real; source ownership ranges, inline diagnostics, scoped evaluation, and boundary-quantized swaps remain.
- **2026-08-12 — safe sound-audition vertical slice (`planning/sprint-601-safe-sound-audition.md`):** Browser instrument clicks now audition an isolated candidate through the real native preview graph; search → ArrowDown previews, Enter/double-click/Use sound commits once, and Escape/Cancel/context changes stop without mutating the project. Candidate construction prefers real track material and does not touch undo state. The Browser's effect and pattern views were split into workflow components while preserving their destination-aware actions. Effect-chain audition and a packaged-app audible smoke harness remain.
- **2026-08-12 — selection-action vertical slice (`planning/sprint-600-selection-bar.md`):** populated projects now have a stable context bar that keeps Add Instrument/Sample visible and presents the shortest next actions for zero, one, or many selected tracks/clips. It uses the unified selection model, suppresses ambiguous parent-sound actions, and leaves the blank start state uncluttered. This is the first B-context inspector slice; numeric property editing, automation, responsive collapse, and menu telemetry remain.
- **2026-08-12 — selection-context vertical slice (`planning/sprint-599-selection-context.md`):** clip selection now derives its parent track context and Browser destination; cross-track clip selections disable ambiguous Browser mutation; choosing a Browser destination selects that track and clears clip selection; track duplicate/group/remove paths clean stale context. Live two-track checks cover same-track targeting, cross-track ambiguity, and explicit retargeting. This completes the dangerous implicit-target part of A3; transactional audition/cancel remains.
- **2026-08-12 — track-action vertical slice (`planning/sprint-598-track-actions.md`):** track headers now keep larger recurrent M/S, collapse, browse, FX, and mix targets while one persistent `⋯` route replaces four 16 px hover-only administrative/destructive buttons. Long context menus are viewport-clamped, scrollable, and keyboard navigable; track transpose moved to a labeled, selection-aware menu strip; and the previously broken Alt-click exclusive-solo route now works through Arrangement. This reduces the immediate Fitts/error cost in work package B, but the 60-action track menu confirms the need for a real selection-aware inspector.
- **2026-08-12 — calm-transport vertical slice (`planning/sprint-597-calm-transport.md`):** the persistent transport now reserves direct space for play/capture, loop/metronome state, navigation, position/tempo, output meter, master summary, and play state. Loop construction, groove/timing adjustment, follow, automation write, and continuous master controls remain available in two named panels with exceptional states reflected in their triggers. Live geometry confirms zero horizontal overflow at both 1280 and 1024 px; interaction tests cover every moved control. Work package C is partly complete; the project header and live-recording expansion remain.
- **2026-08-12 — first-sound vertical slice (`planning/sprint-596-first-sound.md`):** `New` now creates a quiet blank session; Copper Sunrise is an explicit demo; the blank state puts Add instrument/sample/open in the initial viewport; Add instrument creates and selects one track plus one starter clip, opens the piano roll and browser, and focuses search; browser mutation now requires an explicit valid target. This completes the first coherent slice of A1/A2/A3. Remaining work includes transactional preset audition/cancel, richer intent types, direct creation on arrangement time, and the complete W1 audible/save/reopen benchmark.

## What is already useful

Lovelace is not an empty DAW shell. The current application exposes arrangement clips, detailed track manipulation, note/drum editing, live preview/edit scheduling, MIDI and microphone capture, audio clips, effects, automation, macros, sections, buses, sends, ducking, mixing, imports/exports, and source emission. Recent workflow/render tests give many of those features substantially better evidence than a typical prototype.

The largest issue is coherence. Capability has accumulated faster than the top-level task model, so controls are often present without being placed on the shortest path from current context to next musical judgment.

## Measured surface observations

- `New` opens a focused start workspace, and populated projects now keep Add Instrument/Sample in the selection bar even when the arrangement’s terminal add row is far below the viewport.
- The global header exposes New, Open, Save, Export, Browser, Mixer, Sections, Buses, and Help simultaneously, plus conditional Recent/Synths/Preserved actions.
- The transport now keeps its core performance state visible and groups secondary loop/timing/playback and master adjustments in two named panels. It fits at 1024 and 1280 px without horizontal overflow; live-recording expansion is not yet measured.
- Expanded 200 px track headers now retain larger recurrent performance/mix targets and one persistent action-menu route. The menu is reachable and scrollable but exposes roughly 60 peer actions, so selected-context hierarchy—not mere availability—is the remaining issue.
- The persistent browser follows explicit track selection and the parent of same-track clip selection. Cross-track clip selections clear the destination and disable mutation. Instrument choices now preview in isolation and commit once; effects still append immediately and need their own safe comparison model.
- The main composition flow now has a docked source editor and guarded whole-song Apply & play. It still lacks entity ownership ranges, Show in source/GUI, inline diagnostics, selection/declaration evaluation, and an explicit musical-boundary swap choice.
- No launcher/scene/take-lane component or model is evident. Sections are mix/structure metadata rather than independently launchable clip scenes.
- `daw/src/App.tsx` owns thousands of lines of state and workflow handlers. This increases the cost of keeping selection, panel context, persistence, and history coherent across new UX work.

## Ranked opportunities

Formula inputs are `frequency × friction × flow sensitivity × reach × confidence ÷ effort`.

| Rank | Opportunity | F | Friction | Flow | Reach | Conf. | Effort | Score | Why now |
|---:|---|---:|---:|---:|---:|---:|---:|---:|---|
| 1 | Persistent contextual **Add sound/track** from blank or arrangement | 3 | 5 | 4 | 3 | 1.0 | 2 | 90 | First creation is presently below fold and underspecified |
| 2 | Finish browser preview across instruments, effects, samples, and phrases | 4 | 4 | 4 | 3 | 0.9 | 4 | 43.2 | Instrument destination/audition is safe; effects and richer musical context remain |
| 3 | Larger targets and contextual disclosure in track headers | 5 | 4 | 3 | 3 | 0.9 | 3 | 54 | Tiny repeated controls tax nearly every GUI session |
| 4 | Blank New + explicit Demo/Templates/Recent start | 2 | 5 | 4 | 3 | 1.0 | 2 | 60 | Familiar expectation and idea ownership are currently broken |
| 5 | Contextual inspector/action strip tied to selection | 5 | 4 | 3 | 3 | 0.8 | 4 | 36 | Reduces repeated headers/menus and provides one home for object state |
| 6 | Simplify global header/transport with stable core + contextual overflow | 5 | 3 | 3 | 3 | 1.0 | 4 | 33.8 | Global controls overflow at normal desktop width and compete for attention |
| 7 | Complete source ownership, scoped evaluation, and show-in-source/GUI | 4 | 4 | 4 | 2 | 0.8 | 5 | 20.5 | Whole-song guarded editing now exists; fluent hybrid crossing still needs identity/range infrastructure |
| 8 | Launcher/scenes with capture to arrangement | 4 | 5 | 4 | 2 | 0.8 | 5 | 25.6 | High strategic value for loop composition, but needs model/design work |
| 9 | Take lanes and comping | 3 | 4 | 3 | 2 | 0.7 | 5 | 10.1 | Important recording depth after capture reliability and basic path are solid |
| 10 | Unified signal-path/routing inspection | 3 | 3 | 2 | 2 | 0.8 | 4 | 7.2 | Helps diagnosis and advanced mix work; common routing actions should improve first |

Scores do not capture dependencies. Work packages below combine related opportunities so one improvement does not create another competing target model.

## Work package A — Own the first sound

### A1. Separate blank, demo, and template semantics

- `New` creates a blank session with one clear empty state.
- “Copper Sunrise” becomes **Open demo** or a named template.
- Recent projects and templates are available from the blank state and File/New menu without dominating it.
- Unsaved-change behavior is explicit before replacement.

### A2. Add from intent, in place

- Persistent `+ Add` near track list/empty canvas and a keyboard command.
- Small intent chooser: Instrument, Drums, Audio/Mic, Sample, DSL. Recent/default action can be one click.
- Double-click arrangement empty space can create track + starter clip at that time.
- Drop instrument/sample between tracks creates a compatible destination.

### A3. One selection, one destination

- Track selection is a first-class App state shared by arrangement, browser, mixer, inspector, and device panels.
- Opening a browser from a track carries that target; global Add browser creates its own target on commit.
- Instrument preview is isolated from project state; Cancel/Escape/context changes stop it and commit creates one undo step.
- Extend the same safe comparison contract to effects and sample/phrase browsing without forcing one mechanism onto unlike content.
- Remove the browser’s silent first-track fallback.

### A4. Prove the path

Executable workflow: blank → Add instrument → type/filter → audition → commit → starter clip → draw four notes → loop/play → save/reopen. Assert visible state, one destination, history, session, emitted source, and audible render. Track step count and time separately for novice GUI, expert GUI, and DSL.

## Work package B — Put context where the hands are

- Introduce a selection-aware inspector/action strip for track, clip, note, device, time range, and empty state.
- Keep only highest-frequency state on compact track headers; move reorder/delete/metadata and advanced timing to the inspector or menu while retaining keyboard/accessible paths.
- Increase hit areas without necessarily increasing visual density.
- Make status text during gestures teach snap/copy/precision modifiers.
- Unify selected track across mixer and arrangement.

Refactor seam: extract App-owned selection and panel target coordination into a named workspace controller/store before adding more parallel signals. This is not abstraction for its own sake: the same selected-context fact currently fans into many panel-local targets.

## Work package C — Calm the global chrome

- Preserve always-visible: play/stop, record, position, tempo, loop state, project identity/dirty state, Add, and view switch.
- Group project operations under a familiar File/project menu or compact split controls.
- Let metronome volume, count-in, swing, signature, follow, automation write, markers, master controls, and routing appear contextually or in stable secondary groups without hiding their state when active.
- Eliminate horizontal transport scrolling at the supported minimum desktop width; collapse intentionally instead.
- Ensure every removed label remains keyboard discoverable and accessible; do not replace words with unexplained icon confetti.

## Work package D — Make the dual surface real

- Embed an editor with diagnostics, evaluate-scope commands, and last-valid playback.
- Add source ownership ranges to shared entities.
- Add Show in source/GUI and selection synchronization.
- Present preserved source as a precise read-only capability state rather than an obscure info panel.
- Benchmark edit-to-audition latency and source churn.

## Work package E — Nonlinear ideation and performance

Write the launcher model/design before UI code:

- clips/slots/scenes and relationship to `Pattern`/Arrangement `Clip`;
- trigger quantization, stop, follow, overdub, and seed semantics;
- DSL syntax that remains compositional rather than a serialized GUI dump;
- capture-to-arrangement representation;
- controller mapping and deterministic tests.

Then build the smallest vertical slice: slots for existing clips, scene launch, per-track stop/switch-to-arranger, and capture. Add recording/comping depth after the core identity is proven.

## Refactoring cadence

After each coherent work package:

1. inspect changed files by size, churn, and ownership;
2. remove temporary adapters and duplicated facts;
3. split components by stable workflow responsibility, not by arbitrary line count;
4. inline abstractions that obscure a one-use rule;
5. extract repeated musical policies only after their common contract is evident;
6. rerun workflow and artifact evidence after structure changes;
7. update this audit and commit the coherent checkpoint.

Immediate candidate: App’s project I/O, recording, clip editing, track editing, routing, and workspace/panel coordination are distinct responsibilities currently co-located. Extract only alongside a workflow that proves the boundary.

## Re-audit questions

At the end of every package, use the running app and ask:

- Can a blank user make a sound faster than before, and did any route become less safe?
- Is the current target obvious without remembering the last panel interaction?
- Are the top five next actions closer than rare actions?
- Can a novice finish the job without a shortcut or right-click?
- Can an expert keep hands on keyboard/controller and avoid modal churn?
- Does the same edit survive GUI ↔ project ↔ `.lace` ↔ render?
- Did target size, overflow, focus order, status, empty, error, and cancellation states improve?
- Which visible control can now be removed because context carries its meaning?

The audit is complete only when the next material gap cannot be found through the use-case set, real interaction, code/model inspection, or confidence suite—not when the backlog happens to be empty.
