# Browser track preview

## Purpose

Browser comparison must answer “what would this choice sound like here?” without editing the project. `TrackPreview` is a native, client-isolated control boundary for that question. It supports two deliberately different content modes while sharing routing, generation ownership, cancellation, and graph publication.

## Content modes

### Notes

- Build an isolated Session containing the selected track's real instrument and signal path.
- Seed the native graph only to capture pitch-addressed live-note templates.
- Publish the graph, then schedule a bounded frontend phrase through `setSounding`.
- Deduplicate preparation while sound/routing state is identical; arrangement note edits do not change the graph key.

### Audio

- Build an isolated Session containing one real audio region and the selected track's signal path.
- Move the region to time zero and prepare it as a native one-shot.
- Autoplay when the graph is atomically published and cap output to the requested interleaved sample count.
- Always prepare again, even for an identical candidate, because cancellation or natural playback consumes one-shot state.

## Generation protocol

Each preview client owns an increasing generation. Selection performs two operations in this order:

1. `preview_prepare_requested(client, generation)` immediately updates the audio callback's desired generation and retires an older graph.
2. `preview_prepare(...)` performs debounced, blocking graph construction away from the callback and submits a prepared graph tagged with that generation.

The callback accepts a swap only when its generation equals the client's desired generation. This ordering matters for autoplay content: without the cheap first message, an old compile could publish and begin sounding during the debounce before construction of the newer choice starts.

## Safety invariants

- Preview preparation never mutates the canonical Session or undo history.
- One client cannot steal another client's graph; live MIDI, piano-roll scrub, and Browser use separate client IDs.
- A stale prepared graph never reaches output.
- Cancel/Escape silences an audio preview on the next callback and releases note voices.
- Parsing, plugin loading, VM execution, source decoding, and graph construction never run in the realtime callback.
- Pure-audio preview refuses groups, mixed note/audio tracks, empty sources, and muted-only material instead of substituting synthetic content.

## Deliberate boundary

`TrackPreview` does not phase-lock audition to transport, choose samples from a library, or own arrangement playback. Those are separate product contracts. The current audio mode is a bounded, isolated comparison of a real region through a candidate signal path.
