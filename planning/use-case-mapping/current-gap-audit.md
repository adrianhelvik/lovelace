# Current UX gap audit

Audit date: 2026-08-12. Evidence combines repository inspection and the running browser build at a 1280×800 viewport. Scores use the model in [task-priority-model.md](task-priority-model.md) and are sequencing aids, not false precision.

## Progress log

- **2026-08-12 — crash-safe recording vertical slice (`planning/sprint-611-crash-safe-recording.md`):** in-flight microphone samples now leave the callback buffer as bounded, independently valid WAV segments every two seconds. Their cumulative prefix, exact lane, format, and start beat rotate with Session recovery; corrupt newest audio falls back, Stop/recovery transfer ownership before cleanup, and unpublished orphan tails are pruned. Real packaged forced-kill/device-loss evidence remains.
- **2026-08-12 — crash-safe sketch vertical slice (`planning/sprint-610-crash-recovery.md`):** dirty Sessions and unapplied Source text now publish debounced recovery points to two alternating, synced native slots. Startup reads the newest valid slot, falls back from corruption, blocks normal editing until the decision is known, and offers an explicit focused Recover/Discard summary without touching the last explicit save. Recovery opens dirty; Source drafts survive panel closure; save/replace paths reconcile recovery deliberately.
- **2026-08-12 — audio-region effect-audition vertical slice (`planning/sprint-609-audio-region-effect-audition.md`):** effect and saved-chain candidates on pure-audio tracks now autoplay the first real region through an isolated candidate signal path for at most eight beats. Add/Cancel still owns the only project mutation; Escape silences at the next callback; immediate generation announcement prevents a stale compile from starting after a newer selection. Audio targets now disclose Effects instead of offering dead instrument/pattern actions. Sample-library audition, region choice, effect-tail policy, and transport phase alignment remain.
- **2026-08-12 — shared drum-kit vertical slice (`planning/sprint-608-shared-drum-kit.md`):** Drum intent now uses one pitch-addressed `drum_kit()` whose GM row identities agree across the step editor, DSL lowering, native scheduler, isolated preview, canonical source, and re-import. The eleven visible rows have distinct synthesized recipes, and `X`/`x`/`o` carry accent/normal/ghost dynamics. Diagnostic renders distinguish kick/snare/hat, while native and round-trip tests cover preview and persistence. Kit/sample replacement, choke groups, per-row routing, probability/ratchet editing, and whole-beat operations remain rack-level work.
- **2026-08-12 — Add-by-intent vertical slice (`planning/sprint-607-add-by-intent.md`):** Blank now exposes Instrument, Sample, Drums, Audio, and Lovelace as direct musical intents; populated projects keep the two recurrent actions visible and disclose the others in one compact, keyboard-safe menu. Clip-producing intents land at the snapped playhead, WAV drops respect arrangement time, Drums opens a labelled looping kick grid, Audio creates a selected armed silent destination, and Lovelace opens Source on a valid starter. A true multi-voice drum rack and release-grade audio-device capture evidence remain.
- **2026-08-12 — selected-track property vertical slice (`planning/sprint-606-selection-properties.md`):** the selection bar now progressively discloses level, pan, and transpose for one or many tracks. Mixed values are explicit, multi-edits are labeled absolute, automation ownership is visible, Reset is narrowly scoped, and one Undo restores distinct pre-gesture values. Live 1024×768 state/geometry proves the row and actual two-track mutation path. Clip/note/device properties, curve jumps, relative edits, and menu hierarchy remain.
- **2026-08-12 — phrase-context Browser vertical slice (`planning/sprint-605-phrase-browser-audition.md`):** instrument and effect candidates now play a bounded polyphonic phrase from real target-track material after the exact native graph is ready; saved patterns preview their own rhythm through the target sound and commit only through Use/Enter-again/double-click. Timing preserves chords, velocity, pan, rests, and same-pitch retriggers; Escape/context changes cancel scheduled events. Audio-region audition, transport-phase alignment, and a packaged audible trace remain.
- **2026-08-12 — safe effect-audition vertical slice (`planning/sprint-604-safe-effect-audition.md`):** effects and saved chains now select into a non-mutating Add/Cancel boundary, audition on MIDI tracks through the real native preview graph, preserve shared-chain semantics, commit once, and cancel on Escape/context changes. Audio-only/group destinations explicitly retain the guard without claiming an audible preview. Phrase/loop context and native audio-region preview remain.
- **2026-08-12 — loop-ready first-sketch vertical slice (`planning/sprint-603-loop-ready-first-sketch.md`):** the primary blank-state action and `⌘/Ctrl-Shift-T` now converge on one selected instrument/clip/editor/browser journey with the starter bar already looping. The default-sound route reaches its first preview in two actions and a four-note repeating loop in six. A native workflow proves the notes and loop through save/reopen, source re-import, and audible render; one packaged interaction/audio trace and elapsed timing remain.
- **2026-08-12 — guarded source-workspace vertical slice (`planning/sprint-602-source-workspace.md`):** Source is now a docked, persisted composing surface. It emits the GUI program, protects local drafts from GUI overwrite, runs whole-song drafts through parser → importer → canonical emitter → native graph construction off-thread, keeps the last valid project/playback on error, and commits/playbacks success as one undoable edit. Whole-song GUI↔DSL crossing is real; source ownership ranges, inline diagnostics, scoped evaluation, and boundary-quantized swaps remain.
- **2026-08-12 — safe sound-audition vertical slice (`planning/sprint-601-safe-sound-audition.md`):** Browser instrument clicks now audition an isolated candidate through the real native preview graph; search → ArrowDown previews, Enter/double-click/Use sound commits once, and Escape/Cancel/context changes stop without mutating the project. Candidate construction prefers real track material and does not touch undo state. The Browser's effect and pattern views were split into workflow components while preserving their destination-aware actions. Effect-chain audition and a packaged-app audible smoke harness remain.
- **2026-08-12 — selection-action vertical slice (`planning/sprint-600-selection-bar.md`):** populated projects now have a stable context bar that keeps Add Instrument/Sample visible and presents the shortest next actions for zero, one, or many selected tracks/clips. It uses the unified selection model, suppresses ambiguous parent-sound actions, and leaves the blank start state uncluttered. Sprint 606 adds core track properties; clip/note/device properties, curve jumps, responsive collapse, and menu telemetry remain.
- **2026-08-12 — selection-context vertical slice (`planning/sprint-599-selection-context.md`):** clip selection now derives its parent track context and Browser destination; cross-track clip selections disable ambiguous Browser mutation; choosing a Browser destination selects that track and clears clip selection; track duplicate/group/remove paths clean stale context. Live two-track checks cover same-track targeting, cross-track ambiguity, and explicit retargeting. This completes the dangerous implicit-target part of A3; transactional audition/cancel remains.
- **2026-08-12 — track-action vertical slice (`planning/sprint-598-track-actions.md`):** track headers now keep larger recurrent M/S, collapse, browse, FX, and mix targets while one persistent `⋯` route replaces four 16 px hover-only administrative/destructive buttons. Long context menus are viewport-clamped, scrollable, and keyboard navigable; track transpose moved to a labeled, selection-aware menu strip; and the previously broken Alt-click exclusive-solo route now works through Arrangement. This reduces the immediate Fitts/error cost in work package B, but the 60-action track menu confirms the need for a real selection-aware inspector.
- **2026-08-12 — calm-transport vertical slice (`planning/sprint-597-calm-transport.md`):** the persistent transport now reserves direct space for play/capture, loop/metronome state, navigation, position/tempo, output meter, master summary, and play state. Loop construction, groove/timing adjustment, follow, automation write, and continuous master controls remain available in two named panels with exceptional states reflected in their triggers. Live geometry confirms zero horizontal overflow at both 1280 and 1024 px; interaction tests cover every moved control. Work package C is partly complete; the project header and live-recording expansion remain.
- **2026-08-12 — first-sound vertical slice (`planning/sprint-596-first-sound.md`):** `New` now creates a quiet blank session; Copper Sunrise is an explicit demo; the blank state puts Add instrument/sample/open in the initial viewport; Add instrument creates and selects one track plus one starter clip, opens the piano roll and browser, and focuses search; browser mutation now requires an explicit valid target. This completes the first coherent slice of A1/A2/A3. Remaining work includes transactional preset audition/cancel, richer intent types, direct creation on arrangement time, and the complete W1 audible/save/reopen benchmark.

