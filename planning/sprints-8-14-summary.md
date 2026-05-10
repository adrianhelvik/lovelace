# Lovelace DAW — Sprints 8–14 autonomous run

Continuation of the autonomous build, 2026-05-05.

## Sprint status

| Sprint | Status | Highlights |
|--------|--------|------------|
| 8 | done | Inline BPM editor (20-300), time-signature dropdown (2/4 → 12/8), changes stop playback for re-render |
| 9 | done | Velocity strip in piano roll: sticky bottom, per-note bars, click-drag to adjust, opacity reflects velocity in clip thumbnails |
| 10 | done | Undo / redo with `past · present · future` model. Cmd/Ctrl-Z/Y/Shift-Z keyboard. Coalesces drag operations within 400ms; explicit `beginTransaction()` for atomic actions |
| 11 | done | Zoom: `Cmd/Ctrl-=`, `Cmd/Ctrl--`, `Cmd/Ctrl-0`. Range 16-256 px/beat. Affects both arrangement and piano roll |
| 12 | done | Multi-clip per track. Drag empty lane to create, drag body to move, drag right edge to resize. Snap to 1/4 bar. Backspace removes selected clip. Emitter handles N clips per track with rests between gaps |
| 13 | done | Curated instrument library (15 presets across Bass / Lead / Pad / Keys / FX). Modal opened via ♪ button per track. Search + category tabs. Each preset has name, description, expression preview |
| 14 | done | Per-track volume (0–1.5) and pan (-1 … +1) sliders in track header. Emits `\|> volume(N) \|> pan(N)` track transforms. Verified Lovelace's `volume`/`pan` track-level transforms via `src/hir/resolve.rs:200`. Bare `signal * 0.5` doesn't work — use the section-level transform. |

## Test coverage

23/23 backend tests passing, including:

- `track_volume_transform_scales_amplitude` — proves `\|> volume(0.5)` halves amplitude
- `track_pan_transform_distributes_channels` — proves `\|> pan(-1.0)` puts signal in L
- `multi_clip_per_track_renders` — gaps render as rests, both clips audible
- `overlapping_clips_rejected` — emitter guards against bad data
- `track_with_no_clips_emits_silent_rest`
- 5 per-preset tests (`preset_bright_saw`, `preset_sub_sine`, etc.) — every shipped preset parses + renders to non-silent audio

## New keyboard shortcuts (this run)

- **Cmd/Ctrl-Z** — undo
- **Cmd/Ctrl-Shift-Z** / **Cmd/Ctrl-Y** — redo
- **Cmd/Ctrl-=** — zoom in
- **Cmd/Ctrl--** — zoom out
- **Cmd/Ctrl-0** — reset zoom
- **Backspace / Delete** (in arrangement) — remove selected clip

## Architecture refinements

- **`history.ts`**: standalone past/present/future module. `setSession` is the only mutation entry point; `beginTransaction()` forces a fresh entry for atomic actions; drag bursts within 400ms naturally coalesce to a single undo step; `resetSession()` for project load (clears history).
- **`presets.ts`**: pure-data preset list, separated from UI. Single source of truth for instrument expressions.
- **`InstrumentLibrary` modal**: backdrop-blur overlay with click-outside dismiss, keyboard `Esc` close, search + category filter.
- **`PianoRoll.Drag` discriminated union**: now covers `move | resize | velocity` consistently. Adding new drag kinds (e.g. multi-select rectangle) fits the same shape.
- **Emitter** in Rust now handles multi-clip merge into a single sequential pattern, with rests for gaps and proper note-overlap detection per-clip.

## Memory entries written this session

- `feedback_daw_autonomy.md` — keep working autonomously through sprints
- `project_daw_design_language.md` — palette + typography + design philosophy
- `reference_lovelace_track_transforms.md` — track-level `\|>` transforms for gain/pan/transpose/etc.

## What's still missing for a "fully featured" DAW

Tracked but not yet started:

1. **Loop region** — bracket on ruler, sample-accurate cpal-callback loop
2. **Master strip** — final volume + master FX chain
3. **Drum step sequencer** — alternative editor for percussion patterns
4. **MIDI input recording** — live performance capture
5. **Per-track effect rack UI** — currently must edit instrument expression for FX
6. **Tempo automation** — Lovelace supports `ctx tempo = 100 -> 150 over 8bars`; expose
7. **Comment-preserving `.lace` round-trip**
8. **Velocity automation lanes**

## State of the dev loop

- Vite + Tauri dev server running, HMR works for both Rust and Solid changes
- 23 unit/integration tests passing
- TypeScript clean
- All sprints delivered have at least one screenshot in `/tmp/lovelace-daw-*.png`
