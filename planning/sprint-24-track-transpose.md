# Lovelace DAW — Sprint 24: Track transpose

A per-track transpose (semitones), shown as a `T  [−]  ±N st  [+]` row in the
track header (double-click the readout to reset to 0). Emitted as a section
transform: `t_N:Nbars |> transpose(N)` when ≠ 0. Persisted in the project.
Clamped to ±48 st. `transpose` is a verified Lovelace track/pattern transform.

## Implementation

- `daw/src-tauri/src/session.rs`: `Track.transpose: i32` (`#[serde(default)]`);
  emitter appends `|> transpose(N)` after volume/pan. Tests: emits the transform
  + the render gains high-frequency content at `+12`; emits nothing at 0.
- `daw/src/types.ts`: `Track.transpose?`.
- `daw/src/App.tsx`, `Arrangement.tsx`, `TrackHeader.tsx`: `handleChangeTranspose`
  (transactional, clamped), threading, the `T` row.

## Not done / follow-ups

- No per-clip transpose (it's per-track — Ableton has it on the clip).
- The track header is getting cramped (name + instrument + V/P/T rows in 100 px);
  may want a "more controls" expander or a wider/taller header option later.