## What is already useful

Lovelace is not an empty DAW shell. The current application exposes arrangement clips, detailed track manipulation, note/drum editing, live preview/edit scheduling, MIDI and microphone capture, audio clips, effects, automation, macros, sections, buses, sends, ducking, mixing, imports/exports, and source emission. Recent workflow/render tests give many of those features substantially better evidence than a typical prototype.

The largest issue is coherence. Capability has accumulated faster than the top-level task model, so controls are often present without being placed on the shortest path from current context to next musical judgment.

## Measured surface observations

- `New` opens a focused start workspace. Instrument remains the dominant action, with Sample beside it and Drums, Audio, and Lovelace as smaller direct intents below. Each route establishes its destination and next working surface without a setup modal. Populated projects keep Add Instrument/Sample in the selection bar even when the arrangement’s terminal add row is far below the viewport, while More discloses the other three routes.
- The global header exposes New, Open, Save, Export, Browser, Mixer, Sections, Buses, and Help simultaneously, plus conditional Recent/Synths/Preserved actions.
- The transport now keeps its core performance state visible and groups secondary loop/timing/playback and master adjustments in two named panels. It fits at 1024 and 1280 px without horizontal overflow; live-recording expansion is not yet measured.
- Expanded 200 px track headers retain recurrent performance/mix targets and one persistent action-menu route. Selected tracks now gain a 44 px disclosed level/pan/transpose row with explicit mixed-value semantics even when headers are collapsed. The menu remains reachable and scrollable but still exposes roughly 60 peer actions; clip/note/device properties and hierarchy—not mere availability—are the remaining issue.
- The persistent browser follows explicit track selection and the parent of same-track clip selection. Cross-track clip selections clear the destination and disable mutation. Instrument, effect/chain, and saved-pattern choices preview bounded musical phrases where note content applies; effect/chain choices on pure-audio tracks preview the first real region through the candidate rack. All commit once. Sample-library audition, explicit region choice, tail policy, and transport phase alignment remain.
- The main composition flow now has a docked source editor and guarded whole-song Apply & play. It still lacks entity ownership ranges, Show in source/GUI, inline diagnostics, selection/declaration evaluation, and an explicit musical-boundary swap choice.
- No launcher/scene/take-lane component or model is evident. Sections are mix/structure metadata rather than independently launchable clip scenes.
- `daw/src/App.tsx` owns thousands of lines of state and workflow handlers. This increases the cost of keeping selection, panel context, persistence, and history coherent across new UX work.

