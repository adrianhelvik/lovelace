# Validation strategy

## Philosophy

Confidence comes from proving that a composer can complete a musical job and that the resulting sound, project, and source agree. A test is valuable when its failure would change a release decision or localize a real regression. A routine unit test that repeats a getter or implementation branch is maintenance without evidence.

The practical guide is: test through the largest deterministic seam that stays fast and legible. Use small tests for dense pure algorithms and boundary cases; use workflow and artifact tests for product behavior.

## Evidence pyramid

### 1. Pure musical contracts

Use focused unit/property tests for algorithms where exhaustive inputs are valuable: snapping, note-entry length, scale mapping, time edits, curve interpolation, MIDI event folding, sample-trim math, graph normalization, history identity, and serializer escaping.

Requirements:

- assert laws/invariants, not implementation steps;
- include boundaries and generated cases where the input space is combinatorial;
- failure messages name musical units and actual/expected outcomes.

### 2. Shared-model and round-trip contracts

For each real fixture:

`source/project → import → typed session → edit → emit/save → reopen/reparse → normalized compare`

Grade preserved regions byte-for-byte and editable regions semantically. Track reference topology, names, automation ownership, routing, and source churn in addition to values.

### 3. Workflow scenarios

Drive the actual application-level handlers/components through user-visible actions for a bounded job: create track/clip, browse and commit a preset, record MIDI, edit expression, route a bus, export. Assert:

- visible state and accessible names;
- the resulting session/project;
- history grouping and recovery;
- the next action remains available;
- no unrelated object changed.

Prefer a handful of representative workflows over a test per button. Browser/Tauri boundaries can use deterministic adapters, but the internal action path should remain real.

### 4. Audio artifact tests

Render short diagnostic music with purpose-built signals. Analyze the artifact only as deeply as the risk requires:

- non-silence and duration for basic routing;
- onset/pitch tracking for note timing/transposition;
- L/R correlation and energy for stereo/pan/bus integrity;
- envelope samples for automation and dynamics;
- spectrum bands for filters/oscillators;
- modulation sidebands or pitch trajectory for expression;
- null/difference comparison when equivalence is claimed.

Never use “RMS changed” as universal proof. It cannot distinguish many wrong sounds. Pair probes with a fixture whose expected failure signature is specific.

### 5. Real-device and exploratory checks

Some risks cannot be simulated credibly: audio permissions, driver changes, MIDI/controller timing, microphone feedback, plug-in UI/process behavior, long-session audio stability, and human comprehension. Maintain a short release ritual across supported platforms/devices and record results, hardware, and project fixture.

## Golden workflow suite

These scenarios are release-level evidence and should become executable incrementally:

| ID | Scenario | Artifact/evidence |
|---|---|---|
| W1 | Blank GUI → choose instrument → one-bar melody → loop | **Substantial:** 6-action default-sound path, live UI state, exact project round trip, note-stable source re-import, audible native render; packaged interaction/audio trace and elapsed p50/p95 remain |
| W2 | Blank GUI → drum beat with accent/ratchet/probability | **Substantial foundation:** direct looping kit destination, shared GM row identity, distinct row voices, accent/normal/ghost dynamics, pitch-addressed native preview, and semantic DSL/GUI round trip are proven; user-level beat entry, ratchet/probability, packaged audio, and kit/rack depth remain |
| W3 | DSL pattern → hot evaluate → GUI edit → source round trip | **Partial:** whole-song guarded evaluation + GUI re-emission; source-range selection, semantic diff ledger, and rendered swap artifact remain |
| W4 | MIDI preview → count-in record → quantize → undo | event trace + project + onset analysis |
| W5 | Mic/audio capture → trim/fade → bus/master | **Partial:** direct armed empty destination and emit/parse/silent-render contract; loopback capture, device failures, editing, and routed render remain |
| W6 | Linked pattern → unique variation → arrange sections | reference graph + complete render |
| W7 | Instrument/effect browse A/B → automate → MIDI macro | **Partial:** phrase-context instrument/effect/pattern isolation, real-region audio effect A/B, explicit commit/cancel, shared-chain semantics, stale-generation rejection, callback cancellation/bounding, and native preview/render composition; sample-library and transport-aligned packaged A/B → automation → MIDI macro remain |
| W8 | Bus/send/duck stereo fixture | topology + L/R/gain/envelope analysis |
| W9 | Export mix/stems/MIDI → independent parse/re-import | artifact metadata + normalized equivalence |
| W10 | Crash during edit/save/record → restart recovery | **Strong compositional evidence:** alternating synced Session/Source checkpoints, valid-WAV recording segments, corrupt JSON/audio fallback, orphan pruning, serialized ownership transfer, explicit restore/discard, and a live browser restart are proven; a packaged forced-kill run with real input hardware remains |
| W11 | 100-track/10-minute navigation/edit | **Partial:** selection-aware one/many track property workflow and actual gesture-level Undo; large-fixture frame/input latency, stable selection, and memory ceiling remain |
| W12 | Launcher improvise → capture arrangement | quantized event trace + deterministic replay |

## Interaction performance

The Doherty Threshold suggests visible feedback inside roughly 400 ms; musical work needs a stricter tier for direct gestures:

| Interaction | Target |
|---|---:|
| Pointer/key visual response | next frame under normal load |
| Note preview / parameter audition onset | perceptually immediate; measure p50/p95 end-to-end |
| Search filter result | under 100 ms for normal libraries |
| Local model edit and history commit | under one frame where practical |
| Background compile/live swap feedback | status under 100 ms; valid swap at chosen boundary |
| Export/import | progress under 400 ms, cancellation and no UI freeze |

Record percentile distributions on realistic fixtures. An average hides the dropout or 1-in-20 stall that breaks musical flow.

## UX path validation

For each prioritized use case, maintain a small ledger:

- starting state;
- visible actions and hidden prerequisites;
- pointer distance/target size for repeated actions;
- decisions requiring domain knowledge;
- waits and mode switches;
- error/recovery route;
- total actions to first audible judgment;
- novice GUI, expert GUI, expert DSL, and hybrid variants.

Run moderated observation when possible. Ask participants to think aloud only during retrospective review; narration during a timing-sensitive music task changes the task. Capture where they hesitate, mis-target, or check state. Five representative sessions often reveal repeated structural problems, but frequency/priority claims need broader telemetry.

## Mutation and fault injection

Use mutation testing selectively on parsers, time math, routing, and serialization to learn whether the suite can detect wrong behavior. Inject failures at file writes, device enumeration, recording start/stop, audio render, plug-in load, and live compilation. A green happy-path suite is weak evidence for a DAW, where partial failure is routine.

## What not to test

- Tailwind class strings unless a class is the only owner of a meaningful state.
- Framework signal wiring one setter at a time.
- Private helpers already proven by a larger deterministic workflow.
- Snapshot dumps whose reviewer cannot explain the musical regression.
- Exact waveform samples for floating-point DSP unless bit identity is the contract.
- Every catalog row or menu item individually when catalog/schema validation and one real selection workflow cover the risk.

## Build and disk discipline

Before Rust builds, check available disk and target size. Clean only when space is genuinely constrained; unnecessary `cargo clean` converts disk caution into repeated build latency. Keep short targeted test commands for iteration, then run the appropriate workspace/frontend/workflow gates before a coherent commit.

## Release confidence statement

A change is ready when we can state which composer job was improved, reproduce the complete path, inspect the resulting musical artifact, prove save/source consistency, and explain remaining untested risks. “All unit tests passed” is supporting information, not the conclusion.
