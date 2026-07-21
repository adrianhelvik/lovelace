# Native, faithful note preview

## Problem

Piano-roll audition currently runs a second synthesizer in the webview. It can
approximate one oscillator, one filter, one ADSR, morph, and pan, but it cannot
execute Lovelace graphs or the Rust effect processors. Passing more effect text
to that synthesizer does not make those effects audible.

The desired demo moment is concrete: with a track using a graph-form saw synth
through its active insert chain, placing, dragging, scrubbing, or playing a note
in the piano roll produces the same samples as triggering that note through the
Rust track path. Reverb/delay tails release naturally, and transport playback is
not stopped or replaced.

## Fidelity contract

The native preview must use:

- the same compiled synth graph and Rust `Processor` implementations as playback;
- the selected track's active insert/shared effect chain, gain, pan, and per-note
  velocity/pan;
- graph synths, plugin instruments/effects, modulation, samples, voice stealing,
  and release tails through their production implementations;
- the applicable downstream bus/send/master topology when it can be instantiated
  without inventing signals from silent tracks.

When transport is stopped, other tracks are silent. A sidechain driven by one of
those tracks therefore receives silence; the preview must not synthesize fake
context. When transport is running, mixing the preview as a separate native
source remains sample-faithful to the selected patch but cannot reproduce a
cross-track sidechain interaction with the already-rendered transport buffer.
True whole-mix contextual equivalence would require replacing buffer-based
transport with a live session graph and is a separate direction-level project.

## Binding non-goals

- Do not reimplement the Rust effect catalog in Web Audio.
- Do not render the whole session once per note event.
- Do not identify runtime tracks by incidental array position.
- Do not silently fall back to the browser approximation when native graph
  preparation fails.
- Do not move parsing, compilation, graph cloning, file/plugin loading, or other
  unbounded work onto the audio callback.

## Architecture

```text
Session + selected DAW track id
        |
        | prepare off the audio thread
        v
Preview compiler / topology builder
        |
        | PreparedPreview { exact Rust AudioEngine, explicit target, generation }
        v
Native audio control thread
        |
        | lock-free/bounded commands: note_on, note_off, bend, stop_all, swap
        v
Persistent preview DSP graph ----+
                                 | sum + final safety clamp
Rendered transport buffer -------+--------------------------> CPAL
Input monitor --------------------+
```

The frontend becomes an event controller. It keeps the existing sounding-note
diff and sends native commands; it owns no oscillator or effect graph.

### Prepared preview

Preparation runs on a worker/control thread and executes the normal Lovelace
compiler/runtime setup so it obtains the production `audio::AudioEngine`. It
must return an explicit target descriptor carrying everything required for live
events: runtime track identity, waveform/drum metadata, ADSR, pitch envelope,
and any voice-pool node routing.

The scheduled seed/timeline events used to instantiate the track are removed
before the graph is published. A monotonically increasing generation prevents a
slow old compilation from replacing a newer sound.

### Audio ownership

The audio/control side exclusively owns the mutable preview engine. UI/Tauri
threads submit bounded commands. A prepared graph is swapped only at a block
boundary; the old graph may render a short crossfade/tail, but is never mutated
concurrently. Note events must not allocate, compile, lock a project/session, or
load files on the callback.

Transport remains the existing rendered buffer in this project. The CPAL callback
mixes the live preview block alongside that buffer and the monitor input. Preview
stop affects only preview voices; transport commands do not accidentally consume
preview tails.

## Sequential implementation plan

### Phase 1 — Core live-note contract

Add a small public live-event API around an already-configured
`lovelace::audio::AudioEngine`:

- inspect/capture a note-routing template from prepared runtime state;
- clear scheduled seed events;
- immediate `note_on`, `note_off`, bend, and `stop_all` operations;
- render successive blocks while processors and tails retain state.

Evidence:

- `live_note_matches_scheduled_note_through_effect_chain` compares independent
  scheduled and live-trigger paths using a deterministic seed;
- `cleared_preview_seed_never_leaks_into_output`;
- `live_note_off_preserves_release_and_effect_tail`;
- `live_polyphony_velocity_pan_and_bend_reach_voice_pool`.

Stop if live dispatch requires bypassing `AudioEngine::handle_event` or rebuilding
processor logic. The live API must call the same routing path as the scheduler.

### Phase 2 — Explicit preview preparation

Introduce a core/backend preparation API that accepts the emitted session plus
an explicit DAW track identity and produces `PreparedPreview`. Resolve identity
while track values are registered; do not infer it from the first runtime track
or section order. Remove the scheduled timeline before publication.

Evidence:

- graph-form synth preview does not use `Track.instrument` placeholders;
- track-owned and shared racks select the same processors as session playback;
- repeated sections still resolve the requested DAW track deterministically;
- plugin/sample preparation succeeds off the callback or returns an explicit
  error without fallback.

Stop if the emitter/runtime cannot carry stable DAW identity. Add explicit
metadata at that boundary before continuing.

### Phase 3 — Native output integration

Extend the Tauri audio engine with a separately owned preview source and commands
to prepare/swap the graph and deliver live events. Mix preview blocks with the
transport buffer and monitor in the CPAL callback. Keep independent lifecycle
and generation state.

Evidence:

- transport cursor/state are unchanged by preview note-on/off;
- preview is audible while transport is stopped, paused, and playing;
- an obsolete preparation generation cannot replace the current graph;
- `stop_all` allows release tails according to policy and disposal cannot leave
  stuck voices;
- callback timing stays within one audio-buffer deadline under a representative
  polyphonic effect chain.

Stop if the core processor path performs unbounded allocation or blocking work
per block. Fix that real-time contract before shipping the integration.

### Phase 4 — Frontend migration

Replace `createNotePreview`'s Web Audio synthesis with a native preview client.
Preserve its current `setSounding`, bend, and lifecycle semantics so piano keys,
painting, dragging, scrubbing, computer typing, and MIDI share one path. Debounce
sound recompilation, never note events.

Evidence:

- component/contract tests cover note diffs, pan updates, bends, cleanup, and
  stale preparation rejection;
- no `OscillatorNode` or browser effect graph remains in the piano-roll path;
- native preparation failure is surfaced in the UI and produces no misleading
  substitute timbre.

### Phase 5 — Fidelity and regression gate

Use a fixture matrix covering basic oscillators, FM, supersaw, graph synths,
drums, samples, filters, nonlinear effects, modulation, delay/reverb, shared
racks, plugins, buses, and master effects. For deterministic fixtures, compare
preview and scheduled-render sample blocks within a tight numerical tolerance;
for stochastic processors, compare fixed-seed renders or spectral/energy
features appropriate to the processor.

Run the full Rust suite, DAW Rust suite, frontend tests, production build, and a
native manual audio exercise. Record note-on-to-first-sample latency and callback
deadline headroom. Remove `preview.ts`, `notePreviewSource.ts`, and their tests
only after the native path passes this gate.

## Risk tripwires

- Any browser oscillator/effect fallback is a fidelity failure, not graceful
  degradation.
- Any per-note compile/render operation is a latency architecture regression.
- Any positional runtime-track lookup is an identity bug waiting to happen.
- Dropped/stuck note-off, graph-swap use-after-free, callback locking, or missed
  deadlines block release.
- A test that only checks that effect text was parsed is insufficient; fidelity
  tests must inspect rendered samples from the production DSP path.