## Ranked opportunities

Formula inputs are `frequency × friction × flow sensitivity × reach × confidence ÷ effort`.
This table is rebased after sprint 611; completed slices remain in the progress log and no longer occupy a current-opportunity row.

| Rank | Opportunity | F | Friction | Flow | Reach | Conf. | Effort | Score | Why now |
|---:|---|---:|---:|---:|---:|---:|---:|---:|---|
| 1 | Clip/note/device properties and track-action hierarchy | 5 | 3 | 3 | 3 | 0.9 | 4 | 30.4 | Track level/pan/transpose now have a coherent selection surface; other property contexts and the long menu remain scattered |
| 2 | Drum rack depth and whole-beat operations | 5 | 3 | 4 | 2 | 0.9 | 4 | 27 | Shared row identity and voices are real; sample/kit replacement, choke/routing, probability/ratchet editing, and beat transforms remain |
| 3 | Launcher/scenes with capture to arrangement | 4 | 5 | 4 | 2 | 0.8 | 5 | 25.6 | High strategic value for loop composition, but needs model/design work |
| 4 | Transport-aligned and sample-library Browser audition | 4 | 2 | 4 | 3 | 0.9 | 4 | 21.6 | Real MIDI phrases and audio-region effect A/B exist; running-loop phase, tails, sample choice, and explicit region scope remain |
| 5 | Source ownership, scoped evaluation, and Show in source/GUI | 4 | 4 | 4 | 2 | 0.8 | 5 | 20.5 | Whole-song guarded editing exists; fluent hybrid crossing still needs identity/range infrastructure |
| 6 | Adaptive global chrome for live/recording/diagnostic states | 5 | 2 | 2 | 3 | 0.8 | 3 | 16 | The stable desktop base fits; exceptional-state expansion and narrower behavior are not yet proven |
| 7 | Take lanes and comping | 3 | 4 | 3 | 2 | 0.7 | 5 | 10.1 | Capture durability is now bounded and evidenced; alternate takes still have no dedicated lane/comp model |
| 8 | Unified signal-path/routing inspection | 3 | 3 | 2 | 2 | 0.8 | 4 | 7.2 | Helps diagnosis and advanced mix work; common routing actions should improve first |
| 9 | Curated templates in the now-correct Blank/Demo/Recent start model | 2 | 3 | 2 | 2 | 0.8 | 3 | 6.4 | Blank ownership and recents work; reusable composition starts remain track-local rather than project-level |

