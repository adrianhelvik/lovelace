# DSL and GUI parity

## Product contract

The DSL and GUI are two editors for one musical model. Parity does not mean every language form needs a bespoke control immediately. It means:

1. both surfaces identify the same musical entities;
2. supported edits preserve semantics and reference structure;
3. unsupported structures remain visible and lossless;
4. crossing representations is cheap and explicit;
5. playback uses the same truth the editors show.

`planning/lossless-shared-model.md` established the storage foundation. This map extends the contract from “does not corrupt” to “can be fluently understood and changed.”

[`source-evaluation-flow.strok`](source-evaluation-flow.strok) diagrams the current last-valid evaluation boundary and the remaining ownership bridge.

## Entity parity matrix

| Entity | DSL operation | GUI operation | Crossing behavior | Evidence required |
|---|---|---|---|---|
| Song/session | declarations and context | project/transport settings | stable names and metadata | project ↔ source ↔ project semantic equality |
| Pattern | name, compose, transform, generate | piano/drum editor, save/link/unique | reference identity retained | shared-reference topology plus render |
| Note/event | notation, duration, attributes, expression | draw/record/edit/lane | precise source/GUI selection | normalized events and audible expression |
| Clip | placement, loop, transforms | arrangement/launcher manipulation | source range maps to clip | timing/loop/transform round trip |
| Track | synth/reference, mix, swing/delay | header/mixer/inspector | selected track maps to declaration | route and render equivalence |
| Device/effect | call or graph | chain/controls/browser | parameter names and order remain readable | graph/chain normalize and audio probe |
| Automation | line/curve expression | lane/write gestures | curve points/shapes map without resampling loss | evaluator samples and serialized curve |
| Section/tempo | section/context forms | markers/sections/tempo lane | boundaries share one identity | boundary union and deterministic render |
| Bus/send/duck | routing declarations | mixer/routing context | no parallel routing truth | topology normalize and multi-channel render |
| Preserved region | arbitrary valid source | named read-only representation | byte span is explicit | byte-identical golden round trip |

## UC-D1 — Show selected GUI object in source

Select object → **Show in source** → editor opens the owning declaration/range with the object still selected. Generated or inlined objects should explain their owner (for example, a note produced by a pattern transform) and offer the nearest editable source rather than pretending a nonexistent literal exists.

**Current state (sprint 602):** the docked source workspace opens from the global surface and starts from the entire emitted GUI program. Entity/source ownership ranges and selection synchronization are not yet available.

## UC-D2 — Show source declaration in GUI

Place cursor/select syntax → **Show in GUI** → arrange/piano/device/routing surface opens on the represented object. If the GUI cannot edit it, show the preserved source card, ownership, playback relevance, and safe next actions.

## UC-D3 — Evaluate while music is playing

Evaluate expression/declaration/selection → compile off the audio path → if valid, swap at a musically appropriate boundary while preserving transport; if invalid, keep the last valid graph playing and attach diagnostics to source. The user chooses immediate versus next beat/bar when that difference matters.

**Evidence:** live-edit scheduler scenarios use a virtual clock and real compiler/session diff; an audio render across the swap checks discontinuities and new content.

**Current state (sprint 602):** whole-song `⌘/Ctrl-Enter` evaluation runs parse → editable import → canonical emit → native audio-graph construction on a blocking worker. Failure retains the draft and never mutates the last valid Session/playback. Success is one undoable Session replacement followed by normal transport playback. Scoped evaluation, mapped diagnostics, and explicit immediate/beat/bar swap policy remain.

## UC-D4 — Resolve an unsupported or ambiguous edit

Examples: free-form source computes notes the piano roll cannot invert; GUI changes a field owned by a preserved block; both representations changed from the last common state.

**Target behavior:**

- Explain the exact object and consequence.
- Offer safe choices: keep source/read-only, materialize/bake a copy, replace with GUI-editable form, or discard one side.
- Preview the structural loss before committing.
- Make the conversion one undoable history event and retain recovery source when practical.

Never silently bake randomness, rename public identifiers, substitute a synth, or delete unknown syntax.

## UC-D5 — Keep source readable after GUI edits

GUI emission should use stable, intention-revealing names and deterministic formatting; declare reusable patterns/chains once; avoid hidden sentinel attributes; and minimize unrelated textual churn. Source readability is part of editability and version-control usefulness.

**Evidence:** golden formatting fixtures plus semantic diff. The test should fail when one GUI edit rewrites unrelated declarations even if the program still renders.

## Diagnostics and ownership

Each visible value should have one owner. Derived views may cache but cannot become competing truths. Diagnostics need:

- source range and owning entity;
- musical time/track when available;
- phase (parse/type/compile/runtime/audio/project);
- actionable recovery that preserves the last valid audible state;
- a stable identifier so GUI and source show one problem, not duplicates.

## Parity maturity levels

| Level | Meaning |
|---|---|
| P0 — preserve | source survives byte-for-byte; GUI may be read-only |
| P1 — inspect | GUI identifies the object and meaningful properties |
| P2 — edit subset | supported fields edit losslessly; unsupported fields stay preserved |
| P3 — fluent | common operations are direct, auditionable, and bidirectional |
| P4 — native | representation-specific strengths compose without ceremony |

Planning should state the level per entity. “Supported” without a level hides the difference between safety and usefulness.

## Architectural implication

The shared typed model and source ownership map are the center of the product. UI components and DSL AST/HIR are projections around it; the audio graph is a compiled consumer. Whenever an implementation adds a shadow encoding—reserved attribute names, duplicated section state, stringly typed device facts—it incurs parity debt and should be challenged.
