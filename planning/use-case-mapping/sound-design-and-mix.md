# Sound design and mix

## Goal

Sound design and mixing are the same fast feedback loop at different scales: select a signal, change a parameter/topology, hear it in context, and compare. The interface must make the signal path legible without forcing the entire routing graph onto every track header.

## UC-S1 — Choose and replace an instrument

**Target path:** selecting an empty or existing instrument slot opens a browser already scoped to instruments/presets; keyboard typing filters immediately; arrows audition in place; Enter commits; Escape restores the prior instrument. The selected track is the destination—there is no second target chooser.

Users may browse by name, category, sonic character, recent, favorite, user preset, plug-in, or raw DSL expression. The result row should reveal just enough consequence: name, kind, short description, and whether replacement affects a shared preset/reference.

**Acceptance evidence:** browse ten candidates while a clip loops, cancel back to the original, then commit one; save/reopen and render the chosen instrument. No candidate changes an unselected track.

## UC-S2 — Tweak a synth graph or expression

**GUI route:** selected device shows essential/macros first; expanding reveals oscillator/filter/envelope/modulation; a graph synth shows nodes and connections with direct add/connect/delete and parameter inspection.

**DSL route:** jump to the synth declaration, edit/evaluate it, retain the last valid audible graph on diagnostics, and reflect supported changes in GUI controls.

**Hybrid route:** a GUI-built graph emits readable named structure; source-authored values unsupported by the graph editor remain preserved and visible rather than substituted.

**Acceptance evidence:** build the same simple subtractive synth by GUI and DSL, normalize/compare the resulting graph, and render equivalent envelopes/spectra within documented tolerance.

## UC-S3 — Add, reorder, bypass, and remove effects

**Target path:** an inline `+` at a device-chain insertion point opens an effects-only browser; audition is live and cancel-safe; drag reorders; bypass is visible both at device and chain level; removal is undoable. Saved chains and favorites appear before the full catalog when context supports them.

**Current state (sprints 604–605 and 609):** Browser effects and saved chains select into an explicit Add/Cancel boundary. MIDI/instrument destinations audition a bounded real track phrase; pure-audio destinations autoplay their first real region through the candidate rack for at most eight beats. Both use an isolated native track-preview graph, discard on Escape/context change without history, reject stale generations, and append once on commit. Audio targets hide incompatible instrument/pattern actions; groups remain guarded. Inline insertion points, explicit region scope, transport-phase-aligned looping, stable effect tails, and linked-chain reach disclosure remain.

**Acceptance evidence:** create a three-effect chain, reorder and bypass it during a loop, automate one parameter, save as a chain, apply elsewhere, and verify order/automation/render after reopen and `.lace` round-trip.

## UC-S4 — Modulate or automate any meaningful parameter

The shortest mapping starts from the parameter, not a detached routing table:

1. Touch/right-click a control.
2. Choose automation, modulator, macro, or MIDI learn.
3. The relevant lane/mapping state appears in context.
4. Draw, record, or set modulation depth while hearing the result.
5. Toggle/bypass/remove the mapping and return to the static value safely.

Modulation should use one consistent visual/interaction grammar across native devices and plug-ins. Bitwig’s [unified modulation system](https://www.bitwig.com/userguide/latest/the_unified_modulation_system/) is a capability benchmark: modulation remains local and visible even though the underlying routing is program-wide.

**Acceptance evidence:** map LFO, envelope, macro, MIDI CC, track automation, and per-note expression to representative parameters; verify visible ownership, audible range, serialization, and cleanup after device removal.

## UC-S5 — Edit per-note expression

Select notes → choose Bend, Vibrato, or Tremolo in the expression inspector/lane → draw or set a gesture → loop audition. Multiple notes should support relative/batch edits; neutral state is obvious; note operations preserve expressions. Source should show the corresponding grouped note transform without reserved hidden attributes.

This is narrower than Bitwig’s gain/pan/timbre expression breadth documented in [Working with Note Events](https://www.bitwig.com/userguide/latest/working_with_note_events/), but the architectural contract now supports typed note-local gestures and can expand deliberately.

**Acceptance evidence:** the completed per-note expression workflow tests GUI model, emit/import, compiler runtime, and audible render for bend/vibrato/tremolo, including tempo-aware rates.

## UC-S6 — Balance tracks in arrangement or mixer

**Target behavior:** volume, pan, mute, solo, meter, arm, and sends are large and visually stable in the mixer; compact track-header versions support sketching but defer deeper controls. Selecting a track synchronizes arrangement, mixer, browser, inspector, and device chain. Multi-selection supports relative or absolute changes with clear semantics.

**Current selection path (sprint 606):** Properties on the selection bar exposes level, pan, and transpose for expanded or collapsed tracks. Multi-selection names absolute editing, shows Mixed until touched, updates all selected tracks, and restores their distinct values with one Undo. Relative editing, sends, curve navigation, and deeper channel properties remain mixer/inspector work.

**Acceptance evidence:** mix a multi-track fixture using mouse and keyboard, compare before/after at matched loudness, save/reopen, and validate per-track/stereo/master renders.

## UC-S7 — Create buses, sends, and ducking

**Target path:** selected source tracks → route/group/send action → choose/create destination already carrying source context → adjust amount while meters and signal path explain the result. Duck starts from source/target selection, exposes key threshold/timing, and can be auditioned/bypassed without opening a separate conceptual world.

Advanced topology belongs in a routing overview when needed, but common send/group operations remain on track/mixer context.

**Acceptance evidence:** route stereo material through a bus, send to a parallel reverb, duck it from a kick, and prove channel integrity, gain, effect order, and deterministic source emission.

## UC-S8 — Compare and commit sound choices

Auditory memory is short. Preset/effect/parameter comparison must preserve playhead, loop, and loudness as far as practical. A/B may be ephemeral history branches or explicit snapshots, but switching must be one gesture and committing must leave a clear history state.

**Acceptance evidence:** switch alternatives within a continuing loop without dropouts or unrelated resets, then undo/redo the committed choice.

## Disclosure model

| Surface | Always present | Appears with selection | Advanced |
|---|---|---|---|
| Track header | Name, state, meter, one sound/FX entry | Essential value or active automation cue | Timing, notes, bulk transforms in inspector/menu |
| Device chain | Device order, bypass, `+` | Essential controls and mappings | Full parameters, modulators, preset management |
| Mixer | Level, pan, state, meter | Sends and selected-device summary | Routing topology, section overrides |
| Browser | Context, search, audition result | Relevant filters/recent/favorites | Library management and custom contexts |
| Piano roll | Notes and active lane | Note properties/expression | Operators, batch transforms, detailed curves |

The system assumes music-production complexity cannot be eliminated. Following Tesler’s Law, Lovelace should carry context, filtering, defaults, and bookkeeping so the user spends complexity on musical decisions rather than target selection and routing administration.
