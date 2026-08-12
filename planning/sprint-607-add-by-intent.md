# Sprint 607 — Start from musical intent

## The pain

Lovelace's fastest first-instrument path had become coherent, but the other common starts were still unrelated journeys. Drums depended on first creating a generic instrument and discovering Drum view. Audio capture depended on recognizing that any track could be armed. DSL-first work began from a global view toggle with no useful object guaranteed beneath it. New instrument and picked-sample clips also defaulted to bar one even when the composer was working later in the arrangement.

That mismatch penalized the moment with the least tolerance for setup: the first translation from an idea into something audible.

## Decision

Expose intent while preserving frequency-weighted hierarchy:

1. Blank keeps **Add an instrument** as the dominant action and **Add a sample** beside it. Drums, Audio, and Lovelace are smaller direct actions immediately below—not a setup wizard.
2. Populated projects keep Instrument and Sample as persistent one-click actions. **More** progressively discloses Drums, Audio/mic, and Lovelace DSL with pointer and keyboard access.
3. Instrument, Sample, Drum, and DSL clips begin at the snapped playhead. A WAV dropped on the arrangement uses the already-computed drop time instead of silently returning to bar one.
4. Drum creates one selected one-bar kick clip, persists Drum view, opens the labelled step editor, and enables that bar as the loop only when starting from Blank.
5. Audio creates an empty selected track, arms it, closes competing workspaces, and leaves Input plus Record as the next visible actions. A silent placeholder expression preserves the current Session schema before a take exists.
6. Lovelace creates a valid track and starter clip before opening Source. Blank also receives the same one-bar loop contract as the instrument and drum routes.

The Drum wording is deliberately narrow. It is a useful kick-step start, not a disguised claim that Lovelace already has a multi-pad kit instrument.

## Changes

- Added small, explicit session constructors for instrument options, the kick-step destination, and the empty audio destination.
- Added a focused `AddIntentMenu` rather than growing the selection bar's branching logic.
- Connected the same intent handlers to Blank and populated states.
- Carried creation time through instrument, sample-picker, Drum, DSL, and OS WAV-drop paths.
- Kept each creation as one history gesture and selected the object that owns the next action.

## Evidence

- `pnpm test` — 32 files / 365 tests passed. The workflow suite proves all Blank intent dispatches, arbitrary drum placement and metadata, empty audio construction, every populated-menu action, ArrowDown entry, Escape return, and the surrounding first-sketch/browser workflows.
- `pnpm typecheck` — strict TypeScript check passed.
- `cargo test --manifest-path daw/src-tauri/Cargo.toml empty_audio_capture_destination_emits_valid_silence -- --nocapture` — the pre-take audio destination emits valid Lovelace, reparses, renders, and remains silent.
- `pnpm build` — production frontend build passed; the existing Tauri dynamic/static-import and bundle-size warnings remain.
- Live 1280×800 app — Blank fits without document overflow and retains Instrument as the dominant first target. Audio produces one selected, armed, clip-free lane and an actionable status. Drum produces the persisted labelled editor and enabled one-bar loop. Lovelace produces a valid track and opens Source; the browser preview correctly reports that native source IPC is unavailable rather than simulating it.

## Honest remainder

- Drum view is still presentation over one kick voice. A real kit-aware rack needs sound-per-row identity, audition, choke groups, routing, kit replacement, and whole-beat operations.
- The pre-take audio track uses a silent synth placeholder because the current shared schema has no explicit empty audio-track kind. Existing captured audio becomes a pure-audio track once its clip exists.
- The browser transport shim cannot seek, so creation-at-playhead is covered by constructor/state logic and the native transport contract rather than a browser-only live claim.
- Real-device permission, monitoring safety, capture alignment, durable-file failure, and immediate playback still require the W5 loopback/release harness.
- Sample-region audition, non-WAV formats, and visible drop-between/on-track landing semantics remain.
- Source focus/evaluation is proven in the native Source workflow and component tests; web preview cannot cross Tauri IPC.
