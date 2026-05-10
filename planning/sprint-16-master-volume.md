# Lovelace DAW — Sprint 16: Master volume

Adds a master output gain to the session.

## Behaviour

- A `Master` slider in the transport bar (0 … 1.5, double-click to reset to
  unity). It scales the whole mix on top of each track's own volume.
- Persisted in the `.lvld` project file (`session.master_volume`, serde default
  1.0 — older projects load at unity).

## Implementation

- `daw/src-tauri/src/session.rs`: `Session.master_volume: f64`
  (`#[serde(default)]` → 1.0). The emitter folds it into each active track's
  `|> volume(track.volume * master_volume)` — scaling the sum of the tracks is
  the same as scaling each summand — and omits the transform when the effective
  gain is unity.
- `daw/src-tauri/src/project.rs`: `default_session` sets it; tests cover
  round-trip and old-file forward-compat.
- `daw/src/types.ts`, `App.tsx`, `components/TransportBar.tsx`: the slider, a
  `master_volume` memo, and a non-transaction `handleChangeMasterVolume` (so
  drags coalesce, like the per-track volume).

## Not done / follow-up

- **Master FX chain** (a real master bus with `eq`/`compress`/`limit`/…) is not
  done. Lovelace's `master { mix [...] -> fx… }` block mixes *buses*, and the
  DAW routes tracks directly into the section rather than through buses, so
  wiring a master FX chain needs either per-track bus routing in the emitter or
  a different approach — left as its own sprint to avoid disturbing the working
  per-track render path.