Scores do not capture dependencies. Work packages below combine related opportunities so one improvement does not create another competing target model.

## Work package A — Own the first sound

### A1. Separate blank, demo, and template semantics

- `New` creates a blank session with one clear empty state.
- “Copper Sunrise” becomes **Open demo** or a named template.
- Recent projects and templates are available from the blank state and File/New menu without dominating it.
- Unsaved-change behavior is explicit before replacement.

### A2. Add from intent, in place

- Blank exposes Instrument, Sample, Drums, Audio/Mic, and DSL directly. Populated projects retain direct Instrument/Sample and disclose the other three from a compact More menu.
- Instrument, Sample, Drum, and DSL starter clips use the snapped playhead; WAV file-drop uses the snapped pointer time. Audio creates an armed empty destination for capture at transport time.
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

**Sprint 603 evidence:** the default-sound GUI route is six intentional actions through a repeating four-note loop; the instrument-choice variant adds three keyboard actions. UI context, project save/reopen, source re-import, and native audible output are covered compositionally. A packaged trace crossing the native dialog/audio device plus elapsed p50/p95 timing remains.

**Sprint 607 evidence:** every high-level start intent has a named, direct route from Blank and remains reachable after content exists. Interaction tests cover direct callbacks and the populated menu's pointer/keyboard behavior; constructor tests cover destination identity and arbitrary start time; native emission proves the empty audio destination stays valid and silent. Live 1280×800 runs exercised blank Audio, Drum, and DSL state transitions with no page overflow. The playhead path depends on the native transport and is covered structurally rather than by the browser-only transport shim.

**Sprint 608 evidence:** Drum creation now enters one pitch-addressed kit rather than a cosmetic row view over a kick. Workflow renders prove row timbre and dynamics, the native preview graph retains a template per visible pitch, and a compact DSL drum declaration imports into the same persisted step view and survives canonical source re-import. Rack customization and advanced step operators stay explicitly separate from this completed foundation.

**Sprint 609 evidence:** the safe comparison contract now has truthful note and audio content modes. Pure-audio effect candidates use one real region and the exact isolated routing path, stop without history, replay after cancellation, and reject stale graph publication. Instruments and patterns disclose their compatible MIDI destination rather than presenting dead actions. Sample-library audition and transport alignment remain separate work.

## Work package B — Put context where the hands are

- Introduce a selection-aware inspector/action strip for track, clip, note, device, time range, and empty state.
- Keep only highest-frequency state on compact track headers; move reorder/delete/metadata and advanced timing to the inspector or menu while retaining keyboard/accessible paths.
- Increase hit areas without necessarily increasing visual density.
- Make status text during gestures teach snap/copy/precision modifiers.
- Unify selected track across mixer and arrangement.

**Sprint 606 evidence:** one/many selected tracks now share a progressively disclosed level/pan/transpose surface with automation cues, explicit mixed/absolute semantics, live canonical updates, and gesture-level Undo. Remaining inspector work should start from clip/note/device jobs and curve ownership rather than widening the track row indiscriminately.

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
