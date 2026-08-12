# Sprint 609 — Hear processing on the material it will process

## The pain

The Browser's safe Add/Cancel grammar worked for instruments, patterns, and effects on MIDI tracks, but an effect selected for an audio track could not be heard. The UI honestly called that limitation out, yet the user still had to add an effect, play the arrangement, judge it, and undo it before trying the next candidate. That is the wrong cost structure for one of mixing's most frequent loops.

## Decision

Give pure-audio destinations their own truthful preview content rather than forcing audio through the note-preview mechanism:

1. An effect candidate clones the Session and appends its rack only to the isolated copy. Project state and undo history remain unchanged.
2. The earliest unmuted, non-empty audio region on the destination moves to preview time zero with its source edits intact. Other regions and unrelated tracks are removed.
3. The selected track retains its fader, parent group, relevant sends/buses, shared effect chain, candidate inserts, and master path.
4. Publishing the prepared native graph autoplays that real region for at most eight beats. Note-track candidates retain their existing bounded phrase path.
5. Cancel/Escape clears scheduled audio and produces silence on the next callback. Re-selecting the same candidate prepares a fresh one-shot graph because the old source has already been consumed.
6. Every selection announces its generation to the native callback immediately, before the debounced compile. A stale autoplay graph can therefore never publish in the gap between a newer click and its compilation.
7. Instruments and MIDI patterns are not shown as usable choices for pure-audio targets. The Browser explains which track kind is needed and keeps Effects available.

The shared control boundary is now named `TrackPreview`; note events and audio regions remain separate content modes behind it.

## Composer path

Select an audio track → open **Effects** → click an effect or saved chain → hear the first real region through the candidate → click **Add effect/chain** to commit once, or press Escape/Cancel to restore silence with no edit.

This removes the previous add → play → judge → undo loop. The common comparison path is now select → hear → commit or cancel.

## Evidence

- Frontend workflow coverage proves that pure-audio targets disclose the compatible Effects route, reject dead instrument/pattern paths, audition before commit, and preserve the explicit Add boundary.
- Candidate tests prove audio classification, the eight-beat bound, candidate-rack isolation, and no mutation of the canonical Session.
- Preview-client tests prove immediate generation announcement, rejection of stale preparation, cancellation, same-audio-candidate replay, and independent clients.
- Native Session evidence uses a real WAV and proves deterministic first-region selection, movement to zero, one prepared one-shot, retained candidate processing, canonical immutability, and audible output.
- Native mixer evidence proves autoplay, exact output bounding, and next-callback cancellation. The complete Tauri suite passes 287 tests; the frontend suite passes 367 tests.
- Live 1280×800 browser-shell interaction verifies the shared effect candidate bar, explicit Add boundary, Escape-to-search cancellation, 280 px Browser width, and zero page overflow. The web shell deliberately cannot validate native sound-device output.
- [`browser-preview-generation.strok`](use-case-mapping/browser-preview-generation.strok) records the generation and content-mode contract; it renders cleanly at 1× and 2× and passes Strøk audit.

## Honest remainder

- Audio audition starts from the region's beginning. It mixes through the preview client without taking over the main transport, but it is not phase-aligned to the running loop.
- Only the earliest audible region is compared; choosing another region or a time selection is not yet exposed.
- The Browser still lacks a sample library with hover/select audition before placement.
- Mixed MIDI/audio tracks retain the MIDI phrase path rather than attempting two concurrent preview semantics.
- Effect tails stop at the bounded audition window, so long reverbs and feedback effects do not yet receive a deliberate tail policy.
- Browser-only development cannot prove sound-device output. The native graph, rendered artifact, and callback tests cover the audio contract; a packaged interaction-plus-loopback trace remains release evidence.
