# Lovelace DAW — Sprints 2–7 autonomous run

Summary of what shipped while you were out, 2026-05-05.

## Sprint status

| Sprint | Status | Highlights |
|--------|--------|------------|
| 0 | done | Tauri+Solid scaffold, IPC round-trip |
| 1 | done | Session model, `.lace` emitter, render+play |
| 2 | done | Project files (`.lvld` JSON, version 1), persistent cpal stream, transport state machine, Tauri events |
| 2.5 (design) | done | Copper accent, dark palette inspired by `old-daw/v2`, Inter, custom Tailwind v4 utilities |
| 3 | done | Arrangement timeline with ruler, color-coded lanes/clips, note preview SVG, animated playhead, click-to-seek |
| 4 | done | Piano roll: dblclick-to-open, click-to-add (snap 1/16), drag-move, drag-resize, autoscroll-to-notes, BBT footer, Esc to close |
| 5 | done | Multi-track: `+ Add track`, inline rename + instrument editor, hover-reveal × remove, default instrument rotation |
| 6 | done | Bounce to WAV via native save dialog |
| 7 (partial) | done | Mute / Solo with proper emitter behavior; volume/pan/master deferred (need Lovelace runtime support) |

## What got tested

13/13 unit + integration tests passing in `daw/src-tauri/`:

- `session::midi_to_pitch_round_numbers` — MIDI ↔ pitch name conversion
- `session::beats_to_dur_clean_fractions` — beat duration → musical fraction
- `session::emits_parseable_lace` — single-track `.lace` parses
- `session::renders_audible_output` — single-track `.lace` produces non-silent audio
- `session::multi_track_emits_parseable_lace` — multi-track structure
- `session::multi_track_renders_audible_output` — multi-track audible
- `session::muted_track_excluded_from_section`
- `session::solo_track_only_track_in_section`
- `session::all_muted_emits_silent_placeholder`
- `session::empty_clip_emits_rest`
- `project::round_trip_default_session` — JSON save/load
- `project::rejects_future_version` — version forward-compat guard
- `project::json_is_human_readable`

## Keyboard shortcuts

- **Space** — play / pause
- **Esc** — close piano roll, otherwise stop transport
- **Cmd/Ctrl-N** — new project
- **Cmd/Ctrl-O** — open project
- **Cmd/Ctrl-S** — save (or save-as if untitled)
- **Cmd/Ctrl-Shift-S** — save as
- **Cmd/Ctrl-Shift-T** — add track
- **Cmd/Ctrl-B** — bounce to WAV
- **Backspace / Delete** (in piano roll) — delete selected note

## Architecture highlights

- **Audio engine** (`daw/src-tauri/src/audio.rs`): persistent cpal output stream owned by a control thread. Atomic cursor + state. Lock-free callback (try_lock + arc_clone). 30Hz position emitter thread pushes `transport://position` and `transport://state` events to the frontend.
- **Session model** is frontend-canonical (Solid signal in App.tsx). Backend is stateless w.r.t. session — receives it as a command parameter for play and bounce.
- **`.lace` emission** lives in the Rust crate. Solo/mute filters at emit time, so muted tracks never enter the audio pipeline. All-muted falls back to a silent placeholder track so the parser still has something to chew on.
- **Project format** is a JSON file with `{ version: 1, session: {...} }`. Future versions will add a migration layer.
- **`@tauri-apps/plugin-dialog`** is used for native open/save/bounce dialogs.

## What's deferred

- **Volume / pan / master strip** — requires Lovelace runtime support for per-track gain that's not in the current stdlib API. Plumbing is in the session schema but not surfaced.
- **Multi-clip per track** — emitter still requires one clip per track; arrangement view supports it visually but creation/editing is single-clip.
- **Velocity editing** in the piano roll (footer shows it; no editor)
- **Tempo / time signature** edit UI (locked to session defaults)
- **Undo / redo**
- **Zoom** in arrangement and piano roll
- **Quantize controls** (locked to 1/16)
- **Comment-preserving** `.lace` round-trip (still emit-only)

## What you should test in Tauri

The autonomous loop verified everything that a unit test or a non-Tauri browser can verify. Things that still need a human in front of the actual app:

1. **Audio path end-to-end** — the persistent stream is new since Sprint 1. Click Play, pause mid-playback, resume, stop. Drag the seek slider while playing. The cursor + state flow over Tauri events powers the position display.
2. **Bounce to WAV** — click "Bounce…", save somewhere, open the resulting `.wav` to confirm it's valid audio matching the session.
3. **Piano roll editing → audible change** — open the demo clip's piano roll, add a note at, say, B4 at beat 0, close, hit Play. Should hear the new note alongside the existing C/E/G.
4. **Mute / solo audibly works** — add a track, mute it, hit Play, confirm only the unmuted tracks are audible. Solo a different track, confirm only it plays.
5. **Save → close → open** — round-trip a project file with a few tracks, mute states, custom instrument expressions. Reopen and confirm it's identical.

If any of those misbehaves, point me at the specific thing and I'll diagnose.
