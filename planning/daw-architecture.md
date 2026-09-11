# Lovelace DAW — Architecture

## Premise

Build a DAW UI on top of the Lovelace runtime. Songs persist as `.lace` files; the
DAW maintains a richer in-memory session model that compiles to `.lace` at save
time and at play time.

## Phrase workspace contracts (September 2026)

The phrase workspace adds three distinct identities: project instruments, phrases,
and arrangement placements. A phrase owns its note/audio content, duration, and
instrument reference. A placement owns where that phrase plays and its local
transforms. Track lanes organize placements and own their mix/routing path.

- `phraseWorkspace.ts` owns explicit phrase transactions. Content edits must
  update canonical content and linked placement caches in the same returned
  session; normalization is migration/validation, not a deferred commit step.
- `phraseReconcile.ts` remains the compatibility boundary for older clip-editing
  commands. New phrase operations should use explicit transactions rather than
  add more inference rules to reconciliation.
- Native session resolution reads canonical phrase content and shared instruments
  before preview or rendering. Callers must not have to repair stale placement
  caches to obtain the correct sound. Rendering decisions are local to each lane:
  adding a phrase elsewhere must not change an unrelated lane's audio processing.
- `phrasePlayback.ts` owns scheduled phrase audition, its preview client, request
  generation, visual clock, completion, and disposal. Library audition and live
  MIDI own different native clients. A late prepare cannot revive stopped audio.
- `createNoteMotionBrush.ts` owns expression-transfer gestures. Pointer movement
  produces a transient preview; release creates one edit transaction. Escape,
  cancellation, blur, disposal, or a changed note snapshot cannot commit it.

Editor navigation uses `EditorTarget` to distinguish phrases from placements.
Only the piano-roll adapter projects a phrase into a Clip-shaped payload; the
payload ID never determines navigation or command identity. Explicit phrase
commands bypass legacy reconciliation, while older placement commands retain
that compatibility boundary. Divergent legacy content edits fork rather than
silently overwrite each other, and structural edits detach before propagation.

Imported routing expressions remain authoritative where the structured model
cannot represent every endpoint. Phrase lowering must preserve those expressions
and remap only track endpoints that it actually replaces. Bus-route validation
must succeed for both channels before graph state or dry-output eligibility changes.

The older sections below describe the original runtime integration plan.

## Key finding from landscape read

The runtime plan (`lovelace-runtime-implementation-plan.md`) is largely already
executed. The crate already has:

- Lexer, parser, HIR, type checker, codegen, VM (`src/lib.rs:1-12`).
- Audio engine with signal graph, scheduler, voice manager, modulation, ducker
  (`src/audio/`).
- Stdlib: oscillators, filters, envelopes, effects, sampler (`src/stdlib/`).
- Streaming render via `render_file_to_blocks(path, config, tail, on_block)`
  (`src/lib.rs:198`).
- cpal player via `playback::play_streamed_samples(rx, sample_rate, channels)`
  (`src/playback.rs:116`).

The audio engine is **offline-batch driven** — `AudioEngine::process(&mut block)`
emits samples for the next block based on scheduled events that were determined
at compile time. There is no running play-head, no seek, no command channel.

## Revised approach (vs. the original "extract `lovelace-engine` + new
`lovelace-live`" sketch)

We do **not** split the crate. Lovelace is the engine. The DAW backend
holds a session, and on play it serializes to `.lace`, runs the existing
streaming render path, and pumps blocks to cpal.

```
┌─────────────────────────────────────────────────────────┐
│ Solid frontend (timeline, piano roll, mixer)            │
└──────────────────────────┬──────────────────────────────┘
                           │ Tauri IPC
┌──────────────────────────▼──────────────────────────────┐
│ Tauri Rust backend                                      │
│  - Session model (Track, Clip, Note, automation, mixer) │
│  - Project file (load/save JSON)                        │
│  - Transport state machine (Stopped / Playing / Paused) │
│  - Audio thread: owns cpal stream + command receiver    │
│      - Play: serialize Session → .lace text             │
│                → render_file_to_blocks (or in-memory eq)│
│                → push blocks to cpal stream             │
│      - Stop: drop sender, drop stream                   │
│      - Seek (later): rebuild from offset                │
└──────────────────────────┬──────────────────────────────┘
                           │ depends on
┌──────────────────────────▼──────────────────────────────┐
│ Lovelace crate (unchanged for now)                      │
│  parser → HIR → codegen → VM → AudioEngine → samples    │
└─────────────────────────────────────────────────────────┘
```

### What we add to Lovelace itself (later, not now)

- An in-memory render path that takes a `&str` directly to the streaming callback
  (currently `render_file_to_blocks` reads a path; we want to skip the file).
  Probably a 30-line helper next to it.
- Eventually: command channel into `AudioEngine` for live transport (seek without
  recompile, hot-swap nodes). This is the live-coding path mentioned in
  `lovelace-runtime-implementation-plan.md` §5.2 and is **not on the critical
  path** for a working DAW.

### What we explicitly do NOT do up front

- No realtime synth via MIDI keyboard. The DAW edits clip data; play renders
  through Lovelace. Realtime instrument input is a later sprint.
- No `.lace` round-trip preserving comments. Source-of-truth is the session JSON;
  `.lace` is emit-only for now.
- No new audio engine or "live" engine. The existing offline engine plus
  re-render-on-edit is sufficient; rendering is fast.

## Session model (Sprint 1 scope)

```rust
struct Session {
    bpm: f64,
    time_signature: (u8, u8),
    sample_rate: u32,
    length_bars: u32,
    tracks: Vec<Track>,
    master: MasterStrip,
}

struct Track {
    id: TrackId,
    name: String,
    instrument: InstrumentDef,   // either inline .lace synth or a stdlib reference
    clips: Vec<Clip>,
    mixer: MixerStrip,           // volume, pan, mute, solo, effect chain
    automation: Vec<AutomationLane>,
}

struct Clip {
    id: ClipId,
    start_bar: f64,
    length_bars: f64,
    notes: Vec<Note>,            // for MIDI clips
    // (later) audio_file: Option<PathBuf> for audio clips
}

struct Note { pitch: u8, start: f64, length: f64, velocity: f32 }
```

Emission: build a `.lace` string with `synth`, `pattern`, `track`, `section`,
`song`, then a final `play(s)`. The runtime expects a `play(...)` call in the
program — see `examples/pop_song/neon_heartbeat.lace`.

## Sprint plan

- **Sprint 0** — Scaffold Tauri+Solid app, Lovelace path dep, smoke command.
- **Sprint 1** — Session model + `.lace` emitter + play/stop roundtrip.
- **Sprint 2** — Project file load/save + transport state machine.
- **Sprint 3** — Arrangement timeline UI with playhead.
- **Sprint 4+** — Piano roll, mixer strips, automation, instrument browser.

## Open decisions (need user input before Sprint 0)

1. **Repo layout.** Workspace inside this repo, or sibling project at
   `~/Projects/lovelace-daw`? Leaning workspace for atomic cross-boundary
   commits.
2. **Workspace shape.** If workspace: keep `lovelace` package at repo root, or
   move to `crates/lovelace/`? Leaning keep-at-root to minimize churn.
3. **Project file format.** JSON, RON, or TOML? Leaning JSON for ecosystem
   reasons (browser tooling, easy diffs, broad library support).
4. **Frontend tooling.** Vite + Solid + TypeScript + Tailwind v4 (matches the
   `vectors` template in `~/Projects/old-daw`). OK?
5. **Package manager.** pnpm, npm, or bun? Leaning pnpm.
